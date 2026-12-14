#[cfg(feature = "std")]
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use rand_core::{CryptoRng, RngCore};

use crate::cobs::{encode_cobs_crc32, CobsStreamDecoder};
use crate::error::TransportError;
use crate::noise::{
    NoiseKeypair, NoiseSession, NoiseXkInitiator, NoiseXkResponder, MAX_NOISE_PACKET_LEN,
};
use crate::wire::{WireRequest, WireResponse, MAX_WIRE_ENVELOPE_SIZE};

/// Chunk cap used when reading length-prefixed frames to prevent OOM on forged length headers.
const BOUNDED_READ_STEP: usize = 8192;

/// `no_std`-compatible blocking byte reader abstraction.
///
/// Implement on `smoltcp` TCP sockets, STM32H7 USB CDC-ACM / UART ring buffers,
/// QEMU UART0, or wrap `std::io::Read` via [`StdIoStream`] on host.
pub trait TransportRead {
    /// Fill `buf` completely or return `TransportError::Io`.
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), TransportError>;
}

/// `no_std`-compatible blocking byte writer abstraction.
pub trait TransportWrite {
    /// Write all bytes in `buf` or return `TransportError::Io`.
    fn write_all(&mut self, buf: &[u8]) -> Result<(), TransportError>;

    /// Flush buffered bytes to the underlying link.
    fn flush(&mut self) -> Result<(), TransportError>;
}

/// Adapter exposing any `std::io::Read + std::io::Write` (e.g. `TcpStream`, PTY, UnixSocket)
/// as `TransportRead + TransportWrite`.
#[cfg(feature = "std")]
pub struct StdIoStream<S> {
    inner: S,
}

#[cfg(feature = "std")]
impl<S> StdIoStream<S> {
    /// Wrap a `std::io` stream.
    pub fn new(inner: S) -> Self {
        Self { inner }
    }

    /// Borrow the underlying stream.
    pub fn get_ref(&self) -> &S {
        &self.inner
    }

    /// Mutably borrow the underlying stream.
    pub fn get_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    /// Unwrap the underlying stream.
    pub fn into_inner(self) -> S {
        self.inner
    }
}

#[cfg(feature = "std")]
impl<S: std::io::Read> TransportRead for StdIoStream<S> {
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), TransportError> {
        self.inner
            .read_exact(buf)
            .map_err(|e| TransportError::Io(format!("read_exact: {}", e)))
    }
}

#[cfg(feature = "std")]
impl<S: std::io::Write> TransportWrite for StdIoStream<S> {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), TransportError> {
        self.inner
            .write_all(buf)
            .map_err(|e| TransportError::Io(format!("write_all: {}", e)))
    }

    fn flush(&mut self) -> Result<(), TransportError> {
        self.inner
            .flush()
            .map_err(|e| TransportError::Io(format!("flush: {}", e)))
    }
}

/// Write a 4-byte BE length-prefixed frame (strictly bounded by `max_len`).
pub fn write_len_prefixed<W: TransportWrite>(
    writer: &mut W,
    data: &[u8],
    max_len: usize,
) -> Result<(), TransportError> {
    if data.len() > max_len {
        return Err(TransportError::FrameTooLarge { len: data.len(), max: max_len });
    }
    writer.write_all(&(data.len() as u32).to_be_bytes())?;
    writer.write_all(data)?;
    writer.flush()
}

/// Read a 4-byte BE length-prefixed frame with bounded incremental allocation.
pub fn read_len_prefixed_bounded<R: TransportRead>(
    reader: &mut R,
    max_len: usize,
) -> Result<Vec<u8>, TransportError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > max_len {
        return Err(TransportError::FrameTooLarge { len, max: max_len });
    }
    let mut out = Vec::with_capacity(len.min(BOUNDED_READ_STEP));
    let mut tmp = vec![0u8; len.min(BOUNDED_READ_STEP)];
    let mut remaining = len;
    while remaining > 0 {
        let take = remaining.min(tmp.len());
        reader.read_exact(&mut tmp[..take])?;
        out.extend_from_slice(&tmp[..take]);
        remaining -= take;
    }
    Ok(out)
}

