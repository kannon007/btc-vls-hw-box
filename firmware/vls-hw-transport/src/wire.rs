use alloc::boxed::Box;
use alloc::format;
use alloc::string::ToString;
use alloc::vec::Vec;

use vls_protocol::msgs::{self, DeBolt, Message};
use vls_protocol::serde_bolt::{io::Cursor, take::Take, ReadBigEndian};

use crate::error::TransportError;

/// Maximum supported VLS wire frame payload size: 1 MiB.
///
/// Fixes upstream VLS issue #597 where large PSBTs and replies exceeded the
/// hardcoded 128 KiB buffer limit and panicked.
pub const MAX_FRAME_SIZE: usize = 1024 * 1024;

/// Maximum encoded wire envelope size (request header + 1 MiB payload).
pub const MAX_WIRE_ENVELOPE_SIZE: usize = REQUEST_HEADER_LEN + MAX_FRAME_SIZE;

/// Upstream `vls_protocol::msgs::from_vec` internal maximum size (128 KiB).
pub const UPSTREAM_VLS_MSG_LIMIT: usize = 128 * 1024;

/// Request frame magic prefix (matches VLS serial request header magic).
pub const REQUEST_MAGIC: u16 = 0xAA55;

/// Response frame magic prefix (matches VLS serial response header magic).
pub const RESPONSE_MAGIC: u16 = 0x5AA5;

/// Fixed byte length of a `WireRequest` header:
/// `magic(2) + sequence(2) + dbid(8) + peer_id(33) + payload_len(4) = 49`.
pub const REQUEST_HEADER_LEN: usize = 49;

/// Fixed byte length of a `WireResponse` header:
/// `magic(2) + sequence(2) + status(1) + payload_len(4) = 9`.
pub const RESPONSE_HEADER_LEN: usize = 9;

/// Structured hardware signer response status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ResponseStatus {
    /// Request handled and committed cleanly; payload is BOLT-encoded VLS reply.
    Ok = 0,
    /// Temporary error (retryable, e.g. waiting for chain sync).
    TemporaryError = 1,
    /// Signing failed cleanly without state corruption.
    SigningError = 2,
    /// VLS policy or physical approval rejected the operation.
    PolicyError = 3,
    /// Hardware anti-rollback or tamper check tripped; signer is hard-halted.
    HaltedRollback = 4,
    /// Malformed or unsupported protocol message.
    ProtocolError = 5,
    /// Physical hardware mode switch prohibits this operation (e.g. Setup mode).
    ModeRestricted = 6,
}

impl TryFrom<u8> for ResponseStatus {
    type Error = TransportError;

    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0 => Ok(Self::Ok),
            1 => Ok(Self::TemporaryError),
            2 => Ok(Self::SigningError),
            3 => Ok(Self::PolicyError),
            4 => Ok(Self::HaltedRollback),
            5 => Ok(Self::ProtocolError),
            6 => Ok(Self::ModeRestricted),
            other => Err(TransportError::InvalidStatus(other)),
        }
    }
}

/// Framed VLS request envelope exchanged between host proxy and hardware box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireRequest {
    /// Monotonic request sequence number echoed in the matching `WireResponse`.
    pub sequence: u16,
    /// Channel database ID (`0` for init/root handler, `> 0` for per-channel handler).
    pub dbid: u64,
    /// 33-byte compressed peer public key (all-zero when `dbid == 0`).
    pub peer_id: [u8; 33],
    /// Raw BOLT-encoded VLS message (2-byte BE message type + body), up to `MAX_FRAME_SIZE`.
    pub payload: Vec<u8>,
}

impl WireRequest {
    /// Create a root-level (`dbid = 0`) request.
    pub fn root(sequence: u16, payload: Vec<u8>) -> Self {
        Self { sequence, dbid: 0, peer_id: [0u8; 33], payload }
    }

    /// Create a channel-scoped (`dbid > 0`) request.
    pub fn channel(sequence: u16, dbid: u64, peer_id: [u8; 33], payload: Vec<u8>) -> Self {
        Self { sequence, dbid, peer_id, payload }
    }

