use alloc::vec::Vec;

use blake2::{Blake2s256, Digest};
use chacha20poly1305::{
    aead::{Aead, Payload},
    ChaCha20Poly1305, KeyInit, Nonce,
};
use rand_core::{CryptoRng, RngCore};
use subtle::ConstantTimeEq;
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::TransportError;
use crate::wire::MAX_WIRE_ENVELOPE_SIZE;

/// Standard Noise Protocol Framework rev 34 name implemented by this module.
pub const NOISE_PROTOCOL_NAME: &[u8] = b"Noise_XK_25519_ChaChaPoly_BLAKE2s";

/// Maximum Noise transport message size per spec (65,535 bytes ciphertext + tag).
pub const MAX_NOISE_PACKET_LEN: usize = 65_535;

/// Poly1305 authentication tag length.
pub const NOISE_TAG_LEN: usize = 16;

/// Maximum plaintext bytes per single Noise transport packet (`65535 - 16 = 65519`).
pub const MAX_NOISE_PLAINTEXT_LEN: usize = MAX_NOISE_PACKET_LEN - NOISE_TAG_LEN;

/// X25519 static keypair with automatic zeroization on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct NoiseKeypair {
    secret: [u8; 32],
    public: [u8; 32],
}

impl NoiseKeypair {
    /// Generate a fresh keypair from a cryptographically secure RNG.
    pub fn generate<R: RngCore + CryptoRng>(rng: &mut R) -> Self {
        let mut secret = [0u8; 32];
        rng.fill_bytes(&mut secret);
        Self::from_secret(secret)
    }

    /// Construct a keypair from a 32-byte X25519 secret scalar.
    pub fn from_secret(secret: [u8; 32]) -> Self {
        let sk = X25519StaticSecret::from(secret);
        let pk = X25519PublicKey::from(&sk);
        Self { secret, public: pk.to_bytes() }
    }

    /// Return the 32-byte X25519 public key.
    pub fn public_bytes(&self) -> [u8; 32] {
        self.public
    }

    /// Return the 32-byte X25519 secret key bytes.
    pub fn secret_bytes(&self) -> &[u8; 32] {
        &self.secret
    }
}

fn dh(priv_bytes: &[u8; 32], pub_bytes: &[u8; 32]) -> Result<[u8; 32], TransportError> {
    let sk = X25519StaticSecret::from(*priv_bytes);
    let pk = X25519PublicKey::from(*pub_bytes);
    let shared = sk.diffie_hellman(&pk);
    let bytes = *shared.as_bytes();
    // Reject low-order / all-zero contributory DH outputs.
    if bool::from(bytes.ct_eq(&[0u8; 32])) {
        return Err(TransportError::HandshakeError("all-zero X25519 DH shared secret"));
    }
    Ok(bytes)
}

fn blake2s_hash(inputs: &[&[u8]]) -> [u8; 32] {
    let mut h = Blake2s256::new();
    for part in inputs {
        h.update(part);
    }
    let out = h.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

fn hmac_blake2s(key: &[u8], data: &[&[u8]]) -> [u8; 32] {
    const BLOCK_LEN: usize = 64;
    let mut k_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let hashed = blake2s_hash(&[key]);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_LEN];
    let mut opad = [0x5Cu8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Blake2s256::new();
    inner.update(ipad);
    for d in data {
        inner.update(d);
    }
    let inner_hash = inner.finalize();

    let mut outer = Blake2s256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let outer_hash = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_hash);
    k_block.zeroize();
    ipad.zeroize();
    opad.zeroize();
    out
}

fn hkdf_blake2s(chaining_key: &[u8; 32], ikm: &[u8]) -> ([u8; 32], [u8; 32]) {
    let mut temp_key = hmac_blake2s(chaining_key, &[ikm]);
    let output1 = hmac_blake2s(&temp_key, &[&[0x01]]);
    let output2 = hmac_blake2s(&temp_key, &[&output1, &[0x02]]);
    temp_key.zeroize();
    (output1, output2)
}

#[derive(Zeroize, ZeroizeOnDrop)]
struct CipherState {
    key: [u8; 32],
    has_key: bool,
    nonce: u64,
}

