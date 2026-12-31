use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use flate2::read::{DeflateDecoder, ZlibDecoder};
use meow_binary::Reader;

use crate::block::{BlockCursor, InternalKey, put_var_u64};
use crate::checksum::masked_crc32c;
use crate::error::{Damage, LevelDbError};

pub const MAX_BLOCK_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_KEY_BYTES: usize = 4 * 1024;

pub(crate) const FOOTER_BYTES: usize = 48;
pub(crate) const TRAILER_BYTES: usize = 5;
pub(crate) const MAGIC: u64 = 0xdb47_7524_8b80_fb57;

pub(crate) const UNCOMPRESSED: u8 = 0;
const ZLIB: u8 = 2;
pub(crate) const RAW_DEFLATE: u8 = 4;

pub(crate) type VisitEntry<'a, E> = dyn FnMut(&[u8], u64, &[u8]) -> Result<(), E> + 'a;

#[derive(Clone, Copy, Debug)]
pub(crate) struct BlockHandle {
    pub(crate) offset: u64,
    pub(crate) length: u64,
}

impl BlockHandle {
    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self, Damage> {
        Ok(Self {
            offset: reader.read_var_u64()?,
            length: reader.read_var_u64()?,
        })
    }

    pub(crate) fn write_to(self, out: &mut Vec<u8>) {
        put_var_u64(out, self.offset);
        put_var_u64(out, self.length);
    }
}

pub(crate) struct Table {
    name: String,
    file: File,
    size: u64,
}

impl Table {
    pub(crate) fn new(name: String, file: File) -> Result<Self, LevelDbError> {
        let size = match file.metadata() {
            Ok(metadata) => metadata.len(),
            Err(source) => return Err(LevelDbError::File { file: name, source }),
        };
        Ok(Self { name, file, size })
    }

    pub(crate) fn visit<E: From<LevelDbError>>(
        &mut self,
        visit: &mut VisitEntry<'_, E>,
    ) -> Result<(), E> {
        let index = self.index()?;
        let damaged = |damage: Damage| damage.of(&self.name);
        let mut blocks: Vec<BlockHandle> = Vec::new();
        let mut free_from = 0;
        for_each_entry(&index, |_, handle| {
            let handle = BlockHandle::read(&mut Reader::new(handle))?;
            if handle.offset < free_from {
                return Err(Damage::BlockOrder);
            }
            free_from = handle
                .offset
                .checked_add(handle.length)
                .and_then(|end| end.checked_add(TRAILER_BYTES as u64))
                .ok_or(Damage::BlockRange)?;
            blocks.push(handle);
            Ok::<(), Damage>(())
        })
        .map_err(damaged)?;
        let name = self.name.clone();
        for handle in blocks {
            let block = self.block(handle)?;
            let mut failed = None;
            let read = for_each_entry(&block, |key, value| {
                let (key, trailer) = key.split_last_chunk().ok_or(Damage::Entry)?;
                visit(key, u64::from_le_bytes(*trailer), value).map_err(|err| {
                    failed = Some(err);
                    Damage::Entry
                })
            });
            if let Some(err) = failed {
                return Err(err);
            }
            read.map_err(|damage| damage.of(&name))?;
        }
        Ok(())
    }

    fn index(&mut self) -> Result<Vec<u8>, LevelDbError> {
        let footer_at = self
            .size
            .checked_sub(FOOTER_BYTES as u64)
            .ok_or_else(|| Damage::Footer.of(&self.name))?;
        let footer = self.bytes(footer_at, FOOTER_BYTES)?;
        let handle = read_footer(&footer).map_err(|damage| damage.of(&self.name))?;
        self.block(handle)
    }

