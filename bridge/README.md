# Host Proxy, Operator CLI, and Native Emulator (`bridge/`)

This workspace contains the host-side software stack for **BTC VLS Hardware Box**:

## Crates

1. **`vls-hw-proxy`** — Drop-in Core Lightning (`CLN`) `hsmd` replacement (`--subdaemon=hsmd:...`) and Ethernet TCP / USB-PTY Serial bridge:
   - Mutually authenticated `Noise_XK_25519_ChaChaPoly_BLAKE2s` over TCP (`NoiseStream`) or COBS-CRC32 Serial/PTY (`CobsNoiseChannel`), matching `firmware/vls-hw-transport`.
   - Fixes upstream VLS `#575` (`clap v4` `matches.get_flag("version")`, never `contains_id("version")`).
   - Fixes upstream VLS `#597` & `#596` (full `1 MiB` bounded reply/request framing with zero `128 KiB` panics).
   - Embeds real `vls-frontend` + `txoo` UTXO proof & block streaming (`AddBlock` / `RemoveBlock` / `BlockChunk`) + cryptographic Schnorr `SignedHeartbeat` verification.
2. **`vls-hw-ctl`** — Operator CLI:
   - `pair`: Generate Noise XK static keypair & 6-digit SAS verification bundle (`pairing.json`, mode `0600`).
   - `health`: Live Noise XK Ping RTT, `NodeInfo`, `TipInfo`, Schnorr `SignedHeartbeat` verification, and FRAM/SE/alarm telemetry.
   - `policy`: Inspect active enforcing policy limits, velocity caps, and on-chain allowlist.
   - `verify-fw`: Verify `.bin` / `.elf` SHA-256 checksums against deterministic build manifests (`sim/reports/reproducible/*.manifest.json`).
   - `recovery-dry-run`: Non-broadcasting Recovery Sweep preflight validation (address network check, mode switch check, allowlist & physical confirmation preview).
3. **`vls-hw-emu`** — Fast native Hardware Box runner wrapping `@fw-core`'s exact `SignerEngine`, `FramKvvPersister`, `HardwareApprover`, and `ChainWatchdog` over real file-backed storage (`fram.bin` 128 KiB, `nor_flash.bin` 8 MiB, independent `atecc608b_se.json` monotonic counter) serving Noise XK TCP, COBS-CRC32 Unix PTY Serial, and a local JSON-lines virtual screen/button/mode-switch control socket.

## Quick Build & Test

```bash
cd bridge
cargo test --workspace
cargo build --release --workspace
```