fn write_noise_packet_stream<W: TransportWrite>(
    writer: &mut W,
    pkt: &[u8],
) -> Result<(), TransportError> {
    if pkt.len() > MAX_NOISE_PACKET_LEN {
        return Err(TransportError::FrameTooLarge { len: pkt.len(), max: MAX_NOISE_PACKET_LEN });
    }
    writer.write_all(&(pkt.len() as u16).to_be_bytes())?;
    writer.write_all(pkt)?;
    writer.flush()
}

fn read_noise_packet_stream<R: TransportRead>(reader: &mut R) -> Result<Vec<u8>, TransportError> {
    let mut len_buf = [0u8; 2];
    reader.read_exact(&mut len_buf)?;
    let len = u16::from_be_bytes(len_buf) as usize;
    let mut out = Vec::with_capacity(len.min(BOUNDED_READ_STEP));
    let mut tmp = vec![0u8; len.min(BOUNDED_READ_STEP)];
    let mut remaining = len;
    while remaining > 0 {
        let take = remaining.min(tmp.len());
        reader.read_exact(&mut tmp[..take])?;
        out.extend_from_slice(&tmp[..take]);
        remaining -= take;
    }
    Ok(out)
}

/// Noise XK encrypted VLS RPC channel over a reliable byte stream (Ethernet TCP / Unix socket).
///
/// Supports full `MAX_FRAME_SIZE` (1 MiB) VLS payloads via automatic Noise packet chunking.
pub struct NoiseStream<T> {
    io: T,
    session: NoiseSession,
}

impl<T: TransportRead + TransportWrite> NoiseStream<T> {
    /// Perform a Noise XK initiator handshake (host proxy side) over `io`.
    pub fn handshake_initiator<R: RngCore + CryptoRng>(
        mut io: T,
        local_static: NoiseKeypair,
        remote_static: [u8; 32],
        prologue: &[u8],
        rng: &mut R,
    ) -> Result<Self, TransportError> {
        let mut hs = NoiseXkInitiator::new(local_static, remote_static, prologue);
        let msg1 = hs.write_msg1(rng, &[])?;
        write_noise_packet_stream(&mut io, &msg1)?;

        let msg2 = read_noise_packet_stream(&mut io)?;
        let _ = hs.read_msg2(&msg2)?;

        let (msg3, session) = hs.write_msg3(&[])?;
        write_noise_packet_stream(&mut io, &msg3)?;

        Ok(Self { io, session })
    }

    /// Perform a Noise XK responder handshake (hardware box side) over `io`.
    pub fn handshake_responder<R: RngCore + CryptoRng>(
        mut io: T,
        local_static: NoiseKeypair,
        authorized_peers: Vec<[u8; 32]>,
        prologue: &[u8],
        rng: &mut R,
    ) -> Result<Self, TransportError> {
        let mut hs = NoiseXkResponder::new(local_static, authorized_peers, prologue);
        let msg1 = read_noise_packet_stream(&mut io)?;
        let _ = hs.read_msg1(&msg1)?;

        let msg2 = hs.write_msg2(rng, &[])?;
        write_noise_packet_stream(&mut io, &msg2)?;

        let msg3 = read_noise_packet_stream(&mut io)?;
        let (_payload, session) = hs.read_msg3(&msg3)?;

        Ok(Self { io, session })
    }

    /// Access the active Noise session metadata (remote pubkey, handshake hash, SAS code).
    pub fn session(&self) -> &NoiseSession {
        &self.session
    }

    /// Send an encrypted arbitrary envelope up to `MAX_WIRE_ENVELOPE_SIZE`.
    pub fn send_frame(&mut self, plaintext: &[u8]) -> Result<(), TransportError> {
        let chunks = self.session.encrypt_message(plaintext)?;
        for chunk in chunks {
            write_noise_packet_stream(&mut self.io, &chunk)?;
        }
        Ok(())
    }