    fn block(&mut self, handle: BlockHandle) -> Result<Vec<u8>, LevelDbError> {
        let length = handle
            .length
            .checked_add(TRAILER_BYTES as u64)
            .filter(|length| {
                handle
                    .offset
                    .checked_add(*length)
                    .is_some_and(|end| end <= self.size)
            })
            .ok_or_else(|| Damage::BlockRange.of(&self.name))?;
        let length = usize::try_from(length)
            .ok()
            .filter(|length| *length <= MAX_BLOCK_BYTES)
            .ok_or_else(|| Damage::BlockSize.of(&self.name))?;
        let stored = self.bytes(handle.offset, length)?;
        unpack(stored).map_err(|damage| damage.of(&self.name))
    }

    fn bytes(&mut self, offset: u64, length: usize) -> Result<Vec<u8>, LevelDbError> {
        let mut bytes = vec![0; length];
        self.file
            .seek(SeekFrom::Start(offset))
            .and_then(|_| self.file.read_exact(&mut bytes))
            .map_err(|source| LevelDbError::File {
                file: self.name.clone(),
                source,
            })?;
        Ok(bytes)
    }
}

fn read_footer_handles(footer: &[u8]) -> Result<(BlockHandle, BlockHandle), Damage> {
    let (handles, magic) = footer.split_last_chunk().ok_or(Damage::Footer)?;
    if u64::from_le_bytes(*magic) != MAGIC {
        return Err(Damage::Footer);
    }
    let mut reader = Reader::new(handles);
    let meta = BlockHandle::read(&mut reader)?;
    let index = BlockHandle::read(&mut reader)?;
    Ok((meta, index))
}

fn read_footer(footer: &[u8]) -> Result<BlockHandle, Damage> {
    Ok(read_footer_handles(footer)?.1)
}

pub(crate) struct OpenedTable {
    name: String,
    file: File,
    size: u64,
    index: Vec<(InternalKey, BlockHandle)>,
}

impl OpenedTable {
    pub(crate) fn open(name: String, path: &Path) -> Result<Self, LevelDbError> {
        let file = File::open(path).map_err(|s| LevelDbError::file(&name, s))?;
        let size = file
            .metadata()
            .map_err(|s| LevelDbError::file(&name, s))?
            .len();
        let footer_at = size
            .checked_sub(FOOTER_BYTES as u64)
            .ok_or_else(|| Damage::Footer.of(&name))?;
        let mut footer = [0_u8; FOOTER_BYTES];
        read_at(&file, footer_at, &mut footer).map_err(|s| LevelDbError::file(&name, s))?;
        let (meta_handle, index_handle) = read_footer_handles(&footer).map_err(|d| d.of(&name))?;
        if meta_handle.offset != 0 || meta_handle.length != 0 {
            let _ = read_block_at(&file, size, &name, meta_handle)?;
        }
        let index_bytes = read_block_at(&file, size, &name, index_handle)?;
        let mut cursor = BlockCursor::new(name.clone(), Arc::from(index_bytes))?;
        let mut index: Vec<(InternalKey, BlockHandle)> = Vec::new();
        let mut free_from = 0_u64;
        while let Some((user_key, tag, raw_handle)) = cursor.next_entry()? {
            let mut reader = Reader::new(raw_handle);
            let handle = BlockHandle::read(&mut reader).map_err(|d| d.of(&name))?;
            if reader.remaining() != 0 {
                return Err(Damage::Entry.of(&name));
            }
            if handle.offset < free_from {
                return Err(Damage::BlockOrder.of(&name));
            }
            free_from = handle
                .offset
                .checked_add(handle.length)
                .and_then(|end| end.checked_add(TRAILER_BYTES as u64))
                .filter(|&end| end <= footer_at)
                .ok_or_else(|| Damage::BlockRange.of(&name))?;
            let separator = InternalKey::from_parts(user_key.to_vec(), tag);
            if let Some((prev, _)) = index.last()
                && separator <= *prev
            {
                return Err(Damage::BlockOrder.of(&name));
            }
            index.push((separator, handle));
        }
        Ok(Self {
            name,
            file,
            size,
            index,
        })
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn index(&self) -> &[(InternalKey, BlockHandle)] {
        &self.index
    }

    pub(crate) fn read_block(&self, handle: BlockHandle) -> Result<Arc<[u8]>, LevelDbError> {
        read_block_at(&self.file, self.size, &self.name, handle).map(Arc::from)
    }
}

fn read_block_at(
    file: &File,
    file_size: u64,
    name: &str,
    handle: BlockHandle,
) -> Result<Vec<u8>, LevelDbError> {
    let length = handle
        .length
        .checked_add(TRAILER_BYTES as u64)
        .filter(|len| {
            handle
                .offset
                .checked_add(*len)
                .is_some_and(|end| end <= file_size)
        })
        .ok_or_else(|| Damage::BlockRange.of(name))?;
    let length = usize::try_from(length)
        .ok()
        .filter(|&len| len <= MAX_BLOCK_BYTES)
        .ok_or_else(|| Damage::BlockSize.of(name))?;
    let mut stored = vec![0_u8; length];
    read_at(file, handle.offset, &mut stored).map_err(|s| LevelDbError::file(name, s))?;
    unpack(stored).map_err(|d| d.of(name))
}

#[cfg(unix)]
fn read_at(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buf, offset)
}

