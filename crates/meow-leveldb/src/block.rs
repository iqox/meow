use std::cmp::Ordering;
use std::ops::Range;
use std::sync::Arc;

use meow_binary::Reader;

use crate::error::{Damage, LevelDbError};

pub(crate) const DELETE: u64 = 0;
pub(crate) const PUT: u64 = 1;
pub(crate) const MAX_SEQUENCE: u64 = (1_u64 << 56) - 1;
pub(crate) const MAX_USER_KEY_BYTES: usize = 4 * 1024;
pub(crate) type RawEntry<'a> = (&'a [u8], u64, &'a [u8]);

const TRAILER_KEY_BYTES: usize = 8;
const MAX_INTERNAL_KEY_BYTES: usize = MAX_USER_KEY_BYTES + TRAILER_KEY_BYTES;

pub(crate) fn var_u32_len(mut value: u32) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

pub(crate) fn put_var_u32(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub(crate) fn put_var_u64(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub(crate) fn put_length_prefixed(out: &mut Vec<u8>, bytes: &[u8]) {
    put_var_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct InternalKey {
    pub(crate) user_key: Vec<u8>,
    pub(crate) tag: u64,
}

impl InternalKey {
    pub(crate) fn new(user_key: Vec<u8>, sequence: u64, kind: u64) -> Self {
        Self {
            user_key,
            tag: (sequence << 8) | kind,
        }
    }

    pub(crate) fn from_parts(user_key: Vec<u8>, tag: u64) -> Self {
        Self { user_key, tag }
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, Damage> {
        let (user_key, tag) = split_internal(bytes)?;
        Ok(Self {
            user_key: user_key.to_vec(),
            tag,
        })
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.user_key.len() + TRAILER_KEY_BYTES);
        out.extend_from_slice(&self.user_key);
        out.extend_from_slice(&self.tag.to_le_bytes());
        out
    }
}

impl Ord for InternalKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.user_key
            .cmp(&other.user_key)
            .then_with(|| other.tag.cmp(&self.tag))
    }
}

impl PartialOrd for InternalKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub(crate) fn split_internal(bytes: &[u8]) -> Result<(&[u8], u64), Damage> {
    let (user_key, trailer) = bytes
        .split_last_chunk::<TRAILER_KEY_BYTES>()
        .ok_or(Damage::Entry)?;
    if user_key.len() > MAX_USER_KEY_BYTES {
        return Err(Damage::KeySize);
    }
    Ok((user_key, u64::from_le_bytes(*trailer)))
}

fn cmp_internal_to_target(
    encoded: &[u8],
    target_user: &[u8],
    target_tag: u64,
) -> Result<Ordering, Damage> {
    let (user, tag) = split_internal(encoded)?;
    Ok(user.cmp(target_user).then_with(|| target_tag.cmp(&tag)))
}

pub(crate) fn shorten_separator(last: &[u8], next: &[u8]) -> Vec<u8> {
    let (Ok((last_user, _)), Ok((next_user, _))) = (split_internal(last), split_internal(next))
    else {
        return last.to_vec();
    };
    let shared = last_user
        .iter()
        .zip(next_user)
        .take_while(|(a, b)| a == b)
        .count();
    if let (Some(&left), Some(&right)) = (last_user.get(shared), next_user.get(shared))
        && left < u8::MAX
        && left + 1 < right
    {
        let mut shortened = Vec::with_capacity(shared + 1 + TRAILER_KEY_BYTES);
        shortened.extend_from_slice(&last_user[..shared]);
        shortened.push(left + 1);
        shortened.extend_from_slice(&((MAX_SEQUENCE << 8) | PUT).to_le_bytes());
        return shortened;
    }
    last.to_vec()
}

pub(crate) struct BlockBuilder {
    restart_interval: usize,
    buffer: Vec<u8>,
    restarts: Vec<u32>,
    since_restart: usize,
    last_key: Vec<u8>,
}

impl BlockBuilder {
    pub(crate) fn new(restart_interval: usize) -> Self {
        Self {
            restart_interval,
            buffer: Vec::new(),
            restarts: vec![0],
            since_restart: 0,
            last_key: Vec::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub(crate) fn last_key(&self) -> &[u8] {
        &self.last_key
    }

    pub(crate) fn estimated_bytes(&self) -> usize {
        self.buffer.len() + (self.restarts.len() + 1) * 4
    }

    pub(crate) fn add(&mut self, key: &[u8], value: &[u8]) {
        let shared = if self.buffer.is_empty() {
            0
        } else if self.since_restart >= self.restart_interval {
            if let Ok(offset) = u32::try_from(self.buffer.len()) {
                self.restarts.push(offset);
                self.since_restart = 0;
            }
            0
        } else {
            self.last_key
                .iter()
                .zip(key)
                .take_while(|(a, b)| a == b)
                .count()
        };
        let own = key.len() - shared;
        put_var_u32(&mut self.buffer, shared as u32);
        put_var_u32(&mut self.buffer, own as u32);
        put_var_u32(&mut self.buffer, value.len() as u32);
        self.buffer.extend_from_slice(&key[shared..]);
        self.buffer.extend_from_slice(value);
        self.last_key.truncate(shared);
        self.last_key.extend_from_slice(&key[shared..]);
        self.since_restart += 1;
    }

    pub(crate) fn finish(&mut self) -> Vec<u8> {
        for offset in &self.restarts {
            self.buffer.extend_from_slice(&offset.to_le_bytes());
        }
        self.buffer
            .extend_from_slice(&(self.restarts.len() as u32).to_le_bytes());
        let finished = std::mem::take(&mut self.buffer);
        self.restarts.clear();
        self.restarts.push(0);
        self.since_restart = 0;
        self.last_key.clear();
        finished
    }
}

pub(crate) struct BlockCursor {
    name: String,
    bytes: Arc<[u8]>,
    entries_end: usize,
    restart_count: usize,
    next_offset: usize,
    key_buf: Vec<u8>,
    user_len: usize,
    tag: u64,
    value_range: Range<usize>,
    has_entry: bool,
}

impl BlockCursor {
    pub(crate) fn new(name: String, bytes: Arc<[u8]>) -> Result<Self, LevelDbError> {
        let (content, count_bytes) = bytes
            .split_last_chunk::<4>()
            .ok_or_else(|| Damage::Entry.of(&name))?;
        let restart_count = usize::try_from(u32::from_le_bytes(*count_bytes))
            .map_err(|_| Damage::Entry.of(&name))?;
        if restart_count == 0 {
            return Err(Damage::Entry.of(&name));
        }
        let entries_end = restart_count
            .checked_mul(4)
            .and_then(|restarts_len| content.len().checked_sub(restarts_len))
            .ok_or_else(|| Damage::Entry.of(&name))?;
        let mut prev_offset = 0_usize;
        for idx in 0..restart_count {
            let at = entries_end + idx * 4;
            let raw: [u8; 4] = content
                .get(at..at + 4)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| Damage::Entry.of(&name))?;
            let offset =
                usize::try_from(u32::from_le_bytes(raw)).map_err(|_| Damage::Entry.of(&name))?;
            if idx == 0 && offset != 0 {
                return Err(Damage::Entry.of(&name));
            }
            if entries_end == 0 && restart_count != 1 {
                return Err(Damage::Entry.of(&name));
            }
            if entries_end > 0 && (offset >= entries_end || (idx > 0 && offset <= prev_offset)) {
                return Err(Damage::Entry.of(&name));
            }
            prev_offset = offset;
        }
        Ok(Self {
            name,
            bytes,
            entries_end,
            restart_count,
            next_offset: 0,
            key_buf: Vec::new(),
            user_len: 0,
            tag: 0,
            value_range: 0..0,
            has_entry: false,
        })
    }

    pub(crate) fn current(&self) -> Option<RawEntry<'_>> {
        if !self.has_entry {
            return None;
        }
        let user_key = self.key_buf.get(..self.user_len)?;
        let value = self.bytes.get(self.value_range.clone())?;
        Some((user_key, self.tag, value))
    }

    pub(crate) fn next_entry(&mut self) -> Result<Option<RawEntry<'_>>, LevelDbError> {
        self.advance()?;
        Ok(self.current())
    }

    pub(crate) fn seek_to_first(&mut self) -> Result<(), LevelDbError> {
        self.next_offset = 0;
        self.key_buf.clear();
        self.has_entry = false;
        self.advance()
    }

    pub(crate) fn seek(&mut self, target_user: &[u8], target_tag: u64) -> Result<(), LevelDbError> {
        if self.entries_end == 0 {
            self.has_entry = false;
            return Ok(());
        }
        let mut low = 0;
        let mut high = self.restart_count;
        while low + 1 < high {
            let mid = low + (high - low) / 2;
            let key = self.restart_key(mid)?;
            if cmp_internal_to_target(key, target_user, target_tag)
                .map_err(|d| d.of(&self.name))?
                .is_lt()
            {
                low = mid;
            } else {
                high = mid;
            }
        }
        self.next_offset = self.restart_offset(low)?;
        self.key_buf.clear();
        self.has_entry = false;
        loop {
            self.advance()?;
            let Some((user, tag, _)) = self.current() else {
                return Ok(());
            };
            if user
                .cmp(target_user)
                .then_with(|| target_tag.cmp(&tag))
                .is_ge()
            {
                return Ok(());
            }
        }
    }

    pub(crate) fn advance(&mut self) -> Result<(), LevelDbError> {
        if self.next_offset >= self.entries_end {
            self.has_entry = false;
            return Ok(());
        }
        let slice = self
            .bytes
            .get(self.next_offset..self.entries_end)
            .ok_or_else(|| Damage::Entry.of(&self.name))?;
        let mut reader = Reader::new(slice);
        let damaged = |err| Damage::from(err).of(&self.name);
        let shared = usize::try_from(reader.read_var_u32().map_err(damaged)?)
            .map_err(|_| Damage::Entry.of(&self.name))?;
        let own = usize::try_from(reader.read_var_u32().map_err(damaged)?)
            .map_err(|_| Damage::Entry.of(&self.name))?;
        let val_len = usize::try_from(reader.read_var_u32().map_err(damaged)?)
            .map_err(|_| Damage::Entry.of(&self.name))?;
        if shared > self.key_buf.len() {
            return Err(Damage::Entry.of(&self.name));
        }
        if shared.saturating_add(own) > MAX_INTERNAL_KEY_BYTES {
            return Err(Damage::KeySize.of(&self.name));
        }
        let own_bytes = reader.read_slice(own).map_err(damaged)?;
        let _ = reader.read_slice(val_len).map_err(damaged)?;
        self.key_buf.truncate(shared);
        self.key_buf.extend_from_slice(own_bytes);
        let (user_key, tag) = split_internal(&self.key_buf).map_err(|d| d.of(&self.name))?;
        self.user_len = user_key.len();
        self.tag = tag;
        let consumed = slice.len() - reader.remaining();
        let value_end = self.next_offset + consumed;
        let value_start = value_end - val_len;
        self.value_range = value_start..value_end;
        self.next_offset = value_end;
        self.has_entry = true;
        Ok(())
    }

    fn restart_offset(&self, index: usize) -> Result<usize, LevelDbError> {
        let at = self.entries_end + index * 4;
        let raw: [u8; 4] = self
            .bytes
            .get(at..at + 4)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| Damage::Entry.of(&self.name))?;
        usize::try_from(u32::from_le_bytes(raw)).map_err(|_| Damage::Entry.of(&self.name))
    }

    fn restart_key(&self, index: usize) -> Result<&[u8], LevelDbError> {
        let offset = self.restart_offset(index)?;
        let slice = self
            .bytes
            .get(offset..self.entries_end)
            .ok_or_else(|| Damage::Entry.of(&self.name))?;
        let mut reader = Reader::new(slice);
        let damaged = |err| Damage::from(err).of(&self.name);
        let shared = reader.read_var_u32().map_err(damaged)?;
        if shared != 0 {
            return Err(Damage::Entry.of(&self.name));
        }
        let own = usize::try_from(reader.read_var_u32().map_err(damaged)?)
            .map_err(|_| Damage::Entry.of(&self.name))?;
        let _ = reader.read_var_u32().map_err(damaged)?;
        if own > MAX_INTERNAL_KEY_BYTES {
            return Err(Damage::KeySize.of(&self.name));
        }
        reader.read_slice(own).map_err(damaged)
    }
}
