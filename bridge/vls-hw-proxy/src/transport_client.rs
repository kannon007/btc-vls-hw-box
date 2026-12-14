use std::fs::File;
use std::io::Cursor;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(unix)]
use anyhow::Context;
use anyhow::{anyhow, bail, Result};
use async_trait::async_trait;
use log::{debug, info, warn};
use rand::rngs::OsRng;
use vls_hw_transport::{
    decode_vls_message_bounded, read_cleartext_response, write_cleartext_request, CobsNoiseChannel,
    NoiseKeypair, NoiseStream, ResponseStatus, StdIoStream, WireRequest, WireResponse,
    MAX_FRAME_SIZE,
};
use vls_protocol::msgs::{self, DeBolt, Message, SerBolt};
use vls_protocol::serde_bolt::{self, take::Take, ReadBigEndian, WireString};
use vls_protocol_client::{ClientResult, Error as ClientError, SignerPort};

/// Endpoint specification for connecting to the VLS Hardware Box.
#[derive(Debug, Clone)]
pub enum TransportTarget {
    /// Isolated Ethernet / local TCP endpoint (`host:port`) with 4-byte BE length-prefixed Noise XK.
    Tcp(String),
    /// TCP serial bridge endpoint (`host:port`) speaking COBS-CRC32 + Noise XK (QEMU `-serial tcp:` / Renode UART).
    TcpCobs(String),
    /// Isolated USB CDC-ACM / UART / PTY serial device path (e.g. `/dev/ttyACM0` or PTY link).
    Serial(PathBuf),
}

/// Transport authentication configuration.
#[derive(Clone)]
pub enum TransportAuth {
    /// Mutually authenticated `Noise_XK_25519_ChaChaPoly_BLAKE2s` (production default).
    NoiseXk {
        local_static: NoiseKeypair,
        remote_static: [u8; 32],
        prologue: Vec<u8>,
    },
    /// Cleartext framed envelope (strictly for local QEMU UART debug benches without Noise keys).
    Cleartext,
}

enum ActiveChannel {
    TcpNoise(NoiseStream<StdIoStream<TcpStream>>),
    TcpCobsNoise(CobsNoiseChannel<StdIoStream<TcpStream>>),
    TcpCleartext(StdIoStream<TcpStream>),
    SerialNoise(CobsNoiseChannel<StdIoStream<File>>),
    SerialCleartext(StdIoStream<File>),
}

fn session_sas_code(handshake_hash: &[u8; 32]) -> String {
    let num = u32::from_be_bytes([
        handshake_hash[0],
        handshake_hash[1],
        handshake_hash[2],
        handshake_hash[3],
    ]) % 1_000_000;
    format!("{:06}", num)
}

impl ActiveChannel {
    fn send_request(&mut self, req: &WireRequest) -> Result<()> {
        match self {
            Self::TcpNoise(ch) => ch.send_request(req).map_err(|e| anyhow!("{}", e)),
            Self::TcpCobsNoise(ch) => ch.send_request(req).map_err(|e| anyhow!("{}", e)),
            Self::TcpCleartext(io) => write_cleartext_request(io, req).map_err(|e| anyhow!("{}", e)),
            Self::SerialNoise(ch) => ch.send_request(req).map_err(|e| anyhow!("{}", e)),
            Self::SerialCleartext(io) => {
                write_cleartext_request(io, req).map_err(|e| anyhow!("{}", e))
            }
        }
    }

    fn recv_response(&mut self) -> Result<WireResponse> {
        match self {
            Self::TcpNoise(ch) => ch.recv_response().map_err(|e| anyhow!("{}", e)),
            Self::TcpCobsNoise(ch) => ch.recv_response().map_err(|e| anyhow!("{}", e)),
            Self::TcpCleartext(io) => read_cleartext_response(io).map_err(|e| anyhow!("{}", e)),
            Self::SerialNoise(ch) => ch.recv_response().map_err(|e| anyhow!("{}", e)),
            Self::SerialCleartext(io) => read_cleartext_response(io).map_err(|e| anyhow!("{}", e)),
        }
    }

