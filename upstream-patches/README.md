# Upstream VLS Patch Set (`validating-lightning-signer`)

These patches target upstream [`lightning-signer/validating-lightning-signer`](https://gitlab.com/lightning-signer/validating-lightning-signer) `main` at commit `fcdb7805bbdf5b4900ccee25ecb61dacafd2e5d4` (`v0.15.0-rc.1`) and are ready for upstream GitLab Merge Request submission.

## Included Patches

### 1. `0001-vls-proxy-use-get_flag-and-handle_hsmd_version-in-se.patch` — Fixes GitLab `#575`
- **Root Cause**: Following the `clap` v3 -> v4 upgrade, `vls-proxy/src/serial_main.rs` retained `matches.contains_id("version")` and `matches.contains_id("test")`. Because `ArgAction::SetTrue` flags always exist in `ArgMatches` with default value `false`, `contains_id()` unconditionally returned `true`, causing `remote_hsmd_serial` to immediately print `VLS_CLN_VERSION` and exit 0 (or enter `--test` mode) instead of entering `SignerLoop`.
- **Fix**:
  - Replace `matches.contains_id("version")` with `util::handle_hsmd_version(&matches)` (matching `socket_main.rs`, which calls `matches.get_flag("version")`).
  - Replace `matches.contains_id("test")` with `matches.get_flag("test")`.
  - Add regression unit tests `test_clap_v4_flags_default_false` and `test_clap_v4_flags_explicit_true`.

### 2. `0002-vls-proxy-support-1-MiB-signer-replies-and-prevent-l.patch` — Fixes GitLab `#597` (and bounds `read_raw` from `#596`)
- **Root Cause**:
  1. `vls-protocol/src/msgs.rs` enforced `MAX_MESSAGE_SIZE = 128 * 1024` (128 KiB) for all decoded messages, causing large legitimate signer replies such as `ReverseWatchesReply` with 4,000 outpoints (~144 KiB) to return `Error::MessageTooLarge` and panic `vls-proxy/src/portfront.rs:218` (`NodePortFront::reverse_watches`) and `log_reply!` (`vls-common/src/macros.rs`) when debug logging is enabled.
  2. `msgs::read_raw` previously allocated the raw 4-byte wire-supplied length without checking an upper bound (`#596`), enabling a 4 GiB allocation DoS on a corrupted or malicious serial stream.
- **Fix**:
  - Add `pub const MAX_REPLY_MESSAGE_SIZE: u32 = 1024 * 1024;` (1 MiB) plus `from_vec_with_max_size`, `from_reader_with_max_size`, and `read_raw_with_max_size` in `vls-protocol/src/msgs.rs`, bounding `read_raw` before allocating.
  - Update `log_reply!` in `vls-common/src/macros.rs` to parse with `MAX_REPLY_MESSAGE_SIZE` and emit `log::warn!` instead of panicking on unparseable replies.
  - Update `vls-proxy/src/serial.rs` and `vls-proxy/src/portfront.rs` to read and parse signer replies up to 1 MiB without panicking.
  - Add regression tests `large_reply_1mib_limit_test` (`vls-protocol`) and `test_reverse_watches_over_128kib_within_1mib` (`vls-proxy`) using a 4,000-outpoint `ReverseWatchesReply` (>128 KiB, <1 MiB) and verifying oversized `u32::MAX` rejection without allocation.

## Verification

Run the included verification script against an upstream checkout:

```bash
./upstream-patches/verify_patches.sh /path/to/validating-lightning-signer
```

Or apply directly:

```bash
git am upstream-patches/0001-*.patch upstream-patches/0002-*.patch
cargo test -p vls-protocol -p vls-proxy --lib --bins
```
