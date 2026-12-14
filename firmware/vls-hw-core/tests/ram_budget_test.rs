//! Measures exact live & peak heap allocations for 120 real VLS channels inside `SignerEngine`
//! + `FramKvvPersister`, proving the firmware fits comfortably inside STM32H743VIT6's 1 MiB SRAM.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use bitcoin::bip32::DerivationPath;
use bitcoin::hashes::Hash;
use bitcoin::secp256k1::{PublicKey, Secp256k1, SecretKey};
use bitcoin::{Network, OutPoint, Txid};
use lightning_signer::channel::{ChannelSetup, CommitmentType};
use lightning_signer::lightning::ln::chan_utils::ChannelPublicKeys;
use lightning_signer::lightning::ln::channel_keys::{
    DelayedPaymentBasepoint, HtlcBasepoint, RevocationBasepoint,
};
use lightning_signer::persist::Persist;
use vls_hw_core::virtual_hal::{
    MemFram, MemNorFlash, SoftSeCounter, VirtualButtons, VirtualClock, VirtualDisplayUi,
    VirtualEntropy, VirtualModeSwitch,
};
use vls_hw_core::{boot_signer_fail_closed, OperatingMode, SignerConfig};

struct CountingAlloc;

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            let cur = LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK_BYTES.fetch_max(cur, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = System.realloc(ptr, layout, new_size);
        if !new_ptr.is_null() {
            if new_size >= layout.size() {
                let diff = new_size - layout.size();
                let cur = LIVE_BYTES.fetch_add(diff, Ordering::Relaxed) + diff;
                PEAK_BYTES.fetch_max(cur, Ordering::Relaxed);
            } else {
                LIVE_BYTES.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        new_ptr
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn test_pubkey(scalar: u8) -> PublicKey {
    let secp = Secp256k1::new();
    let mut bytes = [0u8; 32];
    bytes[31] = scalar.max(1);
    let sk = SecretKey::from_slice(&bytes).unwrap();
    PublicKey::from_secret_key(&secp, &sk)
}

fn make_channel_setup(index: u32) -> ChannelSetup {
    let mut txid_bytes = [0u8; 32];
    txid_bytes[0..4].copy_from_slice(&index.to_be_bytes());
    txid_bytes[31] = 0x22;
    let base = ((index % 200) as u8).saturating_add(1);
    ChannelSetup {
        is_outbound: true,
        channel_value_sat: 5_000_000,
        push_value_msat: 0,
        funding_outpoint: OutPoint::new(Txid::from_byte_array(txid_bytes), 0),
        holder_selected_contest_delay: 144,
        holder_shutdown_script: None,
        counterparty_points: ChannelPublicKeys {
            funding_pubkey: test_pubkey(base),
            revocation_basepoint: RevocationBasepoint(test_pubkey(base.wrapping_add(1).max(1))),
            payment_point: test_pubkey(base.wrapping_add(2).max(1)),
            delayed_payment_basepoint: DelayedPaymentBasepoint(test_pubkey(
                base.wrapping_add(3).max(1),
            )),
            htlc_basepoint: HtlcBasepoint(test_pubkey(base.wrapping_add(4).max(1))),
        },
        counterparty_selected_contest_delay: 144,
        counterparty_shutdown_script: None,
        commitment_type: CommitmentType::AnchorsZeroFeeHtlc,
    }
}

#[test]
fn ram_budget_120_channels_fits_under_1mb_sram() {
    // Allocate external SPI FRAM (128 KiB) and QSPI NOR (2 MiB simulated) BEFORE measuring
    // firmware SRAM heap, because on STM32H743 those are external SPI/QSPI chips!
    let fram = MemFram::new_fm25v10();
    let nor = MemNorFlash::new_compact(2 * 1024 * 1024);
    let se = SoftSeCounter::new([0xA5; 32]);

    let baseline_live = LIVE_BYTES.load(Ordering::SeqCst);
    PEAK_BYTES.store(baseline_live, Ordering::SeqCst);

    let cfg = SignerConfig::new(Network::Regtest, [0x42; 32], [0x77; 16]);
    let engine = boot_signer_fail_closed(
        cfg,
        fram,
        nor,
        se,
        VirtualDisplayUi::default(),
        VirtualButtons::new_timeout_default(),
        VirtualModeSwitch::new(OperatingMode::Enforcing),
        VirtualClock::new(1_710_000_000),
        VirtualEntropy::new([0x99; 32]),
    )
    .expect("boot engine");

    let node = Arc::clone(engine.node().unwrap());
    let persister = Arc::clone(engine.persister());

    for i in 1..=120u64 {
        let peer_pk = test_pubkey(((i % 250) as u8).max(1)).serialize();
        let setup = make_channel_setup(i as u32);
        persister.enter().unwrap();
        let (chan_id, _) = node.new_channel(i, &peer_pk, &node).unwrap();
        let _ = node.setup_channel(chan_id, None, setup, &DerivationPath::master()).unwrap();
        let _ = persister.prepare();
        persister.commit().unwrap();
    }

    let live_after = LIVE_BYTES.load(Ordering::SeqCst).saturating_sub(baseline_live);
    let peak_after = PEAK_BYTES.load(Ordering::SeqCst).saturating_sub(baseline_live);
    let stats = persister.stats();

    println!(
        "[RAM-BUDGET] 120 real VLS channels: live_heap={} KiB ({} B), peak_heap={} KiB ({} B), fram_hot={} B (<128 KiB), nor_cold={} B",
        live_after / 1024,
        live_after,
        peak_after / 1024,
        peak_after,
        stats.fram_used_bytes,
        stats.nor_cold_bytes
    );

    assert!(
        live_after < 768 * 1024,
        "120-channel live firmware heap ({} B) MUST fit well inside STM32H743 1 MiB SRAM",
        live_after
    );
    assert!(
        peak_after < 1024 * 1024,
        "120-channel peak firmware heap ({} B) MUST fit inside STM32H743 1 MiB SRAM",
        peak_after
    );
    assert!(stats.fram_used_bytes < 128 * 1024);
}
