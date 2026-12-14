use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use async_trait::async_trait;
use bitcoin::bip32::Xpub;
use bitcoin::blockdata::block::Header as BlockHeader;
use bitcoin::consensus::serialize;
use bitcoin::secp256k1::{PublicKey, Secp256k1};
use bitcoin::{BlockHash, Network, OutPoint, Txid};
use lightning_signer::chain::tracker::Headers;
use lightning_signer::node::SignedHeartbeat;
use lightning_signer::txoo::proof::TxoProof;
use log::{debug, error, info, warn};
use triggered::Listener;
use url::Url;
use vls_frontend::frontend::{DummySourceFactory, HTTPSourceFactory, SourceFactory};
use vls_frontend::{ChainTrack, ChainTrackDirectory, Frontend};
use vls_protocol::msgs::{self, DebugTxoProof, Message, SerBolt};
use vls_protocol::serde_bolt::{self, LargeOctets, Octets};
use vls_protocol_client::SignerPort;

use crate::transport_client::decode_reply_1mib;

const BLOCK_CHUNK_SIZE: usize = 8192;

/// Live heartbeat verification state tracked by the host proxy.
#[derive(Debug, Clone, Default)]
pub struct HeartbeatStatus {
    pub last_verified_tip_height: u32,
    pub last_heartbeat_verified_at: Option<Instant>,
    pub consecutive_valid_heartbeats: u64,
    pub verification_failures: u64,
    pub stale_alert_active: bool,
}

/// Cryptographically verify a VLS `SignedHeartbeat` against the hardware signer's heartbeat pubkey.
pub fn verify_signed_heartbeat(hb: &SignedHeartbeat, heartbeat_pubkey: &PublicKey) -> bool {
    let secp = Secp256k1::new();
    hb.verify(heartbeat_pubkey, &secp)
}

/// Implements `vls_frontend::ChainTrackDirectory` backed by our Noise XK `HardwareSignerPort`
/// with full 1 MiB reply decoding (fixing upstream #597) and live heartbeat verification.
pub struct HwSignerPortFront {
    pub signer_port: Arc<dyn SignerPort>,
    pub network: Network,
    pub trackers: Vec<Arc<dyn ChainTrack>>,
    pub heartbeat_status: Arc<Mutex<HeartbeatStatus>>,
}

impl HwSignerPortFront {
    /// Create a new frontend chain-tracking directory for the paired hardware box.
    pub fn new(signer_port: Arc<dyn SignerPort>, network: Network) -> Self {
        let heartbeat_status = Arc::new(Mutex::new(HeartbeatStatus::default()));
        let front = HwNodePortFront::new(
            Arc::clone(&signer_port),
            network,
            Arc::clone(&heartbeat_status),
        );
        let trackers = vec![Arc::new(front) as Arc<dyn ChainTrack>];
        Self { signer_port, network, trackers, heartbeat_status }
    }
}

#[async_trait]
impl ChainTrackDirectory for HwSignerPortFront {
    fn tracker(&self, _node_id: &PublicKey) -> Arc<dyn ChainTrack> {
        Arc::clone(&self.trackers[0])
    }

    async fn trackers(&self) -> Vec<Arc<dyn ChainTrack>> {
        self.trackers.clone()
    }
}

#[derive(Clone)]
struct NodeKeys {
    node_id: PublicKey,
    heartbeat_pubkey: PublicKey,
}

pub(crate) struct HwNodePortFront {
    signer_port: Arc<dyn SignerPort>,
    network: Network,
    node_keys: Mutex<Option<NodeKeys>>,
    block_chunk_size: usize,
    heartbeat_status: Arc<Mutex<HeartbeatStatus>>,
}

impl HwNodePortFront {
    fn new(
        signer_port: Arc<dyn SignerPort>,
        network: Network,
        heartbeat_status: Arc<Mutex<HeartbeatStatus>>,
    ) -> Self {
        Self {
            signer_port,
            network,
            node_keys: Mutex::new(None),
            block_chunk_size: BLOCK_CHUNK_SIZE,
            heartbeat_status,
        }
    }

