use std::collections::{BTreeMap, BTreeSet};

use meow_binary::Reader;

use crate::block::{InternalKey, put_length_prefixed, put_var_u32, put_var_u64};
use crate::error::Damage;
use crate::log::{records, recovered_records};
use crate::version::LEVEL_COUNT;

const COMPARATOR: u32 = 1;
const LOG_NUMBER: u32 = 2;
const NEXT_FILE: u32 = 3;
const LAST_SEQUENCE: u32 = 4;
const COMPACTION: u32 = 5;
const REMOVED_TABLE: u32 = 6;
const ADDED_TABLE: u32 = 7;
const PREVIOUS_LOG: u32 = 9;

const KEY_ORDER: &[u8] = b"leveldb.BytewiseComparator";

#[derive(Debug, Default)]
pub(crate) struct Manifest {
    pub(crate) tables: BTreeSet<u64>,
    log: u64,
    previous_log: u64,
}

impl Manifest {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self, Damage> {
        let mut manifest = Self::default();
        let mut tables = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for record in records(bytes)? {
            let limit = record.len();
            let mut reader = Reader::new(&record);
            let mut added = Vec::new();
            while reader.remaining() > 0 {
                let field = reader.read_var_u32()?;
                seen.insert(field);
                match field {
                    COMPARATOR => {
                        let order = reader.read_byte_array(limit)?;
                        if order != KEY_ORDER {
                            let order = String::from_utf8_lossy(order).into_owned();
                            return Err(Damage::KeyOrder(order));
                        }
                    }
                    LOG_NUMBER => manifest.log = reader.read_var_u64()?,
                    PREVIOUS_LOG => manifest.previous_log = reader.read_var_u64()?,
                    NEXT_FILE | LAST_SEQUENCE => {
                        reader.read_var_u64()?;
                    }
                    COMPACTION => {
                        reader.read_var_u32()?;
                        reader.read_byte_array(limit)?;
                    }
                    REMOVED_TABLE => {
                        tables.remove(&(reader.read_var_u32()?, reader.read_var_u64()?));
                    }
                    ADDED_TABLE => {
                        added.push((reader.read_var_u32()?, reader.read_var_u64()?));
                        reader.read_var_u64()?;
                        reader.read_byte_array(limit)?;
                        reader.read_byte_array(limit)?;
                    }
                    other => return Err(Damage::UnknownRecord(u64::from(other))),
                }
            }
            tables.extend(added);
        }
        if [LOG_NUMBER, NEXT_FILE, LAST_SEQUENCE]
            .iter()
            .any(|field| !seen.contains(field))
        {
            return Err(Damage::Incomplete);
        }
        manifest.tables = tables.into_iter().map(|(_, table)| table).collect();
        Ok(manifest)
    }