    /// Receive and decrypt a framed envelope up to `MAX_WIRE_ENVELOPE_SIZE`.
    pub fn recv_frame(&mut self) -> Result<Vec<u8>, TransportError> {
        let io = &mut self.io;
        self.session.decrypt_message_with(|| read_noise_packet_stream(io))
    }

    /// Send an encrypted `WireRequest` (host proxy -> hardware box).
    pub fn send_request(&mut self, req: &WireRequest) -> Result<(), TransportError> {
        let encoded = req.encode()?;
        self.send_frame(&encoded)
    }

    /// Receive and decrypt a `WireRequest` (hardware box side).
    pub fn recv_request(&mut self) -> Result<WireRequest, TransportError> {
        let raw = self.recv_frame()?;
        WireRequest::decode(&raw)
    }

    /// Send an encrypted `WireResponse` (hardware box -> host proxy).
    pub fn send_response(&mut self, resp: &WireResponse) -> Result<(), TransportError> {
        let encoded = resp.encode()?;
        self.send_frame(&encoded)
    }

    /// Receive and decrypt a `WireResponse` (host proxy side).
    pub fn recv_response(&mut self) -> Result<WireResponse, TransportError> {
        let raw = self.recv_frame()?;
        WireResponse::decode(&raw)
    }

    /// Consume the stream and recover the underlying I/O transport.
    pub fn into_inner(self) -> T {
        self.io
    }
}

fn write_cobs_packet<W: TransportWrite>(
    writer: &mut W,
    payload: &[u8],
) -> Result<(), TransportError> {
    let encoded = encode_cobs_crc32(payload)?;
    writer.write_all(&encoded)?;
    writer.flush()
}

fn read_cobs_packet<R: TransportRead>(
    reader: &mut R,
    decoder: &mut CobsStreamDecoder,
) -> Result<Vec<u8>, TransportError> {
    let mut byte = [0u8; 1];
    loop {
        reader.read_exact(&mut byte)?;
        if let Some(pkt) = decoder.push_byte(byte[0])? {
            return Ok(pkt);
        }
    }
}

/// Noise XK encrypted VLS RPC channel layered over COBS-CRC32 framed Serial/UART/USB CDC-ACM.
///
/// Every Noise packet (handshake or `<= 65535`-byte transport chunk) is wrapped in a
/// `0x00`-delimited COBS frame protected by an outer IEEE CRC32 for immediate serial noise rejection.
pub struct CobsNoiseChannel<T> {
    io: T,
    decoder: CobsStreamDecoder,
    session: NoiseSession,
}

impl<T: TransportRead + TransportWrite> CobsNoiseChannel<T> {
    /// Perform a Noise XK initiator handshake over COBS-CRC32 serial.
    pub fn handshake_initiator<R: RngCore + CryptoRng>(
        mut io: T,
        local_static: NoiseKeypair,
        remote_static: [u8; 32],
        prologue: &[u8],
        rng: &mut R,
    ) -> Result<Self, TransportError> {
        let mut decoder = CobsStreamDecoder::new(MAX_NOISE_PACKET_LEN);
        let mut hs = NoiseXkInitiator::new(local_static, remote_static, prologue);

        let msg1 = hs.write_msg1(rng, &[])?;
        write_cobs_packet(&mut io, &msg1)?;

        let msg2 = read_cobs_packet(&mut io, &mut decoder)?;
        let _ = hs.read_msg2(&msg2)?;

        let (msg3, session) = hs.write_msg3(&[])?;
        write_cobs_packet(&mut io, &msg3)?;

        Ok(Self { io, decoder, session })
    }