    fn sas_code(&self) -> Option<String> {
        match self {
            Self::TcpNoise(ch) => Some(session_sas_code(ch.session().handshake_hash())),
            Self::TcpCobsNoise(ch) => Some(session_sas_code(ch.session().handshake_hash())),
            Self::SerialNoise(ch) => Some(session_sas_code(ch.session().handshake_hash())),
            Self::TcpCleartext(_) | Self::SerialCleartext(_) => None,
        }
    }
}

/// Client speaking Noise XK + 1 MiB bounded VLS wire framing to BTC VLS Hardware Box.
pub struct HardwareBoxClient {
    channel: ActiveChannel,
    sequence: u16,
    is_ready: Arc<AtomicBool>,
    sas_code: Option<String>,
}

impl HardwareBoxClient {
    /// Establish an authenticated Noise XK (or explicit debug cleartext) connection to the signer.
    pub fn connect(target: &TransportTarget, auth: &TransportAuth) -> Result<Self> {
        let channel = match target {
            TransportTarget::Tcp(addr) => {
                let stream = connect_tcp_with_retry(addr, 30)?;
                stream.set_nodelay(true).ok();
                let io = StdIoStream::new(stream);
                match auth {
                    TransportAuth::NoiseXk { local_static, remote_static, prologue } => {
                        let ns = NoiseStream::handshake_initiator(
                            io,
                            local_static.clone(),
                            *remote_static,
                            prologue,
                            &mut OsRng,
                        )
                        .map_err(|e| anyhow!("Noise XK TCP handshake failed: {}", e))?;
                        info!(
                            "Connected to Hardware Box over Noise XK TCP {} (SAS={})",
                            addr,
                            session_sas_code(ns.session().handshake_hash())
                        );
                        ActiveChannel::TcpNoise(ns)
                    }
                    TransportAuth::Cleartext => {
                        warn!("Connected to {} in CLEARTEXT debug mode (non-production)", addr);
                        ActiveChannel::TcpCleartext(io)
                    }
                }
            }
            TransportTarget::TcpCobs(addr) => {
                let stream = connect_tcp_with_retry(addr, 30)?;
                stream.set_nodelay(true).ok();
                let io = StdIoStream::new(stream);
                match auth {
                    TransportAuth::NoiseXk { local_static, remote_static, prologue } => {
                        let ch = CobsNoiseChannel::handshake_initiator(
                            io,
                            local_static.clone(),
                            *remote_static,
                            prologue,
                            &mut OsRng,
                        )
                        .map_err(|e| anyhow!("Noise XK TCP-COBS handshake failed: {}", e))?;
                        info!(
                            "Connected to Hardware Box over Noise XK COBS-CRC32 TCP {} (SAS={})",
                            addr,
                            session_sas_code(ch.session().handshake_hash())
                        );
                        ActiveChannel::TcpCobsNoise(ch)
                    }
                    TransportAuth::Cleartext => {
                        warn!("Connected to {} in CLEARTEXT debug mode (non-production)", addr);
                        ActiveChannel::TcpCleartext(io)
                    }
                }
            }
            TransportTarget::Serial(path) => {
                let file = open_serial_raw_with_retry(path, 30)?;
                let io = StdIoStream::new(file);
                match auth {
                    TransportAuth::NoiseXk { local_static, remote_static, prologue } => {
                        let ch = CobsNoiseChannel::handshake_initiator(
                            io,
                            local_static.clone(),
                            *remote_static,
                            prologue,
                            &mut OsRng,
                        )
                        .map_err(|e| anyhow!("Noise XK Serial COBS-CRC32 handshake failed: {}", e))?;
                        info!(
                            "Connected to Hardware Box over Noise XK COBS-CRC32 Serial {} (SAS={})",
                            path.display(),
                            session_sas_code(ch.session().handshake_hash())
                        );
                        ActiveChannel::SerialNoise(ch)
                    }
                    TransportAuth::Cleartext => {
                        warn!(
                            "Connected to serial {} in CLEARTEXT debug mode (non-production)",
                            path.display()
                        );
                        ActiveChannel::SerialCleartext(io)
                    }
                }
            }
        };

        let sas_code = channel.sas_code();
        Ok(Self {
            channel,
            sequence: 1,
            is_ready: Arc::new(AtomicBool::new(false)),
            sas_code,
        })
    }