#[cfg(windows)]
fn read_at(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut filled = 0;
    while filled < buf.len() {
        let Some(at) = offset.checked_add(filled as u64) else {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "offset overflow",
            ));
        };
        let count = file.seek_read(&mut buf[filled..], at)?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected end of file",
            ));
        }
        filled += count;
    }
    Ok(())
}

fn unpack(mut stored: Vec<u8>) -> Result<Vec<u8>, Damage> {
    let (content, trailer) = stored
        .split_last_chunk::<TRAILER_BYTES>()
        .ok_or(Damage::BlockRange)?;
    let [compression, checksum @ ..] = *trailer;
    if masked_crc32c([content, &[compression]]) != u32::from_le_bytes(checksum) {
        return Err(Damage::Checksum);
    }
    match compression {
        UNCOMPRESSED => {
            stored.truncate(stored.len() - TRAILER_BYTES);
            Ok(stored)
        }
        ZLIB => inflate(ZlibDecoder::new(content)),
        RAW_DEFLATE => inflate(DeflateDecoder::new(content)),
        other => Err(Damage::Compression(other)),
    }
}

fn inflate(decoder: impl Read) -> Result<Vec<u8>, Damage> {
    let mut content = Vec::new();
    decoder
        .take(MAX_BLOCK_BYTES as u64 + 1)
        .read_to_end(&mut content)
        .map_err(|_| Damage::Compressed)?;
    if content.len() > MAX_BLOCK_BYTES {
        return Err(Damage::BlockSize);
    }
    Ok(content)
}

fn for_each_entry(
    block: &[u8],
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<(), Damage>,
) -> Result<(), Damage> {
    let (content, restarts) = block.split_last_chunk().ok_or(Damage::Entry)?;
    let entries = usize::try_from(u32::from_le_bytes(*restarts))
        .ok()
        .and_then(|restarts| content.len().checked_sub(restarts.checked_mul(4)?))
        .and_then(|end| content.get(..end))
        .ok_or(Damage::Entry)?;
    let mut reader = Reader::new(entries);
    let mut key = Vec::new();
    while reader.remaining() > 0 {
        let mut length = || -> Result<usize, Damage> {
            usize::try_from(reader.read_var_u32()?).map_err(|_| Damage::Entry)
        };
        let [shared, own, value] = [length()?, length()?, length()?];
        if shared > key.len() {
            return Err(Damage::Entry);
        }
        if shared.saturating_add(own) > MAX_KEY_BYTES {
            return Err(Damage::KeySize);
        }
        key.truncate(shared);
        key.extend(reader.read_slice(own)?);
        visit(&key, reader.read_slice(value)?)?;
    }
    Ok(())
}
