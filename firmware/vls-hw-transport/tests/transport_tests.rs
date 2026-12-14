use std::collections::VecDeque;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};

use rand_chacha::rand_core::SeedableRng;
use rand_chacha::ChaCha20Rng;
use vls_hw_transport::{
    decode_cobs_crc32, decode_vls_message_bounded, encode_cobs_crc32, CobsNoiseChannel,
    CobsStreamDecoder, NoiseKeypair, NoiseStream, NoiseXkInitiator, NoiseXkResponder,
    ResponseStatus, StdIoStream, TransportError, TransportRead, TransportWrite, WireRequest,
    WireResponse, DEFAULT_PROLOGUE, MAX_FRAME_SIZE,
};
use vls_protocol::msgs::{self, Message, SerBolt};
use vls_protocol::psbt::PsbtWrapper;
use vls_protocol::serde_bolt::{bitcoin, WireString, WithSize};

/// Blocking in-memory bidirectional byte pipe (Condvar-backed like a real UART/socket).
struct PipeBuf {
    queue: Mutex<VecDeque<u8>>,
    ready: Condvar,
}

#[derive(Clone)]
struct MemPipeEnd {
    rx: Arc<PipeBuf>,
    tx: Arc<PipeBuf>,
}

fn make_pipe_pair() -> (MemPipeEnd, MemPipeEnd) {
    let a_to_b = Arc::new(PipeBuf { queue: Mutex::new(VecDeque::new()), ready: Condvar::new() });
    let b_to_a = Arc::new(PipeBuf { queue: Mutex::new(VecDeque::new()), ready: Condvar::new() });
    (
        MemPipeEnd { rx: Arc::clone(&b_to_a), tx: Arc::clone(&a_to_b) },
        MemPipeEnd { rx: a_to_b, tx: b_to_a },
    )
}

impl TransportRead for MemPipeEnd {
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), TransportError> {
        let mut q = self.rx.queue.lock().unwrap();
        for slot in buf.iter_mut() {
            while q.is_empty() {
                q = self.rx.ready.wait(q).unwrap();
            }
            *slot = q.pop_front().unwrap();
        }
        Ok(())
    }
}

impl TransportWrite for MemPipeEnd {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), TransportError> {
        let mut q = self.tx.queue.lock().unwrap();
        q.extend(buf.iter().copied());
        self.tx.ready.notify_all();
        Ok(())
    }

    fn flush(&mut self) -> Result<(), TransportError> {
        Ok(())
    }
}

