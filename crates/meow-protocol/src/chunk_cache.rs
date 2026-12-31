use std::collections::BTreeMap;

use bytes::{Bytes, BytesMut};
use meow_binary::{Reader, Writer};

use crate::game::{ID_LEVEL_CHUNK, LevelChunk, write_level_chunk};
use crate::{PacketHeader, ProtocolError};

pub const ID_CLIENT_CACHE_STATUS: u16 = 129;
pub const ID_CLIENT_CACHE_BLOB_STATUS: u16 = 135;
pub const ID_CLIENT_CACHE_MISS_RESPONSE: u16 = 136;
const MAX_STATUS_HASHES: usize = 4095;
const MAX_PENDING_BLOBS: usize = 1024;
const MAX_PENDING_BYTES: usize = 512 * 1024;
const MIN_CACHEABLE_BYTES: usize = 2048;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientCacheBlobStatus {
    pub misses: Vec<u64>,
    pub hits: Vec<u64>,
}

impl ClientCacheBlobStatus {
    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self, ProtocolError> {
        let mut scan = reader.clone();
        let misses = read_hash_bytes(&mut scan)?;
        let hits = read_hash_bytes(&mut scan)?;
        if !scan.is_empty() {
            return Err(ProtocolError::TrailingBytes {
                remaining: scan.remaining(),
            });
        }
        *reader = scan;
        Ok(Self {
            misses: hashes(misses),
            hits: hashes(hits),
        })
    }

    pub(crate) fn write(&self, writer: &mut Writer<'_>) -> Result<(), ProtocolError> {
        write_count(writer, self.misses.len())?;
        for &hash in &self.misses {
            writer.write_u64_le(hash);
        }
        write_count(writer, self.hits.len())?;
        for &hash in &self.hits {
            writer.write_u64_le(hash);
        }
        Ok(())
    }
}

fn read_hash_bytes<'a>(reader: &mut Reader<'a>) -> Result<&'a [u8], ProtocolError> {
    let count = reader.read_var_u32()? as usize;
    check_count(count)?;
    Ok(reader.read_slice(count * 8)?)
}

fn hashes(bytes: &[u8]) -> Vec<u64> {
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .copied()
        .map(u64::from_le_bytes)
        .collect()
}

fn check_count(len: usize) -> Result<(), ProtocolError> {
    if len > MAX_STATUS_HASHES {
        return Err(ProtocolError::CollectionLimitExceeded {
            len,
            limit: MAX_STATUS_HASHES,
        });
    }
    Ok(())
}

