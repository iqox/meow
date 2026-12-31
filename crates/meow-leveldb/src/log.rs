use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

use meow_binary::Reader;

use crate::block::{put_var_u32, var_u32_len};
use crate::checksum::masked_crc32c;
use crate::error::{Damage, LevelDbError};

const BLOCK_BYTES: usize = 32 * 1024;
const HEADER_BYTES: usize = 7;
const FULL: u8 = 1;
const FIRST: u8 = 2;
const MIDDLE: u8 = 3;
const LAST: u8 = 4;

const DELETE: u8 = 0;
const PUT: u8 = 1;

pub(crate) type Operation<'a> = (&'a [u8], u64, Option<&'a [u8]>);

pub(crate) fn records(bytes: &[u8]) -> Result<Vec<Vec<u8>>, Damage> {
    let mut records = Vec::new();
    let mut unfinished: Option<Vec<u8>> = None;
    for block in bytes.chunks(BLOCK_BYTES) {
        let mut block = block;
        while let Some((header, rest)) = block.split_at_checked(HEADER_BYTES) {
            let mut reader = Reader::new(header);
            let checksum = reader.read_u32_le()?;
            let length = usize::from(reader.read_u16_le()?);
            let kind = reader.read_u8()?;
            if kind == 0 && length == 0 {
                break;
            }
            let Some((payload, rest)) = rest.split_at_checked(length) else {
                if bytes.as_ptr_range().end == block.as_ptr_range().end {
                    return Ok(records);
                }
                return Err(Damage::Fragment);
            };
            if masked_crc32c([&[kind], payload]) != checksum {
                return Err(Damage::Checksum);
            }
            match (kind, unfinished.take()) {
                (FULL, None) => records.push(payload.to_vec()),
                (FIRST, None) => unfinished = Some(payload.to_vec()),
                (MIDDLE, Some(mut record)) => {
                    record.extend(payload);
                    unfinished = Some(record);
                }
                (LAST, Some(mut record)) => {
                    record.extend(payload);
                    records.push(record);
                }
                _ => return Err(Damage::Fragment),
            }
            block = rest;
        }
    }
    Ok(records)
}

pub(crate) fn operations(batch: &[u8]) -> Result<Vec<Operation<'_>>, Damage> {
    let mut reader = Reader::new(batch);
    let first = reader.read_u64_le()?;
    let count = reader.read_u32_le()?;
    let mut operations = Vec::new();
    for offset in 0..count {
        let sequence = first.checked_add(u64::from(offset)).ok_or(Damage::Entry)?;
        let kind = reader.read_u8()?;
        let key = reader.read_byte_array(batch.len())?;
        let value = match kind {
            PUT => Some(reader.read_byte_array(batch.len())?),
            DELETE => None,
            _ => return Err(Damage::UnknownRecord(u64::from(kind))),
        };
        operations.push((key, sequence, value));
    }
    if reader.remaining() != 0 {
        return Err(Damage::Entry);
    }
    Ok(operations)
}

pub(crate) fn finished_records(bytes: &[u8]) -> Result<Vec<Vec<u8>>, Damage> {
    let (records, stop) = read_records(bytes);
    match stop {
        Some((_, damage)) => Err(damage),
        None => Ok(records),
    }
}

pub(crate) fn recovered_records(bytes: &[u8]) -> Result<(Vec<Vec<u8>>, bool), Damage> {
    let (records, stop) = read_records(bytes);
    match stop {
        Some((at, damage)) if has_record_after(bytes, at) => Err(damage),
        stop => Ok((records, stop.is_some())),
    }
}

fn read_records(bytes: &[u8]) -> (Vec<Vec<u8>>, Option<(usize, Damage)>) {
    let mut records = Vec::new();
    let mut unfinished: Option<Vec<u8>> = None;
    let mut at = 0;
    while at < bytes.len() {
        let block_end = end_of_block(bytes, at);
        if block_end - at < HEADER_BYTES {
            if block_end == bytes.len() || bytes[at..block_end].iter().any(|byte| *byte != 0) {
                return (records, Some((at, Damage::Fragment)));
            }
            at = block_end;
            continue;
        }
        let (kind, payload) = match fragment(&bytes[at..block_end]) {
            Ok(fragment) => fragment,
            Err(damage) => return (records, Some((at, damage))),
        };
        match (kind, unfinished.take()) {
            (FULL, None) => records.push(payload.to_vec()),
            (FIRST, None) => unfinished = Some(payload.to_vec()),
            (MIDDLE, Some(mut record)) => {
                record.extend_from_slice(payload);
                unfinished = Some(record);
            }
            (LAST, Some(mut record)) => {
                record.extend_from_slice(payload);
                records.push(record);
            }
            _ => return (records, Some((at, Damage::Fragment))),
        }
        at += HEADER_BYTES + payload.len();
    }
    let stop = unfinished.map(|_| (bytes.len(), Damage::Fragment));
    (records, stop)
}

fn end_of_block(bytes: &[u8], at: usize) -> usize {
    ((at / BLOCK_BYTES + 1) * BLOCK_BYTES).min(bytes.len())
}