#[test]
fn noise_xk_interoperates_with_snow_reference_both_directions() {
    let params: snow::params::NoiseParams =
        "Noise_XK_25519_ChaChaPoly_BLAKE2s".parse().expect("valid Noise params");

    let mut rng = ChaCha20Rng::from_seed([0x11; 32]);
    let host_kp = NoiseKeypair::generate(&mut rng);
    let box_kp = NoiseKeypair::generate(&mut rng);

    // Direction A: snow Initiator -> our no_std NoiseXkResponder
    {
        let mut snow_init = snow::Builder::new(params.clone())
            .local_private_key(host_kp.secret_bytes())
            .remote_public_key(&box_kp.public_bytes())
            .prologue(DEFAULT_PROLOGUE)
            .build_initiator()
            .expect("snow initiator");

        let mut our_resp = NoiseXkResponder::new(
            box_kp.clone(),
            vec![host_kp.public_bytes()],
            DEFAULT_PROLOGUE,
        );

        let mut buf1 = vec![0u8; 256];
        let n1 = snow_init.write_message(b"hello-from-snow", &mut buf1).unwrap();
        let p1 = our_resp.read_msg1(&buf1[..n1]).unwrap();
        assert_eq!(p1, b"hello-from-snow");

        let msg2 = our_resp.write_msg2(&mut rng, b"hello-from-hwbox").unwrap();
        let mut buf2 = vec![0u8; 256];
        let n2 = snow_init.read_message(&msg2, &mut buf2).unwrap();
        assert_eq!(&buf2[..n2], b"hello-from-hwbox");

        let mut buf3 = vec![0u8; 256];
        let n3 = snow_init.write_message(b"final-auth", &mut buf3).unwrap();
        let (p3, mut our_sess) = our_resp.read_msg3(&buf3[..n3]).unwrap();
        assert_eq!(p3, b"final-auth");
        assert_eq!(our_sess.remote_static_pubkey(), &host_kp.public_bytes());

        let mut snow_sess = snow_init.into_transport_mode().unwrap();

        // Transport round-trip snow -> ours and ours -> snow
        let mut ct = vec![0u8; 256];
        let cn = snow_sess.write_message(b"sign-commitment-tx", &mut ct).unwrap();
        let pt = our_sess.decrypt_packet(&ct[..cn]).unwrap();
        assert_eq!(pt, b"sign-commitment-tx");

        let ct2 = our_sess.encrypt_packet(b"ecdsa-signature-64b").unwrap();
        let mut pt2 = vec![0u8; 256];
        let pn2 = snow_sess.read_message(&ct2, &mut pt2).unwrap();
        assert_eq!(&pt2[..pn2], b"ecdsa-signature-64b");
    }

    // Direction B: our no_std NoiseXkInitiator -> snow Responder
    {
        let mut our_init =
            NoiseXkInitiator::new(host_kp.clone(), box_kp.public_bytes(), DEFAULT_PROLOGUE);
        let mut snow_resp = snow::Builder::new(params)
            .local_private_key(box_kp.secret_bytes())
            .prologue(DEFAULT_PROLOGUE)
            .build_responder()
            .expect("snow responder");

        let msg1 = our_init.write_msg1(&mut rng, b"init-1").unwrap();
        let mut p1 = vec![0u8; 256];
        let n1 = snow_resp.read_message(&msg1, &mut p1).unwrap();
        assert_eq!(&p1[..n1], b"init-1");

        let mut msg2 = vec![0u8; 256];
        let n2 = snow_resp.write_message(b"resp-2", &mut msg2).unwrap();
        let p2 = our_init.read_msg2(&msg2[..n2]).unwrap();
        assert_eq!(p2, b"resp-2");

        let (msg3, mut our_sess) = our_init.write_msg3(b"init-3").unwrap();
        let mut p3 = vec![0u8; 256];
        let n3 = snow_resp.read_message(&msg3, &mut p3).unwrap();
        assert_eq!(&p3[..n3], b"init-3");
        assert_eq!(snow_resp.get_remote_static().unwrap(), &host_kp.public_bytes());

        let mut snow_sess = snow_resp.into_transport_mode().unwrap();
        let ct = our_sess.encrypt_packet(b"vls-rpc-payload").unwrap();
        let mut pt = vec![0u8; 256];
        let pn = snow_sess.read_message(&ct, &mut pt).unwrap();
        assert_eq!(&pt[..pn], b"vls-rpc-payload");
    }
}