    /// Perform a Noise XK responder handshake over COBS-CRC32 serial.
    pub fn handshake_responder<R: RngCore + CryptoRng>(
        mut io: T,
        local_static: NoiseKeypair,
        authorized_peers: Vec<[u8; 32]>,
        prologue: &[u8],
        rng: &mut R,
    ) -> Result<Self, TransportError> {
        let mut decoder = CobsStreamDecoder::new(MAX_NOISE_PACKET_LEN);
        let mut hs = NoiseXkResponder::new(local_static, authorized_peers, prologue);

        let msg1 = read_cobs_packet(&mut io, &mut decoder)?;
        let _ = hs.read_msg1(&msg1)?;

        let msg2 = hs.write_msg2(rng, &[])?;
        write_cobs_packet(&mut io, &msg2)?;

        let msg3 = read_cobs_packet(&mut io, &mut decoder)?;
        let (_payload, session) = hs.read_msg3(&msg3)?;

        Ok(Self { io, decoder, session })
    }

    /// Access the active Noise session metadata.
    pub fn session(&self) -> &NoiseSession {
        &self.session
    }

    /// Send an encrypted frame (up to 1 MiB) over COBS-CRC32 serial chunks.
    pub fn send_frame(&mut self, plaintext: &[u8]) -> Result<(), TransportError> {
        let chunks = self.session.encrypt_message(plaintext)?;
        for chunk in chunks {
            write_cobs_packet(&mut self.io, &chunk)?;
        }
        Ok(())
    }

    /// Receive and decrypt a frame (up to 1 MiB) over COBS-CRC32 serial chunks.
    pub fn recv_frame(&mut self) -> Result<Vec<u8>, TransportError> {
        let io = &mut self.io;
        let decoder = &mut self.decoder;
        self.session.decrypt_message_with(|| read_cobs_packet(io, decoder))
    }

    /// Send an encrypted `WireRequest`.
    pub fn send_request(&mut self, req: &WireRequest) -> Result<(), TransportError> {
        let encoded = req.encode()?;
        self.send_frame(&encoded)
    }

    /// Receive and decrypt a `WireRequest`.
    pub fn recv_request(&mut self) -> Result<WireRequest, TransportError> {
        let raw = self.recv_frame()?;
        WireRequest::decode(&raw)
    }

    /// Send an encrypted `WireResponse`.
    pub fn send_response(&mut self, resp: &WireResponse) -> Result<(), TransportError> {
        let encoded = resp.encode()?;
        self.send_frame(&encoded)
    }

    /// Receive and decrypt a `WireResponse`.
    pub fn recv_response(&mut self) -> Result<WireResponse, TransportError> {
        let raw = self.recv_frame()?;
        WireResponse::decode(&raw)
    }

    /// Consume the channel and recover the underlying I/O transport.
    pub fn into_inner(self) -> T {
        self.io
    }
}

/// Cleartext framed envelope codec over a byte stream (for local loopback / QEMU debug only).
pub fn write_cleartext_request<W: TransportWrite>(
    writer: &mut W,
    req: &WireRequest,
) -> Result<(), TransportError> {
    let encoded = req.encode()?;
    write_len_prefixed(writer, &encoded, MAX_WIRE_ENVELOPE_SIZE)
}

/// Read a cleartext framed `WireRequest` from a byte stream.
pub fn read_cleartext_request<R: TransportRead>(
    reader: &mut R,
) -> Result<WireRequest, TransportError> {
    let raw = read_len_prefixed_bounded(reader, MAX_WIRE_ENVELOPE_SIZE)?;
    WireRequest::decode(&raw)
}

/// Write a cleartext framed `WireResponse` to a byte stream.
pub fn write_cleartext_response<W: TransportWrite>(
    writer: &mut W,
    resp: &WireResponse,
) -> Result<(), TransportError> {
    let encoded = resp.encode()?;
    write_len_prefixed(writer, &encoded, MAX_WIRE_ENVELOPE_SIZE)
}

/// Read a cleartext framed `WireResponse` from a byte stream.
pub fn read_cleartext_response<R: TransportRead>(
    reader: &mut R,
) -> Result<WireResponse, TransportError> {
    let raw = read_len_prefixed_bounded(reader, MAX_WIRE_ENVELOPE_SIZE)?;
    WireResponse::decode(&raw)
}
