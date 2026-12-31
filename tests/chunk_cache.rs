use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use meow_binary::Reader;
use meow_protocol::{
    BatchCodec, BatchLimits, BatchMode, BatchStage, ChunkCache, ClientCacheBlobStatus,
    CompressionAlgorithm, GamePacket, LevelChunk, PacketHeader, ProtocolError,
};
use meow_server::CACHED_CHUNKS_PER_BATCH;
use meow_world::{Column, Generator, MIN_Y, World};

struct Hills {
    air: u32,
    grass: u32,
    dirt: u32,
    stone: u32,
    ores: [u32; 2],
}

impl Generator for Hills {
    fn column(&self, seed: u64, [column_x, column_z]: [i32; 2]) -> Column {
        let mut column = Column::empty(self.air);
        let mut dice = seed ^ u64::from((column_x * 31 + column_z).cast_unsigned());
        for x in 0..16 {
            for z in 0..16 {
                let [far_x, far_z] = [column_x * 16 + x, column_z * 16 + z];
                let slope = (far_x * far_x + 3 * far_z * far_z) / 97 + far_x * far_z / 53;
                let top = 64 + (slope.rem_euclid(48) - 24).abs();
                for y in MIN_Y..=top {
                    dice = dice.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
                    let block = match top - y {
                        0 => self.grass,
                        1..=3 => self.dirt,
                        _ => match dice >> 61 {
                            0 => self.ores[0],
                            1 => self.ores[1],
                            _ => self.stone,
                        },
                    };
                    column.set([x, y, z], block);
                }
            }
        }
        column
    }
}

fn packet(packet: GamePacket) -> Bytes {
    let mut raw = BytesMut::new();
    packet.encode(&mut raw).unwrap();
    raw.freeze()
}

fn encode(cache: &mut ChunkCache, chunk: &LevelChunk) -> Bytes {
    let mut raw = BytesMut::new();
    cache.encode(chunk, &mut raw).unwrap();
    raw.freeze()
}

fn read_chunk(raw: &[u8]) -> (Vec<u64>, &[u8]) {
    let mut reader = Reader::new(raw);
    assert_eq!(PacketHeader::decode(&mut reader).unwrap().packet_id, 58);
    reader.read_var_i32().unwrap();
    reader.read_var_i32().unwrap();
    assert_eq!(reader.read_var_i32().unwrap(), 0);
    let count = reader.read_var_u32().unwrap();
    assert!(!reader.read_bool().unwrap());
    let cached = reader.read_bool().unwrap();
    let hash_count = reader.read_var_u32().unwrap();
    assert_eq!(hash_count, if cached { count + 1 } else { 0 });
    let hashes = (0..hash_count)
        .map(|_| reader.read_u64_le().unwrap())
        .collect();
    let payload = reader.read_byte_array(raw.len()).unwrap();
    assert!(!reader.read_bool().unwrap());
    assert!(reader.is_empty());
    (hashes, payload)
}

fn fixture(data: Bytes, shared: bool) -> LevelChunk {
    let mut payload = BytesMut::new();
    let mut blob_ends = Vec::new();
    if shared {
        payload.extend_from_slice(&[0; 2048]);
        blob_ends.push(payload.len());
    }
    payload.extend_from_slice(&data);
    blob_ends.push(payload.len());
    payload.extend_from_slice(&[0]);
    LevelChunk {
        x: 0,
        z: 0,
        sub_chunk_count: u32::from(shared),
        payload: payload.freeze(),
        blob_ends: blob_ends.into(),
    }
}

#[test]
fn cache_status_uses_2259_wire_order_and_rejects_bad_lengths() {
    assert_eq!(
        GamePacket::decode(&[0x81, 1, 1]).unwrap(),
        GamePacket::ClientCacheStatus(true)
    );
    let missing = 0x0102_0304_0506_0708_u64;
    let found = 0x1112_1314_1516_1718_u64;
    let mut raw = vec![0x87, 1, 1];
    raw.extend(missing.to_le_bytes());
    raw.push(1);
    raw.extend(found.to_le_bytes());
    let expected = GamePacket::ClientCacheBlobStatus(ClientCacheBlobStatus {
        misses: vec![missing],
        hits: vec![found],
    });
    assert_eq!(GamePacket::decode(&raw).unwrap(), expected);
    assert_eq!(packet(expected).as_ref(), raw);
    assert!(GamePacket::decode(&raw[..raw.len() - 1]).is_err());
    raw.push(0);
    assert!(GamePacket::decode(&raw).is_err());
    assert_eq!(
        GamePacket::decode(&[0x88, 1, 0]),
        Err(ProtocolError::UnexpectedClientPacket(136))
    );
    assert!(matches!(
        GamePacket::decode(&[0x87, 1, 0x80, 0x20]),
        Err(ProtocolError::CollectionLimitExceeded {
            len: 4096,
            limit: 4095
        })
    ));
    assert!(matches!(
        GamePacket::decode(&[0x87, 1, 0, 0x80, 0x20]),
        Err(ProtocolError::CollectionLimitExceeded {
            len: 4096,
            limit: 4095
        })
    ));
}