    pub(crate) fn uses_log(&self, number: u64) -> bool {
        number >= self.log || (number != 0 && self.previous_log == number)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TableSpec {
    pub(crate) level: usize,
    pub(crate) number: u64,
    pub(crate) size: u64,
    pub(crate) smallest: InternalKey,
    pub(crate) largest: InternalKey,
}

#[derive(Default)]
pub(crate) struct VersionEdit {
    pub(crate) comparator: bool,
    pub(crate) log_number: Option<u64>,
    pub(crate) previous_log: Option<u64>,
    pub(crate) next_file: Option<u64>,
    pub(crate) last_sequence: Option<u64>,
    pub(crate) compactions: Vec<(usize, InternalKey)>,
    pub(crate) removed: Vec<(usize, u64)>,
    pub(crate) added: Vec<TableSpec>,
}

impl VersionEdit {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.comparator {
            put_var_u32(&mut out, COMPARATOR);
            put_length_prefixed(&mut out, KEY_ORDER);
        }
        if let Some(log_number) = self.log_number {
            put_var_u32(&mut out, LOG_NUMBER);
            put_var_u64(&mut out, log_number);
        }
        if let Some(previous_log) = self.previous_log {
            put_var_u32(&mut out, PREVIOUS_LOG);
            put_var_u64(&mut out, previous_log);
        }
        if let Some(next_file) = self.next_file {
            put_var_u32(&mut out, NEXT_FILE);
            put_var_u64(&mut out, next_file);
        }
        if let Some(last_sequence) = self.last_sequence {
            put_var_u32(&mut out, LAST_SEQUENCE);
            put_var_u64(&mut out, last_sequence);
        }
        for (level, key) in &self.compactions {
            put_var_u32(&mut out, COMPACTION);
            put_var_u32(&mut out, *level as u32);
            put_length_prefixed(&mut out, &key.encode());
        }
        for (level, number) in &self.removed {
            put_var_u32(&mut out, REMOVED_TABLE);
            put_var_u32(&mut out, *level as u32);
            put_var_u64(&mut out, *number);
        }
        for spec in &self.added {
            put_var_u32(&mut out, ADDED_TABLE);
            put_var_u32(&mut out, spec.level as u32);
            put_var_u64(&mut out, spec.number);
            put_var_u64(&mut out, spec.size);
            put_length_prefixed(&mut out, &spec.smallest.encode());
            put_length_prefixed(&mut out, &spec.largest.encode());
        }
        out
    }
}

pub(crate) struct LoadedManifest {
    pub(crate) tables: Vec<TableSpec>,
    pub(crate) compactions: [Option<InternalKey>; LEVEL_COUNT],
    pub(crate) log_number: u64,
    pub(crate) previous_log: u64,
    pub(crate) next_file: u64,
    pub(crate) last_sequence: u64,
    pub(crate) is_cut: bool,
}

impl LoadedManifest {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self, Damage> {
        let (records, is_cut) = recovered_records(bytes)?;
        let mut tables: BTreeMap<(usize, u64), TableSpec> = BTreeMap::new();
        let mut compactions: [Option<InternalKey>; LEVEL_COUNT] = Default::default();
        let mut log_number = 0_u64;
        let mut previous_log = 0_u64;
        let mut next_file = 0_u64;
        let mut last_sequence = 0_u64;
        let mut seen = BTreeSet::new();
        for record in records {
            let limit = record.len();
            let mut reader = Reader::new(&record);
            let mut added = Vec::new();
            while reader.remaining() > 0 {
                let field = reader.read_var_u32()?;
                seen.insert(field);
                match field {
                    COMPARATOR => {
                        let order = reader.read_byte_array(limit)?;
                        if order != KEY_ORDER {
                            let order = String::from_utf8_lossy(order).into_owned();
                            return Err(Damage::KeyOrder(order));
                        }
                    }
                    LOG_NUMBER => log_number = reader.read_var_u64()?,
                    PREVIOUS_LOG => previous_log = reader.read_var_u64()?,
                    NEXT_FILE => next_file = reader.read_var_u64()?,
                    LAST_SEQUENCE => last_sequence = reader.read_var_u64()?,
                    COMPACTION => {
                        let level = parse_level(reader.read_var_u32()?)?;
                        let key = InternalKey::decode(reader.read_byte_array(limit)?)?;
                        compactions[level] = Some(key);
                    }
                    REMOVED_TABLE => {
                        let level = parse_level(reader.read_var_u32()?)?;
                        let number = reader.read_var_u64()?;
                        tables.remove(&(level, number));
                    }
                    ADDED_TABLE => {
                        let level = parse_level(reader.read_var_u32()?)?;
                        let number = reader.read_var_u64()?;
                        let size = reader.read_var_u64()?;
                        let smallest = InternalKey::decode(reader.read_byte_array(limit)?)?;
                        let largest = InternalKey::decode(reader.read_byte_array(limit)?)?;
                        if smallest > largest {
                            return Err(Damage::Entry);
                        }
                        added.push(TableSpec {
                            level,
                            number,
                            size,
                            smallest,
                            largest,
                        });
                    }
                    other => return Err(Damage::UnknownRecord(u64::from(other))),
                }
            }
            for spec in added {
                tables.insert((spec.level, spec.number), spec);
            }
        }
        if [LOG_NUMBER, NEXT_FILE, LAST_SEQUENCE]
            .iter()
            .any(|field| !seen.contains(field))
        {
            return Err(Damage::Incomplete);
        }
        Ok(Self {
            tables: tables.into_values().collect(),
            compactions,
            log_number,
            previous_log,
            next_file,
            last_sequence,
            is_cut,
        })
    }

    pub(crate) fn uses_log(&self, number: u64) -> bool {
        number >= self.log_number || (number != 0 && number == self.previous_log)
    }
}

fn parse_level(raw: u32) -> Result<usize, Damage> {
    let level = usize::try_from(raw).map_err(|_| Damage::Entry)?;
    if level >= LEVEL_COUNT {
        return Err(Damage::Entry);
    }
    Ok(level)
}