impl CipherState {
    fn empty() -> Self {
        Self { key: [0u8; 32], has_key: false, nonce: 0 }
    }

    fn initialize_key(&mut self, key: [u8; 32]) {
        self.key = key;
        self.has_key = true;
        self.nonce = 0;
    }

    fn make_nonce(n: u64) -> Nonce {
        let mut buf = [0u8; 12];
        buf[4..12].copy_from_slice(&n.to_le_bytes());
        Nonce::from(buf)
    }

    fn encrypt_with_ad(&mut self, ad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, TransportError> {
        if !self.has_key {
            return Ok(plaintext.to_vec());
        }
        if self.nonce == u64::MAX {
            return Err(TransportError::NonceExhausted);
        }
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let nonce = Self::make_nonce(self.nonce);
        let ct = cipher
            .encrypt(&nonce, Payload { msg: plaintext, aad: ad })
            .map_err(|_| TransportError::HandshakeError("AEAD encrypt failed"))?;
        self.nonce += 1;
        Ok(ct)
    }

    fn decrypt_with_ad(&mut self, ad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, TransportError> {
        if !self.has_key {
            return Ok(ciphertext.to_vec());
        }
        if self.nonce == u64::MAX {
            return Err(TransportError::NonceExhausted);
        }
        if ciphertext.len() < NOISE_TAG_LEN {
            return Err(TransportError::DecryptFailed);
        }
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let nonce = Self::make_nonce(self.nonce);
        let pt = cipher
            .decrypt(&nonce, Payload { msg: ciphertext, aad: ad })
            .map_err(|_| TransportError::DecryptFailed)?;
        self.nonce += 1;
        Ok(pt)
    }
}

#[derive(Zeroize, ZeroizeOnDrop)]
struct SymmetricState {
    cipher: CipherState,
    ck: [u8; 32],
    h: [u8; 32],
}

impl SymmetricState {
    fn initialize(protocol_name: &[u8]) -> Self {
        let h = if protocol_name.len() <= 32 {
            let mut buf = [0u8; 32];
            buf[..protocol_name.len()].copy_from_slice(protocol_name);
            buf
        } else {
            blake2s_hash(&[protocol_name])
        };
        Self { cipher: CipherState::empty(), ck: h, h }
    }

    fn mix_hash(&mut self, data: &[u8]) {
        self.h = blake2s_hash(&[&self.h, data]);
    }

    fn mix_key(&mut self, ikm: &[u8]) {
        let (ck, mut temp_k) = hkdf_blake2s(&self.ck, ikm);
        self.ck = ck;
        self.cipher.initialize_key(temp_k);
        temp_k.zeroize();
    }

    fn encrypt_and_hash(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, TransportError> {
        let ct = self.cipher.encrypt_with_ad(&self.h, plaintext)?;
        self.mix_hash(&ct);
        Ok(ct)
    }

    fn decrypt_and_hash(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, TransportError> {
        let pt = self.cipher.decrypt_with_ad(&self.h, ciphertext)?;
        self.mix_hash(ciphertext);
        Ok(pt)
    }

    fn split(&self) -> (CipherState, CipherState) {
        let (mut k1, mut k2) = hkdf_blake2s(&self.ck, &[]);
        let mut c1 = CipherState::empty();
        let mut c2 = CipherState::empty();
        c1.initialize_key(k1);
        c2.initialize_key(k2);
        k1.zeroize();
        k2.zeroize();
        (c1, c2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandshakeStep {
    /// Initiator: write msg 1 (`-> e, es`); Responder: read msg 1.
    Msg1,
    /// Initiator: read msg 2 (`<- e, ee`); Responder: write msg 2.
    Msg2,
    /// Initiator: write msg 3 (`-> s, se`); Responder: read msg 3.
    Msg3,
    /// Handshake finished; ready to split into `NoiseSession`.
    Done,
}

/// Noise XK Initiator (host proxy `vls-hw-proxy` connecting to hardware box).
pub struct NoiseXkInitiator {
    ss: SymmetricState,
    local_static: NoiseKeypair,
    local_ephemeral: Option<NoiseKeypair>,
    remote_static: [u8; 32],
    remote_ephemeral: Option<[u8; 32]>,
    step: HandshakeStep,
}

impl NoiseXkInitiator {
    /// Initialize a Noise XK handshake knowing the responder's pinned static public key.
    pub fn new(local_static: NoiseKeypair, remote_static: [u8; 32], prologue: &[u8]) -> Self {
        let mut ss = SymmetricState::initialize(NOISE_PROTOCOL_NAME);
        ss.mix_hash(prologue);
        // Pre-message: <- s
        ss.mix_hash(&remote_static);
        Self {
            ss,
            local_static,
            local_ephemeral: None,
            remote_static,
            remote_ephemeral: None,
            step: HandshakeStep::Msg1,
        }
    }

    /// Generate handshake message 1 (`-> e, es`) using a fresh ephemeral keypair.
    pub fn write_msg1<R: RngCore + CryptoRng>(
        &mut self,
        rng: &mut R,
        payload: &[u8],
    ) -> Result<Vec<u8>, TransportError> {
        let e = NoiseKeypair::generate(rng);
        self.write_msg1_with_ephemeral(e, payload)
    }

    /// Deterministic helper (or custom TRNG entry point) for message 1 (`-> e, es`).
    pub fn write_msg1_with_ephemeral(
        &mut self,
        ephemeral: NoiseKeypair,
        payload: &[u8],
    ) -> Result<Vec<u8>, TransportError> {
        if self.step != HandshakeStep::Msg1 {
            return Err(TransportError::UnexpectedState);
        }
        let e_pub = ephemeral.public_bytes();
        self.ss.mix_hash(&e_pub);
        let mut es = dh(ephemeral.secret_bytes(), &self.remote_static)?;
        self.ss.mix_key(&es);
        es.zeroize();
        let enc_payload = self.ss.encrypt_and_hash(payload)?;

        let mut msg = Vec::with_capacity(32 + enc_payload.len());
        msg.extend_from_slice(&e_pub);
        msg.extend_from_slice(&enc_payload);

        self.local_ephemeral = Some(ephemeral);
        self.step = HandshakeStep::Msg2;
        Ok(msg)
    }

    /// Process handshake message 2 (`<- e, ee`) from the hardware box.
    pub fn read_msg2(&mut self, msg: &[u8]) -> Result<Vec<u8>, TransportError> {
        if self.step != HandshakeStep::Msg2 {
            return Err(TransportError::UnexpectedState);
        }
        if msg.len() < 32 + NOISE_TAG_LEN {
            return Err(TransportError::ShortFrame);
        }
        let mut re = [0u8; 32];
        re.copy_from_slice(&msg[..32]);
        self.ss.mix_hash(&re);
        let e = self.local_ephemeral.as_ref().ok_or(TransportError::UnexpectedState)?;
        let mut ee = dh(e.secret_bytes(), &re)?;
        self.ss.mix_key(&ee);
        ee.zeroize();
        let payload = self.ss.decrypt_and_hash(&msg[32..])?;

        self.remote_ephemeral = Some(re);
        self.step = HandshakeStep::Msg3;
        Ok(payload)
    }

    /// Generate handshake message 3 (`-> s, se`) and complete the handshake into a `NoiseSession`.
    pub fn write_msg3(mut self, payload: &[u8]) -> Result<(Vec<u8>, NoiseSession), TransportError> {
        if self.step != HandshakeStep::Msg3 {
            return Err(TransportError::UnexpectedState);
        }
        let s_pub = self.local_static.public_bytes();
        let enc_s = self.ss.encrypt_and_hash(&s_pub)?;
        let re = self.remote_ephemeral.ok_or(TransportError::UnexpectedState)?;
        let mut se = dh(self.local_static.secret_bytes(), &re)?;
        self.ss.mix_key(&se);
        se.zeroize();
        let enc_payload = self.ss.encrypt_and_hash(payload)?;

        let mut msg = Vec::with_capacity(enc_s.len() + enc_payload.len());
        msg.extend_from_slice(&enc_s);
        msg.extend_from_slice(&enc_payload);

        let (tx, rx) = self.ss.split();
        let handshake_hash = self.ss.h;
        self.step = HandshakeStep::Done;
        Ok((
            msg,
            NoiseSession {
                tx,
                rx,
                remote_static: self.remote_static,
                handshake_hash,
            },
        ))
    }
}

/// Noise XK Responder (BTC VLS Hardware Box authenticating authorized host proxies).
pub struct NoiseXkResponder {
    ss: SymmetricState,
    local_static: NoiseKeypair,
    local_ephemeral: Option<NoiseKeypair>,
    remote_ephemeral: Option<[u8; 32]>,
    authorized_peers: Vec<[u8; 32]>,
    step: HandshakeStep,
}

impl NoiseXkResponder {
    /// Initialize a Noise XK responder with an allowlist of authorized initiator static pubkeys.
    ///
    /// If `authorized_peers` is empty, ALL peers are rejected (strict fail-closed!).
    pub fn new(
        local_static: NoiseKeypair,
        authorized_peers: Vec<[u8; 32]>,
        prologue: &[u8],
    ) -> Self {
        let mut ss = SymmetricState::initialize(NOISE_PROTOCOL_NAME);
        ss.mix_hash(prologue);
        // Pre-message: <- s
        ss.mix_hash(&local_static.public_bytes());
        Self {
            ss,
            local_static,
            local_ephemeral: None,
            remote_ephemeral: None,
            authorized_peers,
            step: HandshakeStep::Msg1,
        }
    }

    /// Process handshake message 1 (`-> e, es`) from the host proxy.
    pub fn read_msg1(&mut self, msg: &[u8]) -> Result<Vec<u8>, TransportError> {
        if self.step != HandshakeStep::Msg1 {
            return Err(TransportError::UnexpectedState);
        }
        if msg.len() < 32 + NOISE_TAG_LEN {
            return Err(TransportError::ShortFrame);
        }
        let mut re = [0u8; 32];
        re.copy_from_slice(&msg[..32]);
        self.ss.mix_hash(&re);
        let mut es = dh(self.local_static.secret_bytes(), &re)?;
        self.ss.mix_key(&es);
        es.zeroize();
        let payload = self.ss.decrypt_and_hash(&msg[32..])?;

        self.remote_ephemeral = Some(re);
        self.step = HandshakeStep::Msg2;
        Ok(payload)
    }

    /// Generate handshake message 2 (`<- e, ee`) using a fresh ephemeral keypair.
    pub fn write_msg2<R: RngCore + CryptoRng>(
        &mut self,
        rng: &mut R,
        payload: &[u8],
    ) -> Result<Vec<u8>, TransportError> {
        let e = NoiseKeypair::generate(rng);
        self.write_msg2_with_ephemeral(e, payload)
    }

    /// Deterministic helper (or hardware TRNG entry point) for message 2 (`<- e, ee`).
    pub fn write_msg2_with_ephemeral(
        &mut self,
        ephemeral: NoiseKeypair,
        payload: &[u8],
    ) -> Result<Vec<u8>, TransportError> {
        if self.step != HandshakeStep::Msg2 {
            return Err(TransportError::UnexpectedState);
        }
        let e_pub = ephemeral.public_bytes();
        self.ss.mix_hash(&e_pub);
        let re = self.remote_ephemeral.ok_or(TransportError::UnexpectedState)?;
        let mut ee = dh(ephemeral.secret_bytes(), &re)?;
        self.ss.mix_key(&ee);
        ee.zeroize();
        let enc_payload = self.ss.encrypt_and_hash(payload)?;

        let mut msg = Vec::with_capacity(32 + enc_payload.len());
        msg.extend_from_slice(&e_pub);
        msg.extend_from_slice(&enc_payload);

        self.local_ephemeral = Some(ephemeral);
        self.step = HandshakeStep::Msg3;
        Ok(msg)
    }

    /// Process handshake message 3 (`-> s, se`), authenticate possession of the remote static key
    /// via `se` + payload AEAD decryption FIRST (preventing unauthenticated allowlist probing),
    /// then verify peer authorization in constant time before completing into a `NoiseSession`.
    pub fn read_msg3(mut self, msg: &[u8]) -> Result<(Vec<u8>, NoiseSession), TransportError> {
        if self.step != HandshakeStep::Msg3 {
            return Err(TransportError::UnexpectedState);
        }
        let enc_s_len = 32 + NOISE_TAG_LEN;
        if msg.len() < enc_s_len + NOISE_TAG_LEN {
            return Err(TransportError::ShortFrame);
        }
        let rs_vec = self.ss.decrypt_and_hash(&msg[..enc_s_len])?;
        if rs_vec.len() != 32 {
            return Err(TransportError::HandshakeError("invalid remote static key length"));
        }
        let mut rs = [0u8; 32];
        rs.copy_from_slice(&rs_vec);

        // Authenticate possession of `rs`'s private key BEFORE checking the peer allowlist so an
        // unauthenticated attacker cannot forge `enc_s` to probe `authorized_peers` via errors/timing.
        let e = self.local_ephemeral.as_ref().ok_or(TransportError::UnexpectedState)?;
        let mut se = dh(e.secret_bytes(), &rs)?;
        self.ss.mix_key(&se);
        se.zeroize();
        let payload = self.ss.decrypt_and_hash(&msg[enc_s_len..])?;

        // Constant-time check against all authorized peer static keys (only after `se` authenticates).
        let mut authorized = subtle::Choice::from(0u8);
        for allowed in &self.authorized_peers {
            authorized |= rs.ct_eq(allowed);
        }
        if !bool::from(authorized) {
            return Err(TransportError::UnauthorizedPeer);
        }

        // Responder's tx = c2, rx = c1 (reverse of Initiator).
        let (rx, tx) = self.ss.split();
        let handshake_hash = self.ss.h;
        self.step = HandshakeStep::Done;
        Ok((
            payload,
            NoiseSession {
                tx,
                rx,
                remote_static: rs,
                handshake_hash,
            },
        ))
    }
}

/// Active mutually-authenticated Noise XK encrypted transport session.
pub struct NoiseSession {
    tx: CipherState,
    rx: CipherState,
    remote_static: [u8; 32],
    handshake_hash: [u8; 32],
}

impl NoiseSession {
    /// Authenticated static X25519 public key of the remote peer.
    pub fn remote_static_pubkey(&self) -> &[u8; 32] {
        &self.remote_static
    }

    /// Final Noise handshake hash `h` (suitable for channel binding / SAS verification on screen).
    pub fn handshake_hash(&self) -> &[u8; 32] {
        &self.handshake_hash
    }

    /// Encrypt a single Noise transport packet (`plaintext.len() <= 65519`).
    pub fn encrypt_packet(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, TransportError> {
        if plaintext.len() > MAX_NOISE_PLAINTEXT_LEN {
            return Err(TransportError::FrameTooLarge {
                len: plaintext.len(),
                max: MAX_NOISE_PLAINTEXT_LEN,
            });
        }
        self.tx.encrypt_with_ad(&[], plaintext)
    }

    /// Decrypt a single Noise transport packet (`ciphertext.len() <= 65535`).
    pub fn decrypt_packet(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, TransportError> {
        if ciphertext.len() > MAX_NOISE_PACKET_LEN {
            return Err(TransportError::FrameTooLarge {
                len: ciphertext.len(),
                max: MAX_NOISE_PACKET_LEN,
            });
        }
        self.rx.decrypt_with_ad(&[], ciphertext)
    }

    /// Encrypt an arbitrarily sized VLS wire envelope (up to `MAX_WIRE_ENVELOPE_SIZE`, > 1 MiB)
    /// into one or more standard `<= 65535`-byte Noise transport packets.
    ///
    /// The first chunk carries a 4-byte BE total plaintext length prefix, followed by chunk slices.
    pub fn encrypt_message(&mut self, plaintext: &[u8]) -> Result<Vec<Vec<u8>>, TransportError> {
        if plaintext.len() > MAX_WIRE_ENVELOPE_SIZE {
            return Err(TransportError::FrameTooLarge {
                len: plaintext.len(),
                max: MAX_WIRE_ENVELOPE_SIZE,
            });
        }
        let total_len = plaintext.len() as u32;
        let first_body_cap = MAX_NOISE_PLAINTEXT_LEN - 4;
        let first_take = plaintext.len().min(first_body_cap);

        let mut chunks = Vec::new();
        let mut first_plain = Vec::with_capacity(4 + first_take);
        first_plain.extend_from_slice(&total_len.to_be_bytes());
        first_plain.extend_from_slice(&plaintext[..first_take]);
        chunks.push(self.encrypt_packet(&first_plain)?);

        let mut offset = first_take;
        while offset < plaintext.len() {
            let end = (offset + MAX_NOISE_PLAINTEXT_LEN).min(plaintext.len());
            chunks.push(self.encrypt_packet(&plaintext[offset..end])?);
            offset = end;
        }
        Ok(chunks)
    }

    /// Reassemble and decrypt a multi-chunk message using a caller-supplied packet reader closure.
    ///
    /// Enforces `MAX_WIRE_ENVELOPE_SIZE` BEFORE allocating the full output buffer.
    pub fn decrypt_message_with<F>(&mut self, mut read_next_packet: F) -> Result<Vec<u8>, TransportError>
    where
        F: FnMut() -> Result<Vec<u8>, TransportError>,
    {
        let first_ct = read_next_packet()?;
        let first_pt = self.decrypt_packet(&first_ct)?;
        if first_pt.len() < 4 {
            return Err(TransportError::ShortFrame);
        }
        let total_len = u32::from_be_bytes(first_pt[..4].try_into().unwrap()) as usize;
        if total_len > MAX_WIRE_ENVELOPE_SIZE {
            return Err(TransportError::FrameTooLarge {
                len: total_len,
                max: MAX_WIRE_ENVELOPE_SIZE,
            });
        }
        let first_body = &first_pt[4..];
        if first_body.len() > total_len {
            return Err(TransportError::TrailingBytes(first_body.len() - total_len));
        }

        // Bounded incremental reservation: cap initial reservation to avoid memory spike on
        // malformed lengths followed by EOF.
        let initial_cap = total_len.min(16 * 1024).max(first_body.len());
        let mut out = Vec::with_capacity(initial_cap);
        out.extend_from_slice(first_body);

        while out.len() < total_len {
            let ct = read_next_packet()?;
            let pt = self.decrypt_packet(&ct)?;
            if pt.is_empty() {
                return Err(TransportError::ShortFrame);
            }
            if out.len() + pt.len() > total_len {
                return Err(TransportError::TrailingBytes(out.len() + pt.len() - total_len));
            }
            out.extend_from_slice(&pt);
        }
        Ok(out)
    }

    /// Convenience helper for testing chunked decryption when all encrypted packets are in memory.
    pub fn decrypt_message_chunks(&mut self, chunks: &[Vec<u8>]) -> Result<Vec<u8>, TransportError> {
        let mut idx = 0usize;
        let res = self.decrypt_message_with(|| {
            if idx >= chunks.len() {
                return Err(TransportError::ShortFrame);
            }
            let c = chunks[idx].clone();
            idx += 1;
            Ok(c)
        })?;
        if idx != chunks.len() {
            return Err(TransportError::TrailingBytes(chunks.len() - idx));
        }
        Ok(res)
    }

    /// Format a 6-digit Short Authentication String (SAS) from the Noise handshake hash
    /// for visual verification on the ST7789 screen and `vls-hw-ctl`.
    pub fn short_auth_code(&self) -> u32 {
        let v = u32::from_be_bytes([
            self.handshake_hash[0],
            self.handshake_hash[1],
            self.handshake_hash[2],
            self.handshake_hash[3],
        ]);
        v % 1_000_000
    }
}

/// Default domain separation prologue for BTC VLS Hardware Box Noise XK sessions.
pub const DEFAULT_PROLOGUE: &[u8] = b"btc-vls-hw-box/noise-xk/v1";