#[test]
fn only_offered_missing_blobs_are_sent_and_their_bytes_rebuild_the_chunk() {
    let sample = b"Hello_World_This_Is_A_Data_Blob!";
    let long_sample = b"Call me Ishmael. Some years ago--never mind how long precisely-";
    let mut payload = BytesMut::from(sample.as_slice());
    payload.extend_from_slice(long_sample);
    payload.extend_from_slice(&[19; 2053]);
    let cached_end = payload.len();
    payload.extend_from_slice(&[0, 10, 0, 0]);
    let chunk = LevelChunk {
        x: 3,
        z: -2,
        sub_chunk_count: 2,
        payload: payload.freeze(),
        blob_ends: [sample.len(), sample.len() + long_sample.len(), cached_end].into(),
    };
    let mut plain = ChunkCache::default();
    plain.negotiate(false);
    plain.negotiate(true);
    let original = packet(GamePacket::LevelChunk(chunk.clone()));
    assert_eq!(encode(&mut plain, &chunk), original);
    assert_eq!(encode(&mut ChunkCache::default(), &chunk), original);

    let mut cache = ChunkCache::default();
    cache.negotiate(true);
    let cached = encode(&mut cache, &chunk);
    let (hashes, tail) = read_chunk(&cached);
    assert_eq!(hashes[0], 13_304_731_967_790_798_388);
    assert_eq!(hashes[1], 0x02a2_e854_70d6_fd96);
    let blobs = cache.acknowledge(ClientCacheBlobStatus {
        misses: vec![hashes[0], 0, hashes[0], hashes[1], hashes[2]],
        hits: vec![],
    });
    let raw = packet(GamePacket::ClientCacheMissResponse(blobs));
    let mut response = Reader::new(&raw);
    assert_eq!(PacketHeader::decode(&mut response).unwrap().packet_id, 136);
    assert_eq!(response.read_var_u32().unwrap(), 3);
    let mut received = BTreeMap::new();
    for _ in &hashes {
        let hash = response.read_u64_le().unwrap();
        let data = response.read_byte_array(cached_end).unwrap();
        assert!(received.insert(hash, data).is_none());
    }
    assert!(response.is_empty());
    let mut rebuilt = Vec::new();
    for hash in &hashes {
        rebuilt.extend_from_slice(received[hash]);
    }
    rebuilt.extend_from_slice(tail);
    assert_eq!(rebuilt, chunk.payload);
    assert_eq!(encode(&mut cache, &chunk), cached);
    assert!(
        cache
            .acknowledge(ClientCacheBlobStatus {
                misses: vec![],
                hits: hashes.clone(),
            })
            .is_empty()
    );
    assert!(
        cache
            .acknowledge(ClientCacheBlobStatus {
                misses: hashes,
                hits: vec![],
            })
            .is_empty()
    );
}

#[test]
fn unanswered_offers_fall_back_at_the_byte_and_count_limits() {
    for (size, count, shared) in [(128 * 1024, 4, false), (16, 1023, true)] {
        let mut cache = ChunkCache::default();
        cache.negotiate(true);
        let mut hits = Vec::new();
        let chunk = |index: usize| {
            let mut data = vec![0; size];
            data[..4].copy_from_slice(&(index as u32).to_le_bytes());
            fixture(Bytes::from(data), shared)
        };
        for index in 0..count {
            let raw = encode(&mut cache, &chunk(index));
            hits.extend(read_chunk(&raw).0);
        }
        let next = chunk(count);
        assert_eq!(
            encode(&mut cache, &next),
            packet(GamePacket::LevelChunk(next.clone()))
        );
        assert!(
            cache
                .acknowledge(ClientCacheBlobStatus {
                    misses: vec![],
                    hits
                })
                .is_empty()
        );
        assert!(!read_chunk(&encode(&mut cache, &next)).0.is_empty());
    }
}

fn codec() -> BatchCodec {
    let mut codec = BatchCodec::new(BatchMode::RakNet, BatchLimits::default());
    codec.set_stage(BatchStage::PostSettings {
        algorithm: CompressionAlgorithm::Flate,
        threshold: 256,
        level: 6,
    });
    codec
}