fn write_count(writer: &mut Writer<'_>, len: usize) -> Result<(), ProtocolError> {
    check_count(len)?;
    writer.write_var_u32(len as u32);
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CacheBlob {
    pub hash: u64,
    pub data: Bytes,
}

pub(crate) fn write_misses(
    writer: &mut Writer<'_>,
    blobs: &[CacheBlob],
) -> Result<(), ProtocolError> {
    write_count(writer, blobs.len())?;
    for blob in blobs {
        writer.write_u64_le(blob.hash);
        writer.write_byte_array(&blob.data)?;
    }
    Ok(())
}

#[derive(Default)]
pub struct ChunkCache {
    enabled: Option<bool>,
    pending: BTreeMap<u64, Bytes>,
    pending_bytes: usize,
}

impl ChunkCache {
    pub fn negotiate(&mut self, enabled: bool) {
        self.enabled.get_or_insert(enabled);
    }

    pub fn encode(
        &mut self,
        chunk: &LevelChunk,
        output: &mut BytesMut,
    ) -> Result<(), ProtocolError> {
        self.encode_offer(chunk, output).map(|_| ())
    }

    pub fn encode_offer(
        &mut self,
        chunk: &LevelChunk,
        output: &mut BytesMut,
    ) -> Result<bool, ProtocolError> {
        let mut writer = Writer::new(output);
        PacketHeader::new(ID_LEVEL_CHUNK).encode(&mut writer)?;
        if !*self.enabled.get_or_insert(false)
            || chunk.blob_ends.last().copied().unwrap_or_default() < MIN_CACHEABLE_BYTES
            || chunk.blob_ends.len().checked_sub(1) != Some(chunk.sub_chunk_count as usize)
        {
            return write_level_chunk(&mut writer, chunk, None).map(|()| false);
        }
        let mut offered = Vec::new();
        let mut added = BTreeMap::new();
        let mut added_bytes = 0;
        let mut start = 0;
        for &end in chunk.blob_ends.iter() {
            let Some(data) = chunk.payload.get(start..end) else {
                return write_level_chunk(&mut writer, chunk, None).map(|()| false);
            };
            if data.is_empty() {
                return write_level_chunk(&mut writer, chunk, None).map(|()| false);
            }
            let hash = xxhash64(data);
            if let Some(previous) = self
                .pending
                .get(&hash)
                .map(Bytes::as_ref)
                .or_else(|| added.get(&hash).copied())
            {
                if previous != data {
                    return write_level_chunk(&mut writer, chunk, None).map(|()| false);
                }
            } else {
                added.insert(hash, data);
                added_bytes += data.len();
            }
            offered.push(hash);
            start = end;
        }
        if start == chunk.payload.len()
            || self.pending.len() + added.len() > MAX_PENDING_BLOBS
            || self.pending_bytes + added_bytes > MAX_PENDING_BYTES
        {
            return write_level_chunk(&mut writer, chunk, None).map(|()| false);
        }
        write_level_chunk(
            &mut writer,
            chunk,
            Some((&offered, &chunk.payload[start..])),
        )?;
        self.pending_bytes += added_bytes;
        self.pending.extend(
            added
                .into_iter()
                .map(|(hash, data)| (hash, Bytes::copy_from_slice(data))),
        );
        Ok(true)
    }

    pub fn acknowledge(&mut self, status: ClientCacheBlobStatus) -> Vec<CacheBlob> {
        let mut missing: Vec<_> = status
            .misses
            .into_iter()
            .filter_map(|hash| self.take(hash).map(|data| CacheBlob { hash, data }))
            .collect();
        for hash in status.hits {
            self.take(hash);
        }
        missing.sort_unstable_by(|a, b| {
            a.data
                .len()
                .cmp(&b.data.len())
                .then_with(|| a.data.cmp(&b.data))
        });
        missing
    }

    fn take(&mut self, hash: u64) -> Option<Bytes> {
        let data = self.pending.remove(&hash)?;
        self.pending_bytes -= data.len();
        Some(data)
    }
}

const PRIME1: u64 = 11_400_714_785_074_694_791;
const PRIME2: u64 = 14_029_467_366_897_019_727;
const PRIME3: u64 = 1_609_587_929_392_839_161;
const PRIME4: u64 = 9_650_029_242_287_828_579;
const PRIME5: u64 = 2_870_177_450_012_600_261;

fn round(acc: u64, lane: u64) -> u64 {
    acc.wrapping_add(lane.wrapping_mul(PRIME2))
        .rotate_left(31)
        .wrapping_mul(PRIME1)
}

fn xxhash64(data: &[u8]) -> u64 {
    let (stripes, tail) = data.as_chunks::<32>();
    let mut hash = if stripes.is_empty() {
        PRIME5
    } else {
        let mut accumulators = [
            PRIME1.wrapping_add(PRIME2),
            PRIME2,
            0,
            PRIME1.wrapping_neg(),
        ];
        for stripe in stripes {
            for (acc, &lane) in accumulators.iter_mut().zip(stripe.as_chunks::<8>().0) {
                *acc = round(*acc, u64::from_le_bytes(lane));
            }
        }
        let [a, b, c, d] = accumulators;
        let mut combined = a
            .rotate_left(1)
            .wrapping_add(b.rotate_left(7))
            .wrapping_add(c.rotate_left(12))
            .wrapping_add(d.rotate_left(18));
        for acc in accumulators {
            combined = (combined ^ round(0, acc))
                .wrapping_mul(PRIME1)
                .wrapping_add(PRIME4);
        }
        combined
    };
    hash = hash.wrapping_add(data.len() as u64);
    let (lanes, mut tail) = tail.as_chunks::<8>();
    for &lane in lanes {
        hash = (hash ^ round(0, u64::from_le_bytes(lane)))
            .rotate_left(27)
            .wrapping_mul(PRIME1)
            .wrapping_add(PRIME4);
    }
    if let Some((lane, rest)) = tail.split_first_chunk::<4>() {
        hash ^= u64::from(u32::from_le_bytes(*lane)).wrapping_mul(PRIME1);
        hash = hash
            .rotate_left(23)
            .wrapping_mul(PRIME2)
            .wrapping_add(PRIME3);
        tail = rest;
    }
    for &byte in tail {
        hash ^= u64::from(byte).wrapping_mul(PRIME5);
        hash = hash.rotate_left(11).wrapping_mul(PRIME1);
    }
    hash = (hash ^ (hash >> 33)).wrapping_mul(PRIME2);
    hash = (hash ^ (hash >> 29)).wrapping_mul(PRIME3);
    hash ^ (hash >> 32)
}
