use alloc::vec::Vec;

use crate::error::TransportError;
use crate::wire::MAX_WIRE_ENVELOPE_SIZE;

/// Zero-byte packet delimiter used by COBS serial framing.
pub const COBS_DELIMITER: u8 = 0x00;

/// Maximum raw unstuffed payload size supported by COBS-CRC32 framing (envelope + margin).
pub const MAX_COBS_PAYLOAD_LEN: usize = MAX_WIRE_ENVELOPE_SIZE + 64;

/// Compute the worst-case COBS-encoded length (excluding trailing `0x00`) for `raw_len` bytes.
#[inline]
pub const fn max_cobs_encoded_len(raw_len: usize) -> usize {
    raw_len + (raw_len / 254) + 1
}

/// Encode an arbitrary payload as `[COBS(payload || crc32_be)][0x00]`.
pub fn encode_cobs_crc32(payload: &[u8]) -> Result<Vec<u8>, TransportError> {
    if payload.len() > MAX_COBS_PAYLOAD_LEN {
        return Err(TransportError::FrameTooLarge {
            len: payload.len(),
            max: MAX_COBS_PAYLOAD_LEN,
        });
    }

    let crc = crc32fast::hash(payload).to_be_bytes();
    let raw_len = payload.len() + 4;
    let mut out = Vec::with_capacity(max_cobs_encoded_len(raw_len) + 1);

    let mut code_idx = 0usize;
    out.push(0); // placeholder for first COBS block code
    let mut code: u8 = 1;

    for &b in payload.iter().chain(crc.iter()) {
        if b == 0 {
            out[code_idx] = code;
            code_idx = out.len();
            out.push(0);
            code = 1;
        } else {
            out.push(b);
            code += 1;
            if code == 0xFF {
                out[code_idx] = code;
                code_idx = out.len();
                out.push(0);
                code = 1;
            }
        }
    }
    out[code_idx] = code;
    out.push(COBS_DELIMITER);
    Ok(out)
}

/// Decode a COBS frame (WITHOUT trailing `0x00` delimiter) and verify its trailing CRC32.
pub fn decode_cobs_crc32(encoded: &[u8]) -> Result<Vec<u8>, TransportError> {
    if encoded.is_empty() {
        return Err(TransportError::ShortFrame);
    }
    let max_enc = max_cobs_encoded_len(MAX_COBS_PAYLOAD_LEN + 4);
    if encoded.len() > max_enc {
        return Err(TransportError::FrameTooLarge { len: encoded.len(), max: max_enc });
    }

    let mut decoded = Vec::with_capacity(encoded.len());
    let mut idx = 0usize;
    while idx < encoded.len() {
        let code = encoded[idx];
        if code == 0 {
            return Err(TransportError::InvalidCobs);
        }
        idx += 1;
        let copy_len = (code - 1) as usize;
        if idx + copy_len > encoded.len() {
            return Err(TransportError::InvalidCobs);
        }
        for &b in &encoded[idx..idx + copy_len] {
            if b == 0 {
                return Err(TransportError::InvalidCobs);
            }
            decoded.push(b);
        }
        idx += copy_len;
        if code < 0xFF && idx < encoded.len() {
            decoded.push(0);
        }
    }

    if decoded.len() < 4 {
        return Err(TransportError::ShortFrame);
    }
    let payload_len = decoded.len() - 4;
    if payload_len > MAX_COBS_PAYLOAD_LEN {
        return Err(TransportError::FrameTooLarge {
            len: payload_len,
            max: MAX_COBS_PAYLOAD_LEN,
        });
    }
    let expected_crc = u32::from_be_bytes(decoded[payload_len..].try_into().unwrap());
    decoded.truncate(payload_len);
    let actual_crc = crc32fast::hash(&decoded);
    if actual_crc != expected_crc {
        return Err(TransportError::InvalidCrc32);
    }
    Ok(decoded)
}

/// Bounded streaming COBS-CRC32 decoder safe for untrusted UART/USB byte streams.
///
/// Automatically resyncs on `0x00` delimiters after corruption or overflow without
/// ever allocating beyond `max_encoded_len`.
pub struct CobsStreamDecoder {
    buf: Vec<u8>,
    max_encoded_len: usize,
    overflowed: bool,
}

impl CobsStreamDecoder {
    /// Create a decoder capped at `max_payload_len` bytes of decoded payload.
    pub fn new(max_payload_len: usize) -> Self {
        let capped = max_payload_len.min(MAX_COBS_PAYLOAD_LEN);
        Self {
            buf: Vec::new(),
            max_encoded_len: max_cobs_encoded_len(capped + 4),
            overflowed: false,
        }
    }

    /// Create a decoder with the default 1 MiB VLS envelope limit.
    pub fn default_vls() -> Self {
        Self::new(MAX_COBS_PAYLOAD_LEN)
    }

    /// Feed a single byte from UART/USB. Returns `Ok(Some(payload))` when a complete
    /// CRC32-verified frame finishes on `0x00`.
    pub fn push_byte(&mut self, byte: u8) -> Result<Option<Vec<u8>>, TransportError> {
        if byte == COBS_DELIMITER {
            if self.overflowed {
                self.overflowed = false;
                self.buf.clear();
                return Err(TransportError::FrameTooLarge {
                    len: self.max_encoded_len + 1,
                    max: self.max_encoded_len,
                });
            }
            if self.buf.is_empty() {
                // Consecutive delimiter / line idle sync byte; ignore cleanly.
                return Ok(None);
            }
            let res = decode_cobs_crc32(&self.buf);
            self.buf.clear();
            return res.map(Some);
        }

        if self.overflowed {
            return Ok(None);
        }

        if self.buf.len() >= self.max_encoded_len {
            self.overflowed = true;
            self.buf.clear();
            return Ok(None);
        }

        self.buf.push(byte);
        Ok(None)
    }

    /// Reset internal decoder state (e.g. on link reconnect).
    pub fn reset(&mut self) {
        self.buf.clear();
        self.overflowed = false;
    }
}