fn frame_bytes(codec: &mut BatchCodec, packets: &[Bytes]) -> usize {
    let packets: Vec<&[u8]> = packets.iter().map(Bytes::as_ref).collect();
    let mut frame = BytesMut::new();
    codec.encode(&packets, &mut frame).unwrap();
    frame.len()
}

#[derive(Debug, Default, Eq, PartialEq)]
struct Visit {
    chunks: usize,
    status: usize,
    replies: usize,
    round_trips: usize,
}

impl Visit {
    fn bytes(&self) -> usize {
        self.chunks + self.status + self.replies
    }

    fn receive(
        &mut self,
        batch: &[Bytes],
        codec: &mut BatchCodec,
        cache: &mut ChunkCache,
        known: &mut BTreeSet<u64>,
    ) {
        self.chunks += frame_bytes(codec, batch);
        let hashes: BTreeSet<_> = batch.iter().flat_map(|raw| read_chunk(raw).0).collect();
        if hashes.is_empty() {
            return;
        }
        let (hits, misses) = hashes.into_iter().partition(|hash| known.contains(hash));
        let status = packet(GamePacket::ClientCacheBlobStatus(ClientCacheBlobStatus {
            misses,
            hits,
        }));
        self.status += frame_bytes(codec, std::slice::from_ref(&status));
        let GamePacket::ClientCacheBlobStatus(status) = GamePacket::decode(&status).unwrap() else {
            unreachable!();
        };
        let missing = cache.acknowledge(status);
        known.extend(missing.iter().map(|blob| blob.hash));
        if !missing.is_empty() {
            self.replies += frame_bytes(
                codec,
                &[packet(GamePacket::ClientCacheMissResponse(missing))],
            );
            self.round_trips += 1;
        }
    }
}

fn visit(chunks: &[LevelChunk], cache: &mut ChunkCache, known: &mut BTreeSet<u64>) -> Visit {
    let mut codec = codec();
    let mut visit = Visit::default();
    let mut batch = Vec::new();
    let mut bytes = 0;
    let mut all_cached = true;
    for chunk in chunks {
        let mut raw = BytesMut::new();
        let cached = cache.encode_offer(chunk, &mut raw).unwrap();
        let limit = if all_cached && cached {
            CACHED_CHUNKS_PER_BATCH
        } else {
            8
        };
        if !batch.is_empty()
            && (batch.len() >= limit || bytes + raw.len() > 1024 * 1024 || raw.len() > 16 * 1024)
        {
            visit.receive(&batch, &mut codec, cache, known);
            batch.clear();
            bytes = 0;
            all_cached = true;
        }
        bytes += raw.len();
        all_cached &= cached;
        batch.push(raw.freeze());
    }
    if !batch.is_empty() {
        visit.receive(&batch, &mut codec, cache, known);
    }
    visit
}

#[test]
fn measure_first_visit_and_return_with_compression() {
    let palette = meow_vanilla::block_palette(meow_vanilla::BLOCK_STATES_NBT).unwrap();
    let block = |name| palette.default_state(name).unwrap();
    let air = block("minecraft:air");
    let dirt = block("minecraft:dirt");
    let hills = Hills {
        air,
        grass: block("minecraft:grass_block"),
        dirt,
        stone: block("minecraft:stone"),
        ores: ["minecraft:coal_ore", "minecraft:iron_ore"].map(block),
    };
    let hills = World::new(air, 1234, Arc::new(hills));
    let flat = World::flat(
        air,
        &[
            block("minecraft:bedrock"),
            dirt,
            dirt,
            block("minecraft:grass_block"),
        ],
    );
    for (name, world) in [("hills", hills), ("flat", flat)] {
        let chunks: Vec<_> = (-4..=4)
            .flat_map(|x| (-4..=4).map(move |z| [x, z]))
            .map(|[x, z]| world.generate([x, z]).packet(x, z))
            .collect();
        let mut cache = ChunkCache::default();
        let mut known = BTreeSet::new();
        let plain = visit(&chunks, &mut cache, &mut known);
        let mut cache = ChunkCache::default();
        cache.negotiate(true);
        let first = visit(&chunks, &mut cache, &mut known);
        let returned = visit(&chunks, &mut cache, &mut known);
        println!("{name}: plain {plain:?}, first {first:?}, returned {returned:?}");
        if name == "hills" {
            assert!(first.bytes() * 100 <= plain.bytes() * 103);
            assert!(returned.bytes() * 4 <= plain.bytes());
            assert_eq!(
                first.round_trips,
                chunks.len().div_ceil(CACHED_CHUNKS_PER_BATCH)
            );
            assert_eq!(returned.round_trips, 0);
        } else {
            assert_eq!(first, plain);
            assert_eq!(returned, plain);
        }
    }
}
