use std::cell::RefCell;

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use snap::raw::{Decoder, Encoder, decompress_len, max_compress_len};

use crate::error::ProtocolError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompressionAlgorithm {
    Flate,
    Snappy,
    None,
}

impl CompressionAlgorithm {
    #[must_use]
    pub const fn wire_id(self) -> u8 {
        match self {
            Self::Flate => 0x00,
            Self::Snappy => 0x01,
            Self::None => 0xFF,
        }
    }

    pub const fn from_wire_id(id: u8) -> Result<Self, ProtocolError> {
        match id {
            0x00 => Ok(Self::Flate),
            0x01 => Ok(Self::Snappy),
            0xFF => Ok(Self::None),
            _ => Err(ProtocolError::UnknownCompressionAlgorithm(id)),
        }
    }

    #[must_use]
    pub const fn network_settings_id(self) -> u16 {
        match self {
            Self::Flate => 0x0000,
            Self::Snappy => 0x0001,
            Self::None => 0xFFFF,
        }
    }

    pub const fn from_network_settings_id(id: u16) -> Result<Self, ProtocolError> {
        match id {
            0x0000 => Ok(Self::Flate),
            0x0001 => Ok(Self::Snappy),
            0xFFFF => Ok(Self::None),
            _ => Err(ProtocolError::UnknownNetworkSettingsCompression(id)),
        }
    }
}

pub(crate) fn max_compressed_payload_len(max_decompressed_bytes: usize) -> usize {
    max_compress_len(max_decompressed_bytes)
}

const MAX_RETAINED_BUFFER_CAP: usize = 1024 * 1024;

thread_local! {
    static COMPRESSOR: RefCell<Compressor> = const { RefCell::new(Compressor::new()) };
}