    async fn wait_ready(&self) {
        let mut attempt: u64 = 0;
        while !self.signer_port.is_ready() {
            if attempt % 50 == 0 {
                info!("vls-hw-proxy frontend waiting for HsmdInit on hardware box...");
            }
            attempt += 1;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn populate_keys(&self) -> NodeKeys {
        self.wait_ready().await;
        let reply = self
            .signer_port
            .handle_message(msgs::NodeInfo {}.as_vec())
            .await
            .expect("NodeInfo transport failed");
        match decode_reply_1mib(&reply) {
            Ok(Message::NodeInfoReply(m)) => {
                let xpubkey = Xpub::decode(&m.bip32.0).expect("NodeInfoReply bip32 xpubkey");
                let heartbeat_pubkey = xpubkey.public_key;
                let node_id = PublicKey::from_slice(&m.node_id.0).expect("NodeInfoReply node_id");
                let keys = NodeKeys { node_id, heartbeat_pubkey };
                *self.node_keys.lock().unwrap() = Some(keys.clone());
                keys
            }
            other => panic!("unexpected NodeInfoReply: {:?}", other),
        }
    }

    async fn maybe_stream_block(&self, proof: TxoProof) -> TxoProof {
        let (proof, block_opt) = proof.take_block();
        if let Some(block) = block_opt {
            let block_hash = block.block_hash();
            let bytes = serialize(&block);
            let mut offset = 0u32;
            for chunk in bytes.chunks(self.block_chunk_size) {
                let req =
                    msgs::BlockChunk { hash: block_hash, offset, content: Octets(chunk.to_vec()) };
                let reply_bytes = self
                    .signer_port
                    .handle_message(req.as_vec())
                    .await
                    .expect("BlockChunk failed");
                match decode_reply_1mib(&reply_bytes) {
                    Ok(Message::BlockChunkReply(_)) => {}
                    other => panic!("unexpected {:?} waiting for BlockChunkReply", other),
                }
                offset += chunk.len() as u32;
            }
        }
        proof
    }
}

#[async_trait]
impl ChainTrack for HwNodePortFront {
    fn log_prefix(&self) -> String {
        let lock = self.node_keys.lock().unwrap();
        if let Some(nk) = lock.as_ref() {
            let id = nk.node_id.serialize();
            format!("hw-tracker {}", hex::encode(&id[0..4]))
        } else {
            "hw-tracker".to_string()
        }
    }

    async fn id(&self) -> Vec<u8> {
        if let Some(nk) = self.node_keys.lock().unwrap().as_ref() {
            return nk.node_id.serialize().to_vec();
        }
        self.populate_keys().await.node_id.serialize().to_vec()
    }

    async fn heartbeat_pubkey(&self) -> PublicKey {
        if let Some(nk) = self.node_keys.lock().unwrap().as_ref() {
            return nk.heartbeat_pubkey;
        }
        self.populate_keys().await.heartbeat_pubkey
    }

    fn network(&self) -> Network {
        self.network
    }

    async fn tip_info(&self) -> (u32, BlockHash) {
        self.wait_ready().await;
        let reply = self
            .signer_port
            .handle_message(msgs::TipInfo {}.as_vec())
            .await
            .expect("TipInfo failed");
        match decode_reply_1mib(&reply) {
            Ok(Message::TipInfoReply(m)) => (m.height, m.block_hash),
            other => panic!("unexpected TipInfoReply: {:?}", other),
        }
    }

    async fn forward_watches(&self) -> (Vec<Txid>, Vec<OutPoint>) {
        self.wait_ready().await;
        let reply = self
            .signer_port
            .handle_message(msgs::ForwardWatches {}.as_vec())
            .await
            .expect("ForwardWatches failed");
        match decode_reply_1mib(&reply) {
            Ok(Message::ForwardWatchesReply(m)) => (m.txids.0, m.outpoints.0),
            other => panic!("unexpected ForwardWatchesReply: {:?}", other),
        }
    }

    async fn reverse_watches(&self) -> (Vec<Txid>, Vec<OutPoint>) {
        self.wait_ready().await;
        let reply = self
            .signer_port
            .handle_message(msgs::ReverseWatches {}.as_vec())
            .await
            .expect("ReverseWatches failed");
        match decode_reply_1mib(&reply) {
            Ok(Message::ReverseWatchesReply(m)) => (m.txids.0, m.outpoints.0),
            other => panic!("unexpected ReverseWatchesReply: {:?}", other),
        }
    }

    async fn add_block(&self, header: BlockHeader, proof: TxoProof) {
        self.wait_ready().await;
        let proof = self.maybe_stream_block(proof).await;
        let req = msgs::AddBlock {
            header: Octets(serialize(&header)),
            unspent_proof: Some(DebugTxoProof(proof)),
        };
        let reply = self
            .signer_port
            .handle_message(req.as_vec())
            .await
            .expect("AddBlock failed");
        match decode_reply_1mib(&reply) {
            Ok(Message::AddBlockReply(_)) => {}
            Ok(Message::SignerError(msgs::SignerError { code, message })) => {
                if code == msgs::CODE_ORPHAN_BLOCK {
                    warn!("hardware signer returned OrphanBlock: {:?}", message);
                } else {
                    error!("hardware signer rejected AddBlock (code={}): {:?}", code, message);
                }
            }
            other => panic!("unexpected AddBlockReply: {:?}", other),
        }
    }

    async fn remove_block(&self, proof: TxoProof, prev_headers: Headers) {
        self.wait_ready().await;
        let proof = self.maybe_stream_block(proof).await;
        let req = msgs::RemoveBlock {
            unspent_proof: Some(LargeOctets(serialize(&proof))),
            prev_block_header: prev_headers.0,
            prev_filter_header: prev_headers.1,
        };
        let reply = self
            .signer_port
            .handle_message(req.as_vec())
            .await
            .expect("RemoveBlock failed");
        match decode_reply_1mib(&reply) {
            Ok(Message::RemoveBlockReply(_)) => {}
            Ok(Message::SignerError(err)) => {
                error!("hardware signer rejected RemoveBlock: {:?}", err);
            }
            other => panic!("unexpected RemoveBlockReply: {:?}", other),
        }
    }

    async fn beat(&self) -> SignedHeartbeat {
        self.wait_ready().await;
        let reply = self
            .signer_port
            .handle_message(msgs::GetHeartbeat {}.as_vec())
            .await
            .expect("GetHeartbeat failed");
        match decode_reply_1mib(&reply) {
            Ok(Message::GetHeartbeatReply(m)) => {
                let mut ser_hb = m.heartbeat.0;
                let hb: SignedHeartbeat = serde_bolt::from_vec(&mut ser_hb).expect("bad heartbeat");
                let pubkey = self.heartbeat_pubkey().await;
                let mut st = self.heartbeat_status.lock().unwrap();
                if verify_signed_heartbeat(&hb, &pubkey) {
                    st.last_verified_tip_height = hb.heartbeat.chain_height;
                    st.last_heartbeat_verified_at = Some(Instant::now());
                    st.consecutive_valid_heartbeats += 1;
                    st.stale_alert_active = false;
                    debug!(
                        "Verified hardware box heartbeat at height {} (count={})",
                        hb.heartbeat.chain_height, st.consecutive_valid_heartbeats
                    );
                } else {
                    st.verification_failures += 1;
                    st.stale_alert_active = true;
                    error!("CRITICAL: Hardware box SignedHeartbeat signature verification FAILED!");
                }
                hb
            }
            other => panic!("unexpected GetHeartbeatReply: {:?}", other),
        }
    }
}

/// Start the real `vls-frontend` TXOO chain follower + heartbeat monitor against `bitcoind`.
pub fn start_vls_frontend(
    signer_port: Arc<dyn SignerPort>,
    network: Network,
    datadir: PathBuf,
    bitcoind_rpc_url: Url,
    txoo_source_url: Option<Url>,
    shutdown_signal: Listener,
) -> Result<(Arc<HwSignerPortFront>, tokio::runtime::Runtime)> {
    let front = Arc::new(HwSignerPortFront::new(signer_port, network));
    let source_factory: Arc<dyn SourceFactory> = match txoo_source_url {
        Some(url) => {
            info!("Using TXOO HTTP oracle source: {}", url);
            Arc::new(HTTPSourceFactory::new(url, network))
        }
        None => {
            info!("Using local persistent TXOO DummySourceFactory in {}", datadir.display());
            Arc::new(DummySourceFactory::new(datadir, network))
        }
    };

    let frontend = Frontend::new(
        front.clone(),
        source_factory,
        bitcoind_rpc_url,
        shutdown_signal,
    );

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("vls-hw-frontend")
        .worker_threads(2)
        .build()?;

    runtime.block_on(async {
        frontend.start();
    });

    Ok((front, runtime))
}
