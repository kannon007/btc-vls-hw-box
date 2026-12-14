//! `vls-hw-transport`: `no_std + alloc` mutually authenticated Noise XK transport,
//! bounded VLS wire framing (up to 1 MiB, fixing upstream #597 and mitigating #596),
//! and both TCP stream and Serial/UART COBS-CRC32 framing codecs.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cobs;
pub mod error;
pub mod noise;
pub mod stream;
pub mod wire;

pub use cobs::{
    decode_cobs_crc32, encode_cobs_crc32, CobsStreamDecoder, COBS_DELIMITER, MAX_COBS_PAYLOAD_LEN,
};
pub use error::TransportError;
pub use noise::{
    NoiseKeypair, NoiseSession, NoiseXkInitiator, NoiseXkResponder, DEFAULT_PROLOGUE,
    MAX_NOISE_PACKET_LEN, MAX_NOISE_PLAINTEXT_LEN, NOISE_PROTOCOL_NAME,
};
#[cfg(feature = "std")]
pub use stream::StdIoStream;
pub use stream::{
    read_cleartext_request, read_cleartext_response, read_len_prefixed_bounded,
    write_cleartext_request, write_cleartext_response, write_len_prefixed, CobsNoiseChannel,
    NoiseStream, TransportRead, TransportWrite,
};
pub use wire::{
    decode_vls_message_bounded, ResponseStatus, WireRequest, WireResponse, MAX_FRAME_SIZE,
    MAX_WIRE_ENVELOPE_SIZE, REQUEST_HEADER_LEN, REQUEST_MAGIC, RESPONSE_HEADER_LEN, RESPONSE_MAGIC,
};