pub(crate) fn compress<T>(
    algorithm: CompressionAlgorithm,
    level: u32,
    input: &[u8],
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T, ProtocolError> {
    COMPRESSOR.with_borrow_mut(|compressor| {
        compressor.buffered(
            |compressor, out| compressor.compress(algorithm, level, input, out),
            read,
        )
    })
}

pub(crate) fn decompress<T>(
    algorithm: CompressionAlgorithm,
    compressed: &[u8],
    max_bytes: usize,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T, ProtocolError> {
    COMPRESSOR.with_borrow_mut(|compressor| {
        compressor.buffered(
            |compressor, out| compressor.decompress(algorithm, compressed, max_bytes, out),
            read,
        )
    })
}

struct Compressor {
    flate_compress: Option<(u32, Compress)>,
    flate_decompress: Option<Decompress>,
    snappy_encoder: Option<Encoder>,
    snappy_decoder: Option<Decoder>,
    buffer: Vec<u8>,
}

impl Compressor {
    const fn new() -> Self {
        Self {
            flate_compress: None,
            flate_decompress: None,
            snappy_encoder: None,
            snappy_decoder: None,
            buffer: Vec::new(),
        }
    }

    fn buffered<T>(
        &mut self,
        fill: impl FnOnce(&mut Self, &mut Vec<u8>) -> Result<(), ProtocolError>,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<T, ProtocolError> {
        let mut buffer = std::mem::take(&mut self.buffer);
        let result = fill(self, &mut buffer).map(|()| read(&buffer));
        if buffer.capacity() <= MAX_RETAINED_BUFFER_CAP {
            self.buffer = buffer;
        }
        result
    }

    fn compress(
        &mut self,
        algorithm: CompressionAlgorithm,
        level: u32,
        input: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<(), ProtocolError> {
        out.clear();
        match algorithm {
            CompressionAlgorithm::None => {
                out.extend_from_slice(input);
                Ok(())
            }
            CompressionAlgorithm::Flate => self.compress_flate(level, input, out),
            CompressionAlgorithm::Snappy => self.compress_snappy(input, out),
        }
    }

    fn decompress(
        &mut self,
        algorithm: CompressionAlgorithm,
        compressed: &[u8],
        max_bytes: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), ProtocolError> {
        out.clear();
        match algorithm {
            CompressionAlgorithm::None => {
                if compressed.len() > max_bytes {
                    return Err(ProtocolError::DecompressedTooLarge { limit: max_bytes });
                }
                out.extend_from_slice(compressed);
                Ok(())
            }
            CompressionAlgorithm::Flate => self.decompress_flate(compressed, max_bytes, out),
            CompressionAlgorithm::Snappy => self.decompress_snappy(compressed, max_bytes, out),
        }
    }

    fn compress_flate(
        &mut self,
        level: u32,
        input: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<(), ProtocolError> {
        let compressor = match &mut self.flate_compress {
            Some((cached_level, state)) if *cached_level == level => {
                state.reset();
                state
            }
            slot => {
                let state = Compress::new(Compression::new(level), false);
                let (_, inserted) = slot.insert((level, state));
                inserted
            }
        };

        let chunk = input.len().clamp(256, 64 * 1024);
        out.reserve(chunk);

        loop {
            if out.len() == out.capacity() {
                out.reserve(chunk);
            }
            let offset = compressor.total_in() as usize;
            let remaining = input.get(offset..).unwrap_or(&[]);
            let before_in = compressor.total_in();
            let before_out = compressor.total_out();
            let status = compressor
                .compress_vec(remaining, out, FlushCompress::Finish)
                .map_err(|_| ProtocolError::CompressionFailed)?;

            match status {
                Status::StreamEnd => return Ok(()),
                Status::Ok | Status::BufError => {
                    if compressor.total_in() == before_in
                        && compressor.total_out() == before_out
                        && out.len() < out.capacity()
                    {
                        return Err(ProtocolError::CompressionFailed);
                    }
                }
            }
        }
    }

    fn decompress_flate(
        &mut self,
        compressed: &[u8],
        max_bytes: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), ProtocolError> {
        let decompressor = match &mut self.flate_decompress {
            Some(state) => {
                state.reset(false);
                state
            }
            slot => slot.insert(Decompress::new(false)),
        };

        let cap_limit = max_bytes.saturating_add(1);
        if out.capacity() > cap_limit {
            *out = Vec::new();
        }
        let initial_hint = compressed
            .len()
            .saturating_mul(2)
            .clamp(256, 32 * 1024)
            .min(cap_limit);
        if initial_hint == cap_limit {
            out.reserve_exact(initial_hint);
        } else {
            out.reserve(initial_hint);
        }

        loop {
            if out.len() > max_bytes {
                return Err(ProtocolError::DecompressedTooLarge { limit: max_bytes });
            }
            if out.len() == out.capacity() {
                let budget = cap_limit.saturating_sub(out.len());
                if budget == 0 {
                    return Err(ProtocolError::DecompressedTooLarge { limit: max_bytes });
                }
                if out.capacity().saturating_mul(2) > cap_limit {
                    out.reserve_exact(budget);
                } else {
                    out.reserve(budget.min(16 * 1024));
                }
            }

            let offset = decompressor.total_in() as usize;
            let remaining = compressed.get(offset..).unwrap_or(&[]);
            let before_in = decompressor.total_in();
            let before_out = decompressor.total_out();
            let status = decompressor
                .decompress_vec(remaining, out, FlushDecompress::None)
                .map_err(|_| ProtocolError::DecompressionFailed)?;

            if out.len() > max_bytes {
                return Err(ProtocolError::DecompressedTooLarge { limit: max_bytes });
            }

            match status {
                Status::StreamEnd => return Ok(()),
                Status::Ok | Status::BufError => {
                    if decompressor.total_in() == before_in
                        && decompressor.total_out() == before_out
                        && out.len() < out.capacity()
                    {
                        return Err(ProtocolError::DecompressionFailed);
                    }
                }
            }
        }
    }

    fn compress_snappy(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<(), ProtocolError> {
        let encoder = self.snappy_encoder.get_or_insert_with(Encoder::new);
        let max_len = max_compress_len(input.len());
        out.resize(max_len, 0);
        let written = encoder
            .compress(input, out)
            .map_err(|_| ProtocolError::CompressionFailed)?;
        out.truncate(written);
        Ok(())
    }

    fn decompress_snappy(
        &mut self,
        compressed: &[u8],
        max_bytes: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), ProtocolError> {
        let declared_len =
            decompress_len(compressed).map_err(|_| ProtocolError::DecompressionFailed)?;
        if declared_len > max_bytes {
            return Err(ProtocolError::DecompressedTooLarge { limit: max_bytes });
        }
        let decoder = self.snappy_decoder.get_or_insert_with(Decoder::new);
        out.resize(declared_len, 0);
        let written = decoder
            .decompress(compressed, out)
            .map_err(|_| ProtocolError::DecompressionFailed)?;
        if written > max_bytes {
            return Err(ProtocolError::DecompressedTooLarge { limit: max_bytes });
        }
        out.truncate(written);
        Ok(())
    }
}