    /// Encode this request into its deterministic wire envelope.
    pub fn encode(&self) -> Result<Vec<u8>, TransportError> {
        if self.payload.len() > MAX_FRAME_SIZE {
            return Err(TransportError::FrameTooLarge {
                len: self.payload.len(),
                max: MAX_FRAME_SIZE,
            });
        }
        let mut out = Vec::with_capacity(REQUEST_HEADER_LEN + self.payload.len());
        out.extend_from_slice(&REQUEST_MAGIC.to_be_bytes());
        out.extend_from_slice(&self.sequence.to_be_bytes());
        out.extend_from_slice(&self.dbid.to_be_bytes());
        out.extend_from_slice(&self.peer_id);
        out.extend_from_slice(&(self.payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    /// Decode and strictly bound-check a `WireRequest` from an exact frame slice.
    pub fn decode(bytes: &[u8]) -> Result<Self, TransportError> {
        if bytes.len() < REQUEST_HEADER_LEN {
            return Err(TransportError::ShortFrame);
        }
        let magic = u16::from_be_bytes([bytes[0], bytes[1]]);
        if magic != REQUEST_MAGIC {
            return Err(TransportError::BadMagic);
        }
        let sequence = u16::from_be_bytes([bytes[2], bytes[3]]);
        let dbid = u64::from_be_bytes(bytes[4..12].try_into().unwrap());
        let mut peer_id = [0u8; 33];
        peer_id.copy_from_slice(&bytes[12..45]);
        let payload_len = u32::from_be_bytes(bytes[45..49].try_into().unwrap()) as usize;
        if payload_len > MAX_FRAME_SIZE {
            return Err(TransportError::FrameTooLarge { len: payload_len, max: MAX_FRAME_SIZE });
        }
        let expected_total = REQUEST_HEADER_LEN
            .checked_add(payload_len)
            .ok_or(TransportError::FrameTooLarge { len: payload_len, max: MAX_FRAME_SIZE })?;
        if bytes.len() < expected_total {
            return Err(TransportError::ShortFrame);
        }
        if bytes.len() > expected_total {
            return Err(TransportError::TrailingBytes(bytes.len() - expected_total));
        }
        Ok(Self { sequence, dbid, peer_id, payload: bytes[REQUEST_HEADER_LEN..].to_vec() })
    }
}

/// Framed VLS response envelope sent from hardware box back to host proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireResponse {
    /// Echoed sequence number from the corresponding `WireRequest`.
    pub sequence: u16,
    /// Structured status code.
    pub status: ResponseStatus,
    /// BOLT-encoded VLS reply when `status == ResponseStatus::Ok`, or UTF-8 error message otherwise.
    pub payload: Vec<u8>,
}

impl WireResponse {
    /// Construct a successful response carrying a BOLT-encoded VLS reply.
    pub fn ok(sequence: u16, payload: Vec<u8>) -> Self {
        Self { sequence, status: ResponseStatus::Ok, payload }
    }

    /// Construct a structured error response carrying a UTF-8 diagnostic string.
    pub fn error(sequence: u16, status: ResponseStatus, message: &str) -> Self {
        Self { sequence, status, payload: message.as_bytes().to_vec() }
    }

    /// Return UTF-8 error string when `status != ResponseStatus::Ok`.
    pub fn error_message(&self) -> Option<&str> {
        if self.status == ResponseStatus::Ok {
            None
        } else {
            core::str::from_utf8(&self.payload).ok()
        }
    }

    /// Encode this response into its deterministic wire envelope.
    pub fn encode(&self) -> Result<Vec<u8>, TransportError> {
        if self.payload.len() > MAX_FRAME_SIZE {
            return Err(TransportError::FrameTooLarge {
                len: self.payload.len(),
                max: MAX_FRAME_SIZE,
            });
        }
        let mut out = Vec::with_capacity(RESPONSE_HEADER_LEN + self.payload.len());
        out.extend_from_slice(&RESPONSE_MAGIC.to_be_bytes());
        out.extend_from_slice(&self.sequence.to_be_bytes());
        out.push(self.status as u8);
        out.extend_from_slice(&(self.payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    /// Decode and strictly bound-check a `WireResponse` from an exact frame slice.
    pub fn decode(bytes: &[u8]) -> Result<Self, TransportError> {
        if bytes.len() < RESPONSE_HEADER_LEN {
            return Err(TransportError::ShortFrame);
        }
        let magic = u16::from_be_bytes([bytes[0], bytes[1]]);
        if magic != RESPONSE_MAGIC {
            return Err(TransportError::BadMagic);
        }
        let sequence = u16::from_be_bytes([bytes[2], bytes[3]]);
        let status = ResponseStatus::try_from(bytes[4])?;
        let payload_len = u32::from_be_bytes(bytes[5..9].try_into().unwrap()) as usize;
        if payload_len > MAX_FRAME_SIZE {
            return Err(TransportError::FrameTooLarge { len: payload_len, max: MAX_FRAME_SIZE });
        }
        let expected_total = RESPONSE_HEADER_LEN
            .checked_add(payload_len)
            .ok_or(TransportError::FrameTooLarge { len: payload_len, max: MAX_FRAME_SIZE })?;
        if bytes.len() < expected_total {
            return Err(TransportError::ShortFrame);
        }
        if bytes.len() > expected_total {
            return Err(TransportError::TrailingBytes(bytes.len() - expected_total));
        }
        Ok(Self { sequence, status, payload: bytes[RESPONSE_HEADER_LEN..].to_vec() })
    }
}

fn decode_large_variant<T: DeBolt>(payload: &[u8]) -> Result<T, TransportError> {
    let mut cursor = Cursor::new(payload);
    let mut take = Take::new(Box::new(&mut cursor), payload.len() as u64);
    let msg_type = take
        .read_u16_be()
        .map_err(|e| TransportError::ProtocolDecode(format!("read message type: {:?}", e)))?;
    if msg_type != T::TYPE {
        return Err(TransportError::ProtocolDecode(format!(
            "unexpected message type {}, expected {}",
            msg_type,
            T::TYPE
        )));
    }
    let decoded = T::consensus_decode(&mut take)
        .map_err(|e| TransportError::ProtocolDecode(format!("consensus decode: {:?}", e)))?;
    if !take.is_empty() {
        return Err(TransportError::TrailingBytes(take.remaining() as usize));
    }
    Ok(decoded)
}

/// Strictly bounded VLS BOLT message decoder supporting payloads up to `MAX_FRAME_SIZE` (1 MiB).
///
/// - Rejects frames `< 2` bytes or `> MAX_FRAME_SIZE` immediately.
/// - For payloads `<= 128 KiB`, uses upstream `vls_protocol::msgs::from_vec`.
/// - For payloads `128 KiB < len <= 1 MiB` (fixing upstream #597 for large PSBTs / replies / block
///   chunks), decodes large-payload VLS message variants via bounded `Take` + `consensus_decode`
///   and verifies zero trailing bytes (mitigating upstream #596).
pub fn decode_vls_message_bounded(payload: &[u8]) -> Result<Message, TransportError> {
    if payload.len() < 2 {
        return Err(TransportError::ShortFrame);
    }
    if payload.len() > MAX_FRAME_SIZE {
        return Err(TransportError::FrameTooLarge { len: payload.len(), max: MAX_FRAME_SIZE });
    }
    if payload.len() <= UPSTREAM_VLS_MSG_LIMIT {
        return msgs::from_vec(payload.to_vec())
            .map_err(|e| TransportError::ProtocolDecode(e.to_string()));
    }

    let msg_type = u16::from_be_bytes([payload[0], payload[1]]);
    match msg_type {
        msgs::SignWithdrawal::TYPE => {
            Ok(Message::SignWithdrawal(decode_large_variant(payload)?))
        }
        msgs::SignWithdrawalReply::TYPE => {
            Ok(Message::SignWithdrawalReply(decode_large_variant(payload)?))
        }
        msgs::SignHtlcTxMingle::TYPE => {
            Ok(Message::SignHtlcTxMingle(decode_large_variant(payload)?))
        }
        msgs::SignHtlcTxMingleReply::TYPE => {
            Ok(Message::SignHtlcTxMingleReply(decode_large_variant(payload)?))
        }
        msgs::SignAnchorspend::TYPE => {
            Ok(Message::SignAnchorspend(decode_large_variant(payload)?))
        }
        msgs::SignAnchorspendReply::TYPE => {
            Ok(Message::SignAnchorspendReply(decode_large_variant(payload)?))
        }
        msgs::SignCommitmentTx::TYPE => {
            Ok(Message::SignCommitmentTx(decode_large_variant(payload)?))
        }
        msgs::AddBlock::TYPE => Ok(Message::AddBlock(decode_large_variant(payload)?)),
        msgs::BlockChunk::TYPE => Ok(Message::BlockChunk(decode_large_variant(payload)?)),
        msgs::CheckChannelStateSync::TYPE => {
            Ok(Message::CheckChannelStateSync(decode_large_variant(payload)?))
        }
        msgs::CheckChannelStateSyncReply::TYPE => {
            Ok(Message::CheckChannelStateSyncReply(decode_large_variant(payload)?))
        }
        other => Err(TransportError::ProtocolDecode(format!(
            "message type {} exceeds 128 KiB upstream limit ({} bytes) and is not a large-payload variant",
            other,
            payload.len()
        ))),
    }
}
