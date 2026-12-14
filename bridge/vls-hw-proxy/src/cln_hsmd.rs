//! Unix Core Lightning (`lightningd`) `hsmd` fd-3 protocol bridge.
//!
//! Speaks CLN's `hsmd` Unix socket + `SCM_RIGHTS` protocol on file descriptor 3 and forwards
//! all VLS signing requests over mutually authenticated Noise XK (`HardwareBoxClient`) with
//! strict 1 MiB bounded framing (fixing upstream VLS #597 and #596).

#[cfg(unix)]
mod unix_impl {
    use std::fs;
    use std::io::{self, IoSlice, IoSliceMut, Read, Write};
    use std::num::NonZeroUsize;
    use std::os::unix::io::{FromRawFd, IntoRawFd, RawFd};
    use std::os::unix::net::UnixStream;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, SystemTime};

    use anyhow::{anyhow, bail, Result};
    use bitcoin::hashes::sha256::Hash as Sha256Hash;
    use bitcoin::hashes::Hash;
    use bitcoin::secp256k1::PublicKey;
    use log::{debug, error, info, trace, warn};
    use lru::LruCache;
    use nix::cmsg_space;
    use nix::libc;
    use nix::sys::socket::{
        recvmsg, sendmsg, socketpair, AddressFamily, ControlMessage, ControlMessageOwned, MsgFlags,
        SockFlag, SockType,
    };
    use nix::unistd::close;
    use vls_hw_transport::{ResponseStatus, MAX_FRAME_SIZE};
    use vls_protocol::msgs::{self, Message, SerBolt};

    use crate::transport_client::{decode_reply_1mib, HardwareBoxClient};

    const PARENT_FD: RawFd = 3;
    const PREAPPROVE_CACHE_TTL: Duration = Duration::from_secs(60);

    /// Check if `lightningd` passed parent fd 3 BEFORE opening any other sockets or files.
    pub fn open_parent_fd() -> RawFd {
        let have_parent = unsafe { libc::fcntl(PARENT_FD, libc::F_GETFD) } != -1;
        let dummy = fs::File::open("/dev/null").expect("open /dev/null").into_raw_fd();
        if have_parent {
            close(dummy).expect("close dummy fd");
            PARENT_FD
        } else {
            warn!("no parent lightningd socket on fd {}, using /dev/null", PARENT_FD);
            dummy
        }
    }

    pub struct UnixConnection {
        fd: RawFd,
        stream: UnixStream,
    }

    impl UnixConnection {
        pub fn new(fd: RawFd) -> Self {
            Self { fd, stream: unsafe { UnixStream::from_raw_fd(fd) } }
        }

        pub fn id(&self) -> u64 {
            self.fd as u64
        }

        pub fn send_fd(&self, fd: RawFd) -> Result<()> {
            debug!("hsmd sending client fd {}", fd);
            let fds = [fd];
            let fd_msg = ControlMessage::ScmRights(&fds);
            let c = [0xffu8];
            let iov = [IoSlice::new(&c)];
            sendmsg::<()>(self.fd, &iov, &[fd_msg], MsgFlags::empty(), None)
                .map_err(|e| anyhow!("sendmsg SCM_RIGHTS failed: {}", e))?;
            close(fd).map_err(|e| anyhow!("close sent fd failed: {}", e))?;
            Ok(())
        }

        pub fn recv_fd(&self) -> Result<RawFd> {
            let mut cmsgs = cmsg_space!(RawFd);
            let mut c = [0u8; 1];
            let mut iov = [IoSliceMut::new(&mut c)];
            let result = recvmsg::<()>(self.fd, &mut iov, Some(&mut cmsgs), MsgFlags::empty())
                .map_err(|e| anyhow!("recvmsg SCM_RIGHTS failed: {}", e))?;
            let mut iter = result
                .cmsgs()
                .map_err(|_| anyhow!("failed to decode control messages"))?;
            let cmsg = iter.next().ok_or_else(|| anyhow!("expected SCM_RIGHTS control message"))?;
            if iter.next().is_some() {
                bail!("expected single SCM_RIGHTS control message");
            }
            match cmsg {
                ControlMessageOwned::ScmRights(fds) if fds.len() == 1 && c[0] == 0xff => Ok(fds[0]),
                other => bail!("unexpected ancillary control message: {:?}", other),
            }
        }
    }

    impl Read for UnixConnection {
        fn read(&mut self, dest: &mut [u8]) -> io::Result<usize> {
            if dest.is_empty() {
                return Ok(0);
            }
            let mut cursor = 0;
            while cursor < dest.len() {
                match self.stream.read(&mut dest[cursor..]) {
                    Ok(0) => return Ok(cursor),
                    Ok(n) => cursor += n,
                    Err(e) => return Err(e),
                }
            }
            Ok(cursor)
        }
    }

    impl Write for UnixConnection {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.stream.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.stream.flush()
        }

        fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
            self.stream.write_all(buf)
        }
    }

    /// Bounded 1 MiB CLN hsmd Unix socket client.
    pub struct UnixHsmdClient {
        conn: UnixConnection,
    }

    impl UnixHsmdClient {
        pub fn new(conn: UnixConnection) -> Self {
            Self { conn }
        }

        pub fn id(&self) -> u64 {
            self.conn.id()
        }

        pub fn read_raw_bounded(&mut self) -> Result<Option<Vec<u8>>> {
            let mut len_buf = [0u8; 4];
            let mut read_total = 0;
            while read_total < 4 {
                let n = self.conn.read(&mut len_buf[read_total..])?;
                if n == 0 {
                    if read_total == 0 {
                        return Ok(None); // Clean EOF
                    }
                    bail!("unexpected EOF reading CLN hsmd frame length");
                }
                read_total += n;
            }
            let len = u32::from_be_bytes(len_buf) as usize;
            if len < 2 {
                bail!("CLN hsmd frame too short: {}", len);
            }
            if len > MAX_FRAME_SIZE {
                bail!("CLN hsmd frame exceeds 1 MiB limit: {}", len);
            }
            let mut data = vec![0u8; len];
            self.conn.read_exact(&mut data)?;
            Ok(Some(data))
        }

        pub fn write_vec(&mut self, buf: &[u8]) -> Result<()> {
            let len: u32 = buf
                .len()
                .try_into()
                .map_err(|_| anyhow!("reply length overflows u32"))?;
            if buf.len() > MAX_FRAME_SIZE {
                bail!("reply exceeds 1 MiB limit ({} bytes)", buf.len());
            }
            self.conn.write_all(&len.to_be_bytes())?;
            self.conn.write_all(buf)?;
            self.conn.flush()?;
            Ok(())
        }

        pub fn write_msg<M: SerBolt>(&mut self, msg: M) -> Result<()> {
            self.write_vec(&msg.as_vec())
        }

        pub fn spawn_child_client(&mut self) -> Result<Self> {
            let (fd_parent, fd_child) = socketpair(
                AddressFamily::Unix,
                SockType::Stream,
                None,
                SockFlag::empty(),
            )
            .map_err(|e| anyhow!("socketpair failed: {}", e))?;
            self.conn.send_fd(fd_parent.into_raw_fd())?;
            Ok(Self::new(UnixConnection::new(fd_child.into_raw_fd())))
        }
    }

    #[derive(Clone)]
    struct ClientId {
        peer_id: PublicKey,
        dbid: u64,
    }

    struct PreapprovalCacheEntry {
        tstamp: SystemTime,
        reply_bytes: Vec<u8>,
    }

    /// Core Lightning `hsmd` proxy loop forwarding all signing ops to `HardwareBoxClient`.
    pub struct ClnHsmdLoop {
        client: UnixHsmdClient,
        hw: Arc<Mutex<HardwareBoxClient>>,
        client_id: Option<ClientId>,
        log_prefix: String,
        preapproval_cache: LruCache<Sha256Hash, PreapprovalCacheEntry>,
    }

    impl ClnHsmdLoop {
        /// Create the root `lightningd` loop on parent fd 3.
        pub fn new_root(client: UnixHsmdClient, hw: Arc<Mutex<HardwareBoxClient>>) -> Self {
            let log_prefix = format!("hsmd/{}/{}/root", std::process::id(), client.id());
            Self {
                client,
                hw,
                client_id: None,
                log_prefix,
                preapproval_cache: LruCache::new(NonZeroUsize::new(16).unwrap()),
            }
        }

        fn new_for_client(
            client: UnixHsmdClient,
            hw: Arc<Mutex<HardwareBoxClient>>,
            client_id: ClientId,
        ) -> Self {
            let log_prefix =
                format!("hsmd/{}/{}/dbid={}", std::process::id(), client.id(), client_id.dbid);
            Self {
                client,
                hw,
                client_id: Some(client_id),
                log_prefix,
                preapproval_cache: LruCache::new(NonZeroUsize::new(16).unwrap()),
            }
        }

        /// Run the blocking CLN `hsmd` message loop until EOF or unrecoverable error.
        pub fn run(&mut self) {
            info!("{}: started", self.log_prefix);
            if let Err(err) = self.do_loop() {
                error!("{}: exited with error: {}", self.log_prefix, err);
            } else {
                info!("{}: cleanly closed", self.log_prefix);
            }
        }

        fn do_loop(&mut self) -> Result<()> {
            loop {
                let Some(raw_msg) = self.client.read_raw_bounded()? else {
                    return Ok(());
                };
                let msg = decode_reply_1mib(&raw_msg)?;
                trace!("{}: recv {}", self.log_prefix, msg.inner().name());

                match msg {
                    Message::ClientHsmFd(m) => {
                        self.client.write_msg(msgs::ClientHsmFdReply {})?;
                        let child = self.client.spawn_child_client()?;
                        let peer_id = PublicKey::from_slice(&m.peer_id.0)
                            .map_err(|e| anyhow!("invalid ClientHsmFd peer_id: {}", e))?;
                        info!(
                            "{}: spawning subdaemon client fd={} dbid={} peer={}",
                            self.log_prefix,
                            child.id(),
                            m.dbid,
                            hex::encode(&m.peer_id.0[..6])
                        );
                        let mut child_loop = Self::new_for_client(
                            child,
                            Arc::clone(&self.hw),
                            ClientId { peer_id, dbid: m.dbid },
                        );
                        thread::spawn(move || child_loop.run());
                    }
                    Message::Memleak(_) => {
                        self.client.write_msg(msgs::MemleakReply { result: false })?;
                    }
                    Message::PreapproveInvoice(_) | Message::PreapproveKeysend(_) => {
                        let now = SystemTime::now();
                        let req_hash = Sha256Hash::hash(&raw_msg);
                        if let Some(entry) = self.preapproval_cache.get(&req_hash) {
                            if let Ok(age) = now.duration_since(entry.tstamp) {
                                if age < PREAPPROVE_CACHE_TTL {
                                    self.client.write_vec(&entry.reply_bytes)?;
                                    continue;
                                }
                            }
                        }
                        let reply_bytes = self.proxy_to_hw(raw_msg)?;
                        match decode_reply_1mib(&reply_bytes) {
                            Ok(Message::PreapproveInvoiceReply(r)) if r.result => {
                                self.preapproval_cache.put(
                                    req_hash,
                                    PreapprovalCacheEntry { tstamp: now, reply_bytes },
                                );
                            }
                            Ok(Message::PreapproveKeysendReply(r)) if r.result => {
                                self.preapproval_cache.put(
                                    req_hash,
                                    PreapprovalCacheEntry { tstamp: now, reply_bytes },
                                );
                            }
                            Ok(_) => {}
                            Err(err) => {
                                warn!(
                                    "{}: non-fatal parse warning on preapproval reply ({} bytes): {}",
                                    self.log_prefix,
                                    reply_bytes.len(),
                                    err
                                );
                            }
                        }
                    }
                    Message::HsmdInit(_) | Message::HsmdInit2(_) => {
                        self.proxy_to_hw(raw_msg)?;
                        self.hw.lock().unwrap().set_ready();
                        info!("{}: HsmdInit succeeded; frontend chain tracker unlocked", self.log_prefix);
                    }
                    _ => {
                        self.proxy_to_hw(raw_msg)?;
                    }
                }
            }
        }

        fn proxy_to_hw(&mut self, raw_msg: Vec<u8>) -> Result<Vec<u8>> {
            let (dbid, peer_id) = match &self.client_id {
                Some(cid) => (cid.dbid, cid.peer_id.serialize()),
                None => (0, [0u8; 33]),
            };
            let resp = {
                let mut hw = self.hw.lock().unwrap();
                hw.roundtrip(dbid, peer_id, raw_msg)?
            };
            match resp.status {
                ResponseStatus::Ok => {
                    self.client.write_vec(&resp.payload)?;
                    Ok(resp.payload)
                }
                status => {
                    let detail = resp.error_message().unwrap_or("<no details>");
                    error!(
                        "{}: HARDWARE SIGNER REJECTED REQUEST ({:?}): {}",
                        self.log_prefix, status, detail
                    );
                    bail!("hardware signer rejected request ({:?}): {}", status, detail);
                }
            }
        }
    }
}

#[cfg(unix)]
pub use unix_impl::{open_parent_fd, ClnHsmdLoop, UnixConnection, UnixHsmdClient};
