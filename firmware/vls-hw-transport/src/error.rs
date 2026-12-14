use alloc::string::String;
use core::fmt::{self, Display, Formatter};

/// Errors produced by `vls-hw-transport` framing, COBS-CRC32, Noise XK, and bounded VLS decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// Frame exceeds the configured hard limit (default 1 MiB).
    FrameTooLarge { len: usize, max: usize },
    /// Frame is shorter than the minimum required header length.
    ShortFrame,
    /// Framing magic bytes did not match expected protocol header.
    BadMagic,
    /// Invalid response status discriminant.
    InvalidStatus(u8),
    /// Trailing unparsed bytes remained after decoding a frame or VLS message.
    TrailingBytes(usize),
    /// Response sequence ID did not match the request sequence ID.
    SequenceMismatch { expected: u16, got: u16 },
    /// CRC32 integrity check failed on a COBS serial frame.
    InvalidCrc32,
    /// Malformed COBS byte stream.
    InvalidCobs,
    /// Noise XK handshake failed.
    HandshakeError(&'static str),
    /// Remote peer static public key is not in the authorized peer allowlist.
    UnauthorizedPeer,
    /// AEAD ChaCha20-Poly1305 decryption or authentication tag verification failed.
    DecryptFailed,
    /// Noise cipher nonce reached exhaustion (`u64::MAX`).
    NonceExhausted,
    /// Operation attempted in an invalid Noise handshake/transport state.
    UnexpectedState,
    /// Bounded VLS BOLT message decode error.
    ProtocolDecode(String),
    /// Underlying transport I/O error.
    Io(String),
}

impl Display for TransportError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameTooLarge { len, max } => {
                write!(f, "frame too large: {} bytes (max {})", len, max)
            }
            Self::ShortFrame => write!(f, "short frame"),
            Self::BadMagic => write!(f, "bad frame magic"),
            Self::InvalidStatus(s) => write!(f, "invalid response status byte {}", s),
            Self::TrailingBytes(n) => write!(f, "trailing unparsed bytes: {}", n),
            Self::SequenceMismatch { expected, got } => {
                write!(f, "sequence mismatch: expected {}, got {}", expected, got)
            }
            Self::InvalidCrc32 => write!(f, "COBS frame CRC32 mismatch"),
            Self::InvalidCobs => write!(f, "malformed COBS encoding"),
            Self::HandshakeError(msg) => write!(f, "Noise XK handshake error: {}", msg),
            Self::UnauthorizedPeer => write!(f, "Noise XK peer static key is not authorized"),
            Self::DecryptFailed => write!(f, "AEAD decryption/authentication failed"),
            Self::NonceExhausted => write!(f, "Noise cipher nonce exhausted"),
            Self::UnexpectedState => write!(f, "unexpected transport state"),
            Self::ProtocolDecode(msg) => write!(f, "VLS protocol decode error: {}", msg),
            Self::Io(msg) => write!(f, "transport I/O error: {}", msg),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TransportError {}
