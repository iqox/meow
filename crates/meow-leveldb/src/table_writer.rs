use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::DeflateEncoder;

use crate::block::{BlockBuilder, InternalKey, shorten_separator};
use crate::checksum::masked_crc32c;
use crate::error::{Damage, LevelDbError};
use crate::manifest::TableSpec;
use crate::table::{BlockHandle, FOOTER_BYTES, MAGIC, RAW_DEFLATE, TRAILER_BYTES, UNCOMPRESSED};

const DATA_BLOCK_BYTES: usize = 160 * 1024;
const DATA_RESTARTS: usize = 16;
const INDEX_RESTARTS: usize = 1;

pub(crate) struct TableWriter {
    number: u64,
    name: String,
    path: PathBuf,
    writer: BufWriter<File>,
    offset: u64,
    data_block: BlockBuilder,
    index_block: BlockBuilder,
    pending_index: Option<(Vec<u8>, BlockHandle)>,
    smallest: Option<InternalKey>,
    largest: Option<InternalKey>,
    entries: u64,
}

impl TableWriter {
    pub(crate) fn create(folder: &Path, number: u64) -> Result<Self, LevelDbError> {
        let name = format!("{number:06}.ldb");
        let path = folder.join(&name);
        let file = File::create(&path).map_err(|s| LevelDbError::file(&name, s))?;
        Ok(Self {
            number,
            name,
            path,
            writer: BufWriter::new(file),
            offset: 0,
            data_block: BlockBuilder::new(DATA_RESTARTS),
            index_block: BlockBuilder::new(INDEX_RESTARTS),
            pending_index: None,
            smallest: None,
            largest: None,
            entries: 0,
        })
    }

    pub(crate) fn approx_size(&self) -> u64 {
        self.offset + self.data_block.estimated_bytes() as u64
    }

    pub(crate) fn add(&mut self, key: &InternalKey, value: &[u8]) -> Result<(), LevelDbError> {
        let encoded = key.encode();
        if let Some((last_key, handle)) = self.pending_index.take() {
            let separator = shorten_separator(&last_key, &encoded);
            let mut handle_bytes = Vec::with_capacity(20);
            handle.write_to(&mut handle_bytes);
            self.index_block.add(&separator, &handle_bytes);
        }
        if self.smallest.is_none() {
            self.smallest = Some(key.clone());
        }
        self.largest = Some(key.clone());
        self.data_block.add(&encoded, value);
        self.entries += 1;
        if self.data_block.estimated_bytes() >= DATA_BLOCK_BYTES {
            self.flush_data_block()?;
        }
        Ok(())
    }

    pub(crate) fn finish(mut self, level: usize) -> Result<Option<TableSpec>, LevelDbError> {
        if self.entries == 0 {
            self.abort();
            return Ok(None);
        }
        self.flush_data_block()?;
        if let Some((last_key, handle)) = self.pending_index.take() {
            let mut handle_bytes = Vec::with_capacity(20);
            handle.write_to(&mut handle_bytes);
            self.index_block.add(&last_key, &handle_bytes);
        }
        let mut meta_builder = BlockBuilder::new(1);
        let meta_raw = meta_builder.finish();
        let meta_handle = self.write_block(&meta_raw)?;
        let index_raw = self.index_block.finish();
        let index_handle = self.write_block(&index_raw)?;
        let mut footer = Vec::with_capacity(FOOTER_BYTES);
        meta_handle.write_to(&mut footer);
        index_handle.write_to(&mut footer);
        footer.resize(FOOTER_BYTES - 8, 0);
        footer.extend_from_slice(&MAGIC.to_le_bytes());
        self.writer
            .write_all(&footer)
            .map_err(|s| LevelDbError::file(&self.name, s))?;
        self.offset += FOOTER_BYTES as u64;
        let file = self
            .writer
            .into_inner()
            .map_err(|err| LevelDbError::file(&self.name, err.into_error()))?;
        file.sync_all()
            .map_err(|s| LevelDbError::file(&self.name, s))?;
        let (Some(smallest), Some(largest)) = (self.smallest, self.largest) else {
            return Err(Damage::Incomplete.of(&self.name));
        };
        Ok(Some(TableSpec {
            level,
            number: self.number,
            size: self.offset,
            smallest,
            largest,
        }))
    }

    pub(crate) fn abort(self) {
        drop(self.writer);
        let _ = fs::remove_file(&self.path);
    }

    fn flush_data_block(&mut self) -> Result<(), LevelDbError> {
        if self.data_block.is_empty() {
            return Ok(());
        }
        let last_key = self.data_block.last_key().to_vec();
        let raw = self.data_block.finish();
        let handle = self.write_block(&raw)?;
        self.pending_index = Some((last_key, handle));
        Ok(())
    }

    fn write_block(&mut self, raw: &[u8]) -> Result<BlockHandle, LevelDbError> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        let compressed = encoder
            .write_all(raw)
            .and_then(|()| encoder.finish())
            .map_err(|s| LevelDbError::file(&self.name, s))?;
        let (content, kind): (&[u8], u8) =
            if (compressed.len() as u64) * 8 <= (raw.len() as u64) * 7 {
                (&compressed, RAW_DEFLATE)
            } else {
                (raw, UNCOMPRESSED)
            };
        let handle = BlockHandle {
            offset: self.offset,
            length: content.len() as u64,
        };
        let checksum = masked_crc32c([content, &[kind]]);
        self.writer
            .write_all(content)
            .and_then(|()| self.writer.write_all(&[kind]))
            .and_then(|()| self.writer.write_all(&checksum.to_le_bytes()))
            .map_err(|s| LevelDbError::file(&self.name, s))?;
        self.offset += content.len() as u64 + TRAILER_BYTES as u64;
        Ok(handle)
    }
}