    /// Return the active Noise XK session SAS code if authenticated.
    pub fn sas_code(&self) -> Option<&str> {
        self.sas_code.as_deref()
    }

    /// Return whether `HsmdInit` has completed and frontend chain tracking may begin.
    pub fn is_ready(&self) -> bool {
        self.is_ready.load(Ordering::SeqCst)
    }

    /// Mark the remote hardware signer as initialized and ready for chain/heartbeat queries.
    pub fn set_ready(&self) {
        self.is_ready.store(true, Ordering::SeqCst);
    }

    /// Send one raw BOLT-encoded VLS request and receive its matching `WireResponse` (up to 1 MiB).
    pub fn roundtrip(
        &mut self,
        dbid: u64,
        peer_id: [u8; 33],
        payload: Vec<u8>,
    ) -> Result<WireResponse> {
        if payload.len() > MAX_FRAME_SIZE {
            bail!(
                "outbound VLS message exceeds 1 MiB frame limit ({} > {})",
                payload.len(),
                MAX_FRAME_SIZE
            );
        }
        let seq = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);

        let req = WireRequest { sequence: seq, dbid, peer_id, payload };
        self.channel.send_request(&req)?;
        let resp = self.channel.recv_response()?;
        if resp.sequence != seq {
            bail!(
                "wire response sequence mismatch: expected {}, got {}",
                seq,
                resp.sequence
            );
        }
        Ok(resp)
    }

    /// Send a VLS `Ping` and verify the matching `Pong`, returning elapsed latency.
    pub fn ping(&mut self, id: u16, msg: &[u8]) -> Result<Duration> {
        let start = Instant::now();
        let req = msgs::Ping { id, message: WireString(msg.to_vec()) };
        let resp = self.roundtrip(0, [0u8; 33], req.as_vec())?;
        if resp.status != ResponseStatus::Ok {
            bail!(
                "Ping rejected ({:?}): {}",
                resp.status,
                resp.error_message().unwrap_or("<binary>")
            );
        }
        match decode_reply_1mib(&resp.payload)? {
            Message::Pong(p) => {
                if p.id != id || p.message.0 != b"pong" {
                    bail!(
                        "Pong mismatch (expected id={} msg='pong', got id={} msg='{}')",
                        id,
                        p.id,
                        String::from_utf8_lossy(&p.message.0)
                    );
                }
                Ok(start.elapsed())
            }
            other => bail!("unexpected reply to Ping: {:?}", other),
        }
    }

    /// Query `NodeInfo` from the hardware box.
    pub fn node_info(&mut self) -> Result<msgs::NodeInfoReply> {
        let resp = self.roundtrip(0, [0u8; 33], msgs::NodeInfo {}.as_vec())?;
        if resp.status != ResponseStatus::Ok {
            bail!(
                "NodeInfo rejected ({:?}): {}",
                resp.status,
                resp.error_message().unwrap_or("<binary>")
            );
        }
        match decode_reply_1mib(&resp.payload)? {
            Message::NodeInfoReply(r) => Ok(r),
            other => bail!("unexpected NodeInfoReply: {:?}", other),
        }
    }

    /// Query `TipInfo` from the hardware box.
    pub fn tip_info(&mut self) -> Result<msgs::TipInfoReply> {
        let resp = self.roundtrip(0, [0u8; 33], msgs::TipInfo {}.as_vec())?;
        if resp.status != ResponseStatus::Ok {
            bail!(
                "TipInfo rejected ({:?}): {}",
                resp.status,
                resp.error_message().unwrap_or("<binary>")
            );
        }
        match decode_reply_1mib(&resp.payload)? {
            Message::TipInfoReply(r) => Ok(r),
            other => bail!("unexpected TipInfoReply: {:?}", other),
        }
    }

    /// Query `GetHeartbeat` and deserialize the signed `SignedHeartbeat`.
    pub fn get_heartbeat(&mut self) -> Result<lightning_signer::node::SignedHeartbeat> {
        let resp = self.roundtrip(0, [0u8; 33], msgs::GetHeartbeat {}.as_vec())?;
        if resp.status != ResponseStatus::Ok {
            bail!(
                "GetHeartbeat rejected ({:?}): {}",
                resp.status,
                resp.error_message().unwrap_or("<binary>")
            );
        }
        match decode_reply_1mib(&resp.payload)? {
            Message::GetHeartbeatReply(r) => {
                let mut buf = r.heartbeat.0;
                let hb = serde_bolt::from_vec(&mut buf)
                    .map_err(|e| anyhow!("invalid SignedHeartbeat encoding: {:?}", e))?;
                Ok(hb)
            }
            other => bail!("unexpected GetHeartbeatReply: {:?}", other),
        }
    }
}