#[test]
fn noise_xk_rejects_unauthorized_peer_and_tampering() {
    let mut rng = ChaCha20Rng::from_seed([0x22; 32]);
    let allowed_host = NoiseKeypair::generate(&mut rng);
    let rogue_host = NoiseKeypair::generate(&mut rng);
    let box_kp = NoiseKeypair::generate(&mut rng);

    let mut rogue_init =
        NoiseXkInitiator::new(rogue_host, box_kp.public_bytes(), DEFAULT_PROLOGUE);
    let mut box_resp =
        NoiseXkResponder::new(box_kp.clone(), vec![allowed_host.public_bytes()], DEFAULT_PROLOGUE);

    let m1 = rogue_init.write_msg1(&mut rng, &[]).unwrap();
    box_resp.read_msg1(&m1).unwrap();
    let m2 = box_resp.write_msg2(&mut rng, &[]).unwrap();
    rogue_init.read_msg2(&m2).unwrap();
    let (m3, _rogue_sess) = rogue_init.write_msg3(&[]).unwrap();

    let err = box_resp.read_msg3(&m3).err().expect("rogue host MUST be rejected");
    assert_eq!(err, TransportError::UnauthorizedPeer);

    // Tampered ciphertext must fail AEAD authentication.
    let mut good_init =
        NoiseXkInitiator::new(allowed_host.clone(), box_kp.public_bytes(), DEFAULT_PROLOGUE);
    let mut good_resp =
        NoiseXkResponder::new(box_kp, vec![allowed_host.public_bytes()], DEFAULT_PROLOGUE);
    let m1 = good_init.write_msg1(&mut rng, &[]).unwrap();
    good_resp.read_msg1(&m1).unwrap();
    let m2 = good_resp.write_msg2(&mut rng, &[]).unwrap();
    good_init.read_msg2(&m2).unwrap();
    let (m3, mut init_sess) = good_init.write_msg3(&[]).unwrap();
    let (_, mut resp_sess) = good_resp.read_msg3(&m3).unwrap();

    assert_eq!(init_sess.short_auth_code(), resp_sess.short_auth_code());

    let mut ct = init_sess.encrypt_packet(b"authentic-message").unwrap();
    ct[5] ^= 0x01;
    assert_eq!(resp_sess.decrypt_packet(&ct), Err(TransportError::DecryptFailed));
}

#[test]
fn noise_xk_forged_key_probe_returns_decrypt_failed_not_allowlist_oracle() {
    let mut rng = ChaCha20Rng::from_seed([0x77; 32]);
    let allowed_host = NoiseKeypair::generate(&mut rng);
    let rogue_host = NoiseKeypair::generate(&mut rng);
    let box_kp = NoiseKeypair::generate(&mut rng);

    // An attacker sends msg3 with valid `es, ee`-encrypted `enc_s` carrying a candidate static
    // pubkey, but an invalid `se`-keyed payload tag (simulating lack of the candidate private key).
    // Before the fix, `rogue_host` returned `UnauthorizedPeer` while `allowed_host` returned
    // `DecryptFailed`, creating an unauthenticated allowlist oracle.
    // After the fix, `se` + payload AEAD MUST authenticate first, so BOTH return `DecryptFailed`!
    let run_corrupt_se_payload = |initiator_kp: NoiseKeypair, seed_byte: u8| -> TransportError {
        let mut r = ChaCha20Rng::from_seed([seed_byte; 32]);
        let mut init =
            NoiseXkInitiator::new(initiator_kp, box_kp.public_bytes(), DEFAULT_PROLOGUE);
        let mut resp = NoiseXkResponder::new(
            box_kp.clone(),
            vec![allowed_host.public_bytes()],
            DEFAULT_PROLOGUE,
        );
        let m1 = init.write_msg1(&mut r, &[]).unwrap();
        resp.read_msg1(&m1).unwrap();
        let m2 = resp.write_msg2(&mut r, &[]).unwrap();
        init.read_msg2(&m2).unwrap();
        let (mut m3, _) = init.write_msg3(b"payload").unwrap();
        let last = m3.len() - 1;
        m3[last] ^= 0x80; // Invalidates `se`-keyed payload AEAD tag
        resp.read_msg3(&m3).err().expect("invalid se payload tag MUST fail")
    };

    assert_eq!(run_corrupt_se_payload(allowed_host.clone(), 0x20), TransportError::DecryptFailed);
    assert_eq!(run_corrupt_se_payload(rogue_host, 0x30), TransportError::DecryptFailed);
}

