use std::sync::{Arc, LazyLock};

use bytes::{Bytes, BytesMut};
use meow_binary::{Reader, Writer};
use meow_protocol::{PLAINS_BIOME, SUB_CHUNKS_PER_COLUMN};

use crate::disk::{DiskError, read_storage};
use crate::sub_chunk::SubChunk;

const HEIGHTMAP_BYTES: usize = 512;
const EMPTY_HEIGHTMAP: &[u8; HEIGHTMAP_BYTES] = &[0; HEIGHTMAP_BYTES];
const REPEAT_PREVIOUS: u8 = 0xff;

static PLAINS: LazyLock<(Biomes, Bytes)> = LazyLock::new(|| {
    let sub_chunk = Arc::new(SubChunk::filled(PLAINS_BIOME.cast_unsigned()));
    let biomes = Biomes {
        sub_chunks: std::array::from_fn(|_| Arc::clone(&sub_chunk)),
        disk: BiomeDisk::Plains,
    };
    let stored = biomes.encode_disk(EMPTY_HEIGHTMAP);
    (biomes, stored)
});

#[derive(Clone, Debug)]
enum BiomeDisk {
    Plains,
    Stored(Bytes),
    Edited(Bytes),
}

#[derive(Clone, Debug)]
pub(crate) struct Biomes {
    sub_chunks: [Arc<SubChunk>; SUB_CHUNKS_PER_COLUMN],
    disk: BiomeDisk,
}

impl Biomes {
    pub(crate) fn plains() -> Self {
        PLAINS.0.clone()
    }

    pub(crate) fn from_disk(bytes: &[u8]) -> Result<Self, DiskError> {
        let mut reader = Reader::new(bytes);
        reader.read_slice(HEIGHTMAP_BYTES)?;
        let mut sub_chunks: Vec<Arc<SubChunk>> = Vec::with_capacity(SUB_CHUNKS_PER_COLUMN);
        for _ in 0..SUB_CHUNKS_PER_COLUMN {
            let header = reader.read_u8()?;
            if header == REPEAT_PREVIOUS {
                let Some(previous) = sub_chunks.last() else {
                    return Err(DiskError::MissingBiomes);
                };
                sub_chunks.push(Arc::clone(previous));
                continue;
            }
            let sub_chunk = read_storage(&mut reader, header, |reader| {
                let biome = reader.read_i32_le()?;
                u32::try_from(biome).map_err(|_| DiskError::InvalidBiome(biome))
            })?;
            sub_chunks.push(Arc::new(sub_chunk));
        }
        let Ok(sub_chunks) = <[Arc<SubChunk>; SUB_CHUNKS_PER_COLUMN]>::try_from(sub_chunks) else {
            return Err(DiskError::MissingBiomes);
        };
        let stored = Bytes::copy_from_slice(&bytes[..bytes.len() - reader.remaining()]);
        Ok(Self {
            sub_chunks,
            disk: BiomeDisk::Stored(stored),
        })
    }

    pub(crate) fn get(&self, index: usize, slot: usize) -> u32 {
        self.sub_chunks
            .get(index)
            .map_or_else(|| PLAINS_BIOME.cast_unsigned(), |sub| sub.block(slot))
    }

    pub(crate) fn set(&mut self, index: usize, slot: usize, biome: u32) -> bool {
        let Some(sub_chunk) = self.sub_chunks.get_mut(index) else {
            return false;
        };
        if sub_chunk.block(slot) == biome {
            return false;
        }
        Arc::make_mut(sub_chunk).set(slot, biome);
        self.mark_edited();
        true
    }

    pub(crate) fn paint(&mut self, biomes: &[u32]) {
        let mut layer = SubChunk::filled(biomes.first().copied().unwrap_or_default());
        for (first_slot, biome) in (0..).step_by(16).zip(biomes) {
            for slot in first_slot..first_slot + 16 {
                layer.set(slot, *biome);
            }
        }
        let layer = Arc::new(layer);
        self.sub_chunks = std::array::from_fn(|_| Arc::clone(&layer));
        self.mark_edited();
    }

    fn mark_edited(&mut self) {
        let heightmap = match &self.disk {
            BiomeDisk::Plains => Bytes::from_static(EMPTY_HEIGHTMAP),
            BiomeDisk::Stored(stored) => Bytes::copy_from_slice(&stored[..HEIGHTMAP_BYTES]),
            BiomeDisk::Edited(_) => return,
        };
        self.disk = BiomeDisk::Edited(heightmap);
    }

    pub(crate) fn stored(&self) -> Bytes {
        match &self.disk {
            BiomeDisk::Plains => PLAINS.1.clone(),
            BiomeDisk::Stored(stored) => stored.clone(),
            BiomeDisk::Edited(heightmap) => self.encode_disk(heightmap),
        }
    }

    fn encode_disk(&self, heightmap: &[u8]) -> Bytes {
        let mut bytes = BytesMut::with_capacity(heightmap.len() + SUB_CHUNKS_PER_COLUMN * 5);
        let mut writer = Writer::new(&mut bytes);
        writer.write_slice(heightmap);
        self.write_layers(&mut writer, SubChunk::write_biomes_disk);
        bytes.freeze()
    }

    pub(crate) fn write(&self, writer: &mut Writer<'_>) {
        self.write_layers(writer, SubChunk::write);
    }

    fn write_layers(
        &self,
        writer: &mut Writer<'_>,
        write_sub_chunk: fn(&SubChunk, &mut Writer<'_>),
    ) {
        for (index, sub_chunk) in self.sub_chunks.iter().enumerate() {
            if let Some(previous) = index.checked_sub(1).and_then(|i| self.sub_chunks.get(i))
                && (Arc::ptr_eq(sub_chunk, previous) || sub_chunk == previous)
            {
                writer.write_u8(REPEAT_PREVIOUS);
                continue;
            }
            write_sub_chunk(sub_chunk, writer);
        }
    }
}