fn fragment(block: &[u8]) -> Result<(u8, &[u8]), Damage> {
    let (header, rest) = block
        .split_at_checked(HEADER_BYTES)
        .ok_or(Damage::Fragment)?;
    let mut reader = Reader::new(header);
    let checksum = reader.read_u32_le()?;
    let length = usize::from(reader.read_u16_le()?);
    let kind = reader.read_u8()?;
    let payload = rest.get(..length).ok_or(Damage::Fragment)?;
    if !(FULL..=LAST).contains(&kind) {
        return Err(Damage::Fragment);
    }
    if masked_crc32c([&[kind], payload]) != checksum {
        return Err(Damage::Checksum);
    }
    Ok((kind, payload))
}

fn has_record_after(bytes: &[u8], at: usize) -> bool {
    let starts_record = |block: &[u8]| matches!(fragment(block), Ok((FULL | FIRST, _)));
    let mut block_end = end_of_block(bytes, at);
    if (at + 1..block_end).any(|start| starts_record(&bytes[start..block_end])) {
        return true;
    }
    while block_end < bytes.len() {
        let mut start = block_end;
        block_end = end_of_block(bytes, start);
        while let Ok((kind, payload)) = fragment(&bytes[start..block_end]) {
            if kind == FULL || kind == FIRST {
                return true;
            }
            start += HEADER_BYTES + payload.len();
        }
    }
    false
}

pub(crate) fn encode_batch(
    first_sequence: u64,
    batch: &[(Vec<u8>, Option<Vec<u8>>)],
    max_key: usize,
    max_value: usize,
    max_batch: usize,
) -> Result<Vec<u8>, LevelDbError> {
    let count = u32::try_from(batch.len()).map_err(|_| LevelDbError::BatchTooLarge(usize::MAX))?;
    let mut total = 12_usize;
    for (key, value) in batch {
        if key.len() > max_key {
            return Err(LevelDbError::KeyTooLarge(key.len()));
        }
        let key_len = key.len() as u32;
        let mut entry_bytes = 1 + var_u32_len(key_len) + key.len();
        if let Some(val) = value {
            if val.len() > max_value {
                return Err(LevelDbError::ValueTooLarge(val.len()));
            }
            let val_len = val.len() as u32;
            entry_bytes = entry_bytes
                .saturating_add(var_u32_len(val_len))
                .saturating_add(val.len());
        }
        total = total.saturating_add(entry_bytes);
        if total > max_batch {
            return Err(LevelDbError::BatchTooLarge(total));
        }
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&first_sequence.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    for (key, value) in batch {
        match value {
            Some(val) => {
                out.push(PUT);
                put_var_u32(&mut out, key.len() as u32);
                out.extend_from_slice(key);
                put_var_u32(&mut out, val.len() as u32);
                out.extend_from_slice(val);
            }
            None => {
                out.push(DELETE);
                put_var_u32(&mut out, key.len() as u32);
                out.extend_from_slice(key);
            }
        }
    }
    Ok(out)
}

pub(crate) struct LogWriter {
    name: String,
    file: File,
    block_offset: usize,
}

impl LogWriter {
    pub(crate) fn create(folder: &Path, name: String) -> Result<Self, LevelDbError> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(folder.join(&name))
            .map_err(|s| LevelDbError::file(&name, s))?;
        Ok(Self {
            name,
            file,
            block_offset: 0,
        })
    }

    pub(crate) fn append(&mut self, payload: &[u8]) -> Result<(), LevelDbError> {
        let blocks = (payload.len() / (BLOCK_BYTES - HEADER_BYTES)) + 2;
        let mut out = Vec::with_capacity(payload.len() + blocks * HEADER_BYTES);
        let mut offset = self.block_offset;
        let mut left = payload;
        let mut begin = true;
        loop {
            let leftover = BLOCK_BYTES - offset;
            if leftover < HEADER_BYTES {
                if leftover > 0 {
                    out.extend_from_slice(&[0_u8; HEADER_BYTES][..leftover]);
                }
                offset = 0;
            }
            let room = BLOCK_BYTES - offset - HEADER_BYTES;
            let piece = left.len().min(room);
            let end = piece == left.len();
            let kind = match (begin, end) {
                (true, true) => FULL,
                (true, false) => FIRST,
                (false, false) => MIDDLE,
                (false, true) => LAST,
            };
            let (fragment, rest) = left.split_at(piece);
            let checksum = masked_crc32c([&[kind], fragment]);
            out.extend_from_slice(&checksum.to_le_bytes());
            out.extend_from_slice(&(piece as u16).to_le_bytes());
            out.push(kind);
            out.extend_from_slice(fragment);
            offset += HEADER_BYTES + piece;
            left = rest;
            begin = false;
            if end {
                break;
            }
        }
        self.file
            .write_all(&out)
            .map_err(|s| LevelDbError::file(&self.name, s))?;
        self.block_offset = offset;
        Ok(())
    }

    pub(crate) fn sync_data(&self) -> Result<(), LevelDbError> {
        self.file
            .sync_data()
            .map_err(|s| LevelDbError::file(&self.name, s))
    }

    pub(crate) fn sync_all(&self) -> Result<(), LevelDbError> {
        self.file
            .sync_all()
            .map_err(|s| LevelDbError::file(&self.name, s))
    }
}