#[test]
fn noise_stream_and_cobs_channel_handle_1mib_frames_fixing_597() {
    let mut rng_a = ChaCha20Rng::from_seed([0x33; 32]);
    let mut rng_b = ChaCha20Rng::from_seed([0x44; 32]);
    let host_kp = NoiseKeypair::generate(&mut rng_a);
    let box_kp = NoiseKeypair::generate(&mut rng_b);

    // Test 1: Real TCP loopback via StdIoStream<TcpStream> with full 1 MiB VLS payload (> 128 KiB!).
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback TCP");
    let addr = listener.local_addr().unwrap();
    let box_kp_srv = box_kp.clone();
    let host_pub = host_kp.public_bytes();
    let server_handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept TCP");
        let mut srv = NoiseStream::handshake_responder(
            StdIoStream::new(stream),
            box_kp_srv,
            vec![host_pub],
            DEFAULT_PROLOGUE,
            &mut rng_b,
        )
        .expect("responder handshake");
        let req = srv.recv_request().expect("recv 1 MiB request");
        assert_eq!(req.sequence, 77);
        assert_eq!(req.payload.len(), MAX_FRAME_SIZE);
        let resp = WireResponse::ok(req.sequence, req.payload);
        srv.send_response(&resp).expect("send 1 MiB response");
    });

    let tcp_cli = TcpStream::connect(addr).expect("connect loopback TCP");
    let mut cli = NoiseStream::handshake_initiator(
        StdIoStream::new(tcp_cli),
        host_kp.clone(),
        box_kp.public_bytes(),
        DEFAULT_PROLOGUE,
        &mut rng_a,
    )
    .expect("initiator handshake");
    let big_payload: Vec<u8> = (0..MAX_FRAME_SIZE).map(|i| (i % 251) as u8).collect();
    cli.send_request(&WireRequest::root(77, big_payload.clone())).expect("send 1 MiB");
    let resp = cli.recv_response().expect("recv 1 MiB");
    assert_eq!(resp.status, ResponseStatus::Ok);
    assert_eq!(resp.payload, big_payload);
    server_handle.join().unwrap();

    // Test 2: Serial COBS-CRC32 CobsNoiseChannel with 256 KiB payload (> 128 KiB!).
    let mut rng_c = ChaCha20Rng::from_seed([0x55; 32]);
    let mut rng_d = ChaCha20Rng::from_seed([0x66; 32]);
    let (pipe_host2, pipe_box2) = make_pipe_pair();
    let box_kp_srv2 = box_kp.clone();
    let server_handle2 = std::thread::spawn(move || {
        let mut srv = CobsNoiseChannel::handshake_responder(
            pipe_box2,
            box_kp_srv2,
            vec![host_pub],
            DEFAULT_PROLOGUE,
            &mut rng_d,
        )
        .expect("cobs responder handshake");
        let req = srv.recv_request().expect("recv 256 KiB over COBS");
        assert_eq!(req.payload.len(), 256 * 1024);
        srv.send_response(&WireResponse::ok(req.sequence, vec![0xAA; 200 * 1024]))
            .expect("send 200 KiB over COBS");
    });

    let mut cli2 = CobsNoiseChannel::handshake_initiator(
        pipe_host2,
        host_kp,
        box_kp.public_bytes(),
        DEFAULT_PROLOGUE,
        &mut rng_c,
    )
    .expect("cobs initiator handshake");
    let ser_payload: Vec<u8> = (0..(256 * 1024)).map(|i| (i & 0xFF) as u8).collect();
    cli2.send_request(&WireRequest::channel(9, 42, [0x02; 33], ser_payload))
        .expect("send over COBS");
    let resp2 = cli2.recv_response().expect("recv over COBS");
    assert_eq!(resp2.sequence, 9);
    assert_eq!(resp2.payload.len(), 200 * 1024);
    server_handle2.join().unwrap();

    // Reject frame strictly over 1 MiB.
    let too_big = WireRequest::root(1, vec![0u8; MAX_FRAME_SIZE + 1]);
    assert!(matches!(too_big.encode(), Err(TransportError::FrameTooLarge { .. })));
}