/// Strictly bounded 1 MiB VLS reply decoder (fixes upstream VLS issue #597 where
/// `ReverseWatchesReply` / `ForwardWatchesReply` / large PSBTs > 128 KiB panicked).
pub fn decode_reply_1mib(payload: &[u8]) -> Result<Message> {
    if payload.len() < 2 {
        bail!("VLS reply too short ({} bytes)", payload.len());
    }
    if payload.len() > MAX_FRAME_SIZE {
        bail!("VLS reply exceeds 1 MiB limit ({} bytes)", payload.len());
    }
    if payload.len() <= 128 * 1024 {
        return decode_vls_message_bounded(payload).map_err(|e| anyhow!("{}", e));
    }

    // Handle large reply variants (> 128 KiB, <= 1 MiB) cleanly without hitting upstream 128 KiB cap.
    let msg_type = u16::from_be_bytes([payload[0], payload[1]]);
    match msg_type {
        msgs::ReverseWatchesReply::TYPE => {
            Ok(Message::ReverseWatchesReply(decode_bolt_variant_1mib(payload)?))
        }
        msgs::ForwardWatchesReply::TYPE => {
            Ok(Message::ForwardWatchesReply(decode_bolt_variant_1mib(payload)?))
        }
        _ => decode_vls_message_bounded(payload).map_err(|e| anyhow!("{}", e)),
    }
}

fn decode_bolt_variant_1mib<T: DeBolt>(payload: &[u8]) -> Result<T> {
    let mut cursor = Cursor::new(payload);
    let mut take = Take::new(Box::new(&mut cursor), payload.len() as u64);
    let msg_type = take
        .read_u16_be()
        .map_err(|e| anyhow!("failed to read message type: {:?}", e))?;
    if msg_type != T::TYPE {
        bail!("unexpected message type {}, expected {}", msg_type, T::TYPE);
    }
    let decoded = T::consensus_decode(&mut take)
        .map_err(|e| anyhow!("failed to decode message {}: {:?}", T::TYPE, e))?;
    if !take.is_empty() {
        bail!("trailing {} bytes decoding message {}", take.remaining(), T::TYPE);
    }
    Ok(decoded)
}

/// Async `vls_protocol_client::SignerPort` adapter backed by a shared `HardwareBoxClient`.
pub struct HardwareSignerPort {
    client: Arc<Mutex<HardwareBoxClient>>,
}

impl HardwareSignerPort {
    /// Wrap a shared hardware box client as a `SignerPort` for `vls-frontend`.
    pub fn new(client: Arc<Mutex<HardwareBoxClient>>) -> Self {
        Self { client }
    }
}

