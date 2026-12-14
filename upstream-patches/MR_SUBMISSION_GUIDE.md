# Upstream VLS GitLab Merge Request Submission Guide

This guide provides copy-paste commands and maintainer-ready Merge Request descriptions for submitting our two upstream fixes to [`lightning-signer/validating-lightning-signer`](https://gitlab.com/lightning-signer/validating-lightning-signer).

> **Live Upstream Verification (`2026-12-14`)**:
> - Upstream `origin/main` tip verified at `fcdb7805bbdf5b4900ccee25ecb61dacafd2e5d4` (`v0.15.0-rc.1`).
> - Both [`#575`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/issues/575) and [`#597`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/issues/597) are confirmed **open with 0 competing MRs**.
> - Both patches apply cleanly individually and combined against `origin/main` with **4/4 regression tests passing** (see [`README.md`](./README.md) and [`verify_patches.sh`](./verify_patches.sh)).

---

## Prerequisites

1. Fork [`lightning-signer/validating-lightning-signer`](https://gitlab.com/lightning-signer/validating-lightning-signer) to your GitLab account (`https://gitlab.com/<YOUR_GITLAB_USER>/validating-lightning-signer.git`).
2. Optionally run our local verifier first from the `btc-vls-hw-box` repository root:
   ```bash
   ./upstream-patches/verify_patches.sh /tmp/vls-upstream-verify
   ```
3. Clone upstream VLS into a clean working directory and add your GitLab fork as `fork`:
   ```bash
   export VLS_PATCH_DIR="$(pwd)/upstream-patches"
   git clone https://gitlab.com/lightning-signer/validating-lightning-signer.git /tmp/vls-mr-work
   cd /tmp/vls-mr-work
   git remote add fork "https://gitlab.com/<YOUR_GITLAB_USER>/validating-lightning-signer.git"
   git fetch origin main
   ```

---

## MR #1 — Fix `remote_hsmd_serial` `clap` v4 Flag Regression (`#575`)

### 1. Branch, Apply, Test & Push

```bash
cd /tmp/vls-mr-work
git checkout -B fix/serial-clap-v4-575 origin/main
git apply --check "${VLS_PATCH_DIR}/0001-vls-proxy-use-get_flag-and-handle_hsmd_version-in-se.patch"
git apply "${VLS_PATCH_DIR}/0001-vls-proxy-use-get_flag-and-handle_hsmd_version-in-se.patch"

# Run targeted regression tests
cargo test -p vls-proxy --bin remote_hsmd_serial test_clap_v4_flags -- --nocapture

# Commit with your GitLab author identity and push to your fork
git add vls-proxy/src/serial_main.rs
git commit -m "vls-proxy: use get_flag and handle_hsmd_version in serial_main"
git push -u fork fix/serial-clap-v4-575
```

Then open the GitLab Merge Request URL printed by `git push` targeting `lightning-signer/validating-lightning-signer:main`.

### 2. Copy-Paste GitLab MR Title

```text
vls-proxy: use get_flag and handle_hsmd_version in serial_main (fixes #575)
```

### 3. Copy-Paste GitLab MR Description

```markdown
### Summary

Fixes `remote_hsmd_serial` exiting immediately after the `clap` v3 -> v4 migration by replacing `matches.contains_id("version")` and `matches.contains_id("test")` with `util::handle_hsmd_version(&matches)` and `matches.get_flag("test")`, plus unit tests for default and explicit flag parsing.

### Root Cause

In `clap` v4, boolean flags configured with `ArgAction::SetTrue` are always populated in `ArgMatches` with a default value of `false`. Because `vls-proxy/src/serial_main.rs` still checked `matches.contains_id("version")` and `matches.contains_id("test")`:
1. `matches.contains_id("version")` unconditionally evaluated to `true`, printing `VLS_CLN_VERSION` and returning `Ok(())` before starting `SignerLoop` (or panicking if `VLS_CLN_VERSION` was unset).
2. Even past `--version`, `matches.contains_id("test")` unconditionally evaluated to `true`, entering `run_test()` instead of `SignerLoop`.

`vls-proxy/src/socket_main.rs` already uses `util::handle_hsmd_version(&matches)` (`matches.get_flag("version")`).

### Changes

- `vls-proxy/src/serial_main.rs`:
  - Replace manual `matches.contains_id("version")` block with `util::handle_hsmd_version(&matches)`.
  - Replace `matches.contains_id("test")` with `matches.get_flag("test")`.
  - Add unit tests `test_clap_v4_flags_default_false` and `test_clap_v4_flags_explicit_true`.

### Verification / Regression Tests

```bash
cargo test -p vls-proxy --bin remote_hsmd_serial test_clap_v4_flags -- --nocapture
```

- `tests::test_clap_v4_flags_default_false` — **PASS** (verifies `version`, `test`, `git-desc`, and `handle_hsmd_version` are all `false` when no flags are passed).
- `tests::test_clap_v4_flags_explicit_true` — **PASS** (verifies `--version` and `--test` parse independently).

Closes #575
```

---

## MR #2 — Support 1 MiB Signer Replies, Bound `read_raw`, and Prevent `log_reply!` Panics (`#597` / `#596`)

### 1. Branch, Apply, Test & Push

```bash
cd /tmp/vls-mr-work
git checkout -B fix/serial-1mib-reply-597 origin/main
git apply --check "${VLS_PATCH_DIR}/0002-vls-proxy-support-1-MiB-signer-replies-and-prevent-l.patch"
git apply "${VLS_PATCH_DIR}/0002-vls-proxy-support-1-MiB-signer-replies-and-prevent-l.patch"

# Run targeted regression tests across vls-protocol and vls-proxy
cargo test -p vls-protocol large_reply_1mib_limit_test -- --nocapture
cargo test -p vls-proxy --lib test_reverse_watches_over_128kib_within_1mib -- --nocapture

# Commit with your GitLab author identity and push to your fork
git add vls-common/src/macros.rs vls-protocol/src/msgs.rs vls-proxy/src/portfront.rs vls-proxy/src/serial.rs
git commit -m "vls-proxy: support 1 MiB signer replies and bound read_raw"
git push -u fork fix/serial-1mib-reply-597
```

Then open the GitLab Merge Request URL printed by `git push` targeting `lightning-signer/validating-lightning-signer:main`.

### 2. Copy-Paste GitLab MR Title

```text
vls-proxy: support 1 MiB signer replies and prevent log_reply! panics (fixes #597)
```

### 3. Copy-Paste GitLab MR Description

```markdown
### Summary

Raises the signer reply decode limit to a bounded `1 MiB` (`MAX_REPLY_MESSAGE_SIZE`), prevents `log_reply!` and `SignerLoop` preapproval inspection from panicking on oversized/unparseable signer replies, and enforces the `1 MiB` bound in `msgs::read_raw` before allocating (addressing the unbounded allocation vector noted in `#596`).

### Root Cause

1. `vls-protocol/src/msgs.rs` enforced a single `MAX_MESSAGE_SIZE = 128 * 1024` (128 KiB) limit for all decoded messages. Legitimate signer replies on active routing nodes—such as `ReverseWatchesReply` containing ~4,000 outpoints (~144 KiB)—failed with `Error::MessageTooLarge`, causing immediate panics in:
   - `vls-proxy/src/portfront.rs` (`NodePortFront::reverse_watches` / `forward_watches` / other `ChainTrack` replies),
   - `vls-common/src/macros.rs` (`log_reply!` `.expect("parse reply failed")` whenever `RUST_LOG=debug`), and
   - `vls-proxy/src/serial.rs` (`SignerLoop` preapproval reply inspection).
2. `msgs::read_raw` allocated `Vec::resize(len as usize, 0)` directly from the wire-supplied `u32` length without an upper bound (`#596`), allowing a corrupted or malicious serial stream header (`u32::MAX`) to trigger a 4 GiB allocation panic/OOM.

### Changes

- `vls-protocol/src/msgs.rs`:
  - Add `pub const MAX_REPLY_MESSAGE_SIZE: u32 = 1024 * 1024;` (1 MiB), keeping default `MAX_MESSAGE_SIZE` (128 KiB) intact for incoming requests.
  - Add `read_raw_with_max_size`, `from_vec_with_max_size`, and `from_reader_with_max_size`, checking `len <= max_size` before allocating.
  - Bound `read_raw` to `MAX_REPLY_MESSAGE_SIZE`.
  - Add unit test `large_reply_1mib_limit_test` covering a 4,000-outpoint (`144,006 B`) `ReverseWatchesReply`, verifying `from_vec` fails at 128 KiB, `from_vec_with_max_size` succeeds at 1 MiB, and `MAX_REPLY_MESSAGE_SIZE + 1` / `u32::MAX` are rejected without allocation.
- `vls-common/src/macros.rs`:
  - Update `log_reply!` to parse with `from_vec_with_max_size(..., MAX_REPLY_MESSAGE_SIZE)` and emit `log::warn!` instead of panicking on parse errors.
- `vls-proxy/src/portfront.rs`:
  - Decode signer replies with `from_vec_with_max_size(..., MAX_REPLY_MESSAGE_SIZE)`.
  - Add async unit test `test_reverse_watches_over_128kib_within_1mib` verifying `NodePortFront::reverse_watches()` decodes 4,000 outpoints (`> 128 KiB`) cleanly.
- `vls-proxy/src/serial.rs`:
  - Use `read_raw_with_max_size(..., MAX_REPLY_MESSAGE_SIZE)` in `SerialSignerPort` and `SignerLoop::handle_message`, and non-panicking `from_vec_with_max_size` in `SignerLoop` preapproval inspection.

### Verification / Regression Tests

```bash
cargo test -p vls-protocol large_reply_1mib_limit_test -- --nocapture
cargo test -p vls-proxy --lib test_reverse_watches_over_128kib_within_1mib -- --nocapture
```

- `msgs::tests::large_reply_1mib_limit_test` — **PASS** (`144,006 B` reply decoded; `1 MiB + 1` and `u32::MAX` rejected before allocation).
- `portfront::tests::test_reverse_watches_over_128kib_within_1mib` — **PASS** (4,000 outpoints decoded via `NodePortFront::reverse_watches()`).

Closes #597
Related: #596
```

---

## After Opening Both MRs

1. Wait for GitLab CI pipelines on both MRs to turn green.
2. Paste both live GitLab MR URLs into `opensats/REFERENCE_OUTREACH.md` (replacing `<GITLAB_MR_URL>`) before sending outreach emails to VLS maintainers.