#[test]
fn bounded_vls_decoder_handles_over_128k_and_rejects_trailing_or_oversize() {
    // 1. Standard small VLS message (Ping)
    let ping = msgs::Ping { id: 123, message: WireString(b"hello-vls".to_vec()) };
    let decoded = decode_vls_message_bounded(&ping.as_vec()).expect("decode Ping");
    assert!(matches!(decoded, Message::Ping(p) if p.id == 123));

    // 2. Large VLS message > 128 KiB (real ~160 KiB SignWithdrawalReply PSBT) — fixes upstream #597!
    let mut outputs = Vec::with_capacity(2000);
    for i in 0..2000u64 {
        let mut script_bytes = vec![0x6a, 0x4c, 0x48]; // OP_RETURN OP_PUSHDATA1 72 bytes
        script_bytes.extend_from_slice(&[(i & 0xFF) as u8; 72]);
        outputs.push(bitcoin::TxOut {
            value: bitcoin::Amount::from_sat(1000 + i),
            script_pubkey: bitcoin::ScriptBuf::from_bytes(script_bytes),
        });
    }
    let big_tx = bitcoin::Transaction {
        version: bitcoin::transaction::Version::TWO,
        lock_time: bitcoin::absolute::LockTime::ZERO,
        input: vec![],
        output: outputs,
    };
    let big_psbt = bitcoin::psbt::Psbt::from_unsigned_tx(big_tx).expect("valid large PSBT");
    let big_reply = msgs::SignWithdrawalReply { psbt: WithSize(PsbtWrapper { inner: big_psbt }) };
    let big_bytes = big_reply.as_vec();
    assert!(
        big_bytes.len() > 128 * 1024,
        "test PSBT must exceed 128 KiB upstream limit (got {} B)",
        big_bytes.len()
    );
    let decoded_big =
        decode_vls_message_bounded(&big_bytes).expect("decode >128 KiB SignWithdrawalReply cleanly");
    match decoded_big {
        Message::SignWithdrawalReply(r) => assert_eq!(r.psbt.0.inner.unsigned_tx.output.len(), 2000),
        other => panic!("unexpected variant {:?}", other),
    }

    // 3. Trailing byte MUST fail cleanly (mitigating #596).
    let mut with_trailing = big_bytes;
    with_trailing.push(0x99);
    assert!(matches!(
        decode_vls_message_bounded(&with_trailing),
        Err(TransportError::TrailingBytes(1))
    ));

    // 4. Oversize > 1 MiB MUST fail BEFORE decoding.
    let huge = vec![0u8; MAX_FRAME_SIZE + 1];
    assert!(matches!(
        decode_vls_message_bounded(&huge),
        Err(TransportError::FrameTooLarge { .. })
    ));
}

#[test]
fn cobs_crc32_handles_zeros_bitflips_and_overflow_resync() {
    let payload: Vec<u8> = [0x00, 0x00, 0x01, 0xFF, 0x00]
        .iter()
        .copied()
        .chain((0..600).map(|i| (i % 256) as u8))
        .collect();
    let encoded = encode_cobs_crc32(&payload).unwrap();
    assert_eq!(*encoded.last().unwrap(), 0x00);
    // No interior zero bytes allowed!
    assert!(!encoded[..encoded.len() - 1].contains(&0x00));

    let decoded = decode_cobs_crc32(&encoded[..encoded.len() - 1]).unwrap();
    assert_eq!(decoded, payload);

    // Single bit flip MUST fail CRC32.
    let mut corrupted = encoded[..encoded.len() - 1].to_vec();
    corrupted[10] ^= 0x01;
    assert!(matches!(
        decode_cobs_crc32(&corrupted),
        Err(TransportError::InvalidCrc32 | TransportError::InvalidCobs)
    ));

    // Streaming decoder caps overflow safely and resyncs on next valid packet!
    let mut dec = CobsStreamDecoder::new(64);
    for _ in 0..500 {
        assert_eq!(dec.push_byte(0x41).unwrap(), None);
    }
    assert!(matches!(dec.push_byte(0x00), Err(TransportError::FrameTooLarge { .. })));

    let good = encode_cobs_crc32(b"recovered-after-flood").unwrap();
    let mut got = None;
    for b in good {
        if let Some(p) = dec.push_byte(b).unwrap() {
            got = Some(p);
        }
    }
    assert_eq!(got.unwrap(), b"recovered-after-flood");
}