#[async_trait]
impl SignerPort for HardwareSignerPort {
    async fn handle_message(&self, message: Vec<u8>) -> ClientResult<Vec<u8>> {
        let client = Arc::clone(&self.client);
        tokio::task::spawn_blocking(move || {
            let mut guard = client.lock().unwrap();
            let resp = guard.roundtrip(0, [0u8; 33], message).map_err(|e| {
                warn!("HardwareSignerPort transport error: {}", e);
                ClientError::Protocol(vls_protocol::Error::Eof)
            })?;
            match resp.status {
                ResponseStatus::Ok => {
                    if log::log_enabled!(log::Level::Debug) {
                        match decode_reply_1mib(&resp.payload) {
                            Ok(parsed) => debug!("HardwareSignerPort reply: {:?}", parsed),
                            Err(err) => warn!(
                                "HardwareSignerPort debug parse warning ({} bytes): {}",
                                resp.payload.len(),
                                err
                            ),
                        }
                    }
                    Ok(resp.payload)
                }
                status => {
                    let msg = resp.error_message().unwrap_or("hardware signer error").to_string();
                    warn!("HardwareSignerPort error ({:?}): {}", status, msg);
                    let err_reply = msgs::SignerError {
                        code: status as u16,
                        message: WireString(msg.into_bytes()),
                    };
                    Ok(err_reply.as_vec())
                }
            }
        })
        .await
        .map_err(|_| ClientError::Protocol(vls_protocol::Error::Eof))?
    }

    fn is_ready(&self) -> bool {
        self.client.lock().unwrap().is_ready()
    }
}

fn connect_tcp_with_retry(addr: &str, max_attempts: u32) -> Result<TcpStream> {
    let mut last_err = None;
    for attempt in 1..=max_attempts {
        match TcpStream::connect(addr) {
            Ok(s) => return Ok(s),
            Err(e) => {
                last_err = Some(e);
                if attempt == 1 || attempt % 5 == 0 {
                    warn!("TCP connect to {} failed (attempt {}/{}), retrying...", addr, attempt, max_attempts);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    Err(anyhow!(
        "unable to connect to hardware box TCP {}: {}",
        addr,
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}

fn open_serial_raw_with_retry(path: &PathBuf, max_attempts: u32) -> Result<File> {
    let mut last_err = None;
    for attempt in 1..=max_attempts {
        match File::options().read(true).write(true).open(path) {
            Ok(file) => {
                #[cfg(unix)]
                {
                    use nix::sys::termios::{cfmakeraw, tcgetattr, tcsetattr, SetArg};
                    if let Ok(mut termios) = tcgetattr(&file) {
                        cfmakeraw(&mut termios);
                        tcsetattr(&file, SetArg::TCSANOW, &termios)
                            .context("failed to put serial/PTY device into raw mode")?;
                    }
                }
                return Ok(file);
            }
            Err(e) => {
                last_err = Some(e);
                if attempt == 1 || attempt % 5 == 0 {
                    warn!(
                        "Serial open {} failed (attempt {}/{}), retrying...",
                        path.display(),
                        attempt,
                        max_attempts
                    );
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    Err(anyhow!(
        "unable to open hardware box serial {}: {}",
        path.display(),
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitcoin::hashes::Hash;
    use bitcoin::{OutPoint, Txid};
    use vls_protocol::serde_bolt::Array;

    #[test]
    fn test_decode_reply_1mib_handles_4000_outpoints_issue_597() {
        let outpoints: Vec<OutPoint> = (0u32..4000)
            .map(|i| OutPoint {
                txid: Txid::from_byte_array([i as u8; 32]),
                vout: i,
            })
            .collect();
        let reply = msgs::ReverseWatchesReply {
            txids: Array(Vec::new()),
            outpoints: Array(outpoints),
        };
        let encoded = reply.as_vec();
        assert!(encoded.len() > 128 * 1024, "must exceed upstream 128 KiB cap");
        assert!(encoded.len() <= MAX_FRAME_SIZE);

        // Upstream msgs::from_vec rejects it (reproducing #597).
        assert!(msgs::from_vec(encoded.clone()).is_err());

        // Our proxy decoder handles up to 1 MiB cleanly without panic!
        match decode_reply_1mib(&encoded).unwrap() {
            Message::ReverseWatchesReply(decoded) => assert_eq!(decoded.outpoints.0.len(), 4000),
            other => panic!("unexpected decoded message: {:?}", other),
        }
    }
}
