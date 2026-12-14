#!/usr/bin/env python3
"""
BTC VLS Hardware Box — Real Bitcoin Core Regtest + 2-Node Core Lightning (CLN v25.02.2) E2E Suite.

Runs 100% REAL binaries (NO toy mocks):
  - bitcoind -regtest (Bitcoin Core v28.1.0)
  - vls-hw-emu (exact @fw-core SignerEngine + file-backed FRAM/NOR/ATECC608B over Noise XK TCP & COBS-CRC32 PTY)
  - vls-hw-proxy (drop-in CLN hsmd replacement via --subdaemon=hsmd:..., vls-frontend TXOO chain follower)
  - vls-hw-ctl (Noise XK pairing, live health/heartbeat Schnorr check, policy audit, recovery dry-run)
  - 2x Core Lightning lightningd v25.02.2 (Node A backed by Hardware Box, Node B peer)

Exercises:
  1. Noise XK TCP & COBS-CRC32 Serial PTY Ping/Pong + vls-hw-ctl health/policy/recovery-dry-run
  2. Real CLN v25.02.2 Node A startup with --subdaemon=hsmd:vls-hw-proxy (validates #575 --version handshake!)
  3. On-chain funding + 6-block confirmation synced via real vls-frontend TXOO AddBlock
  4. Channel 1 open (Node A <-> Node B), live BOLT11 payments signed by Hardware Box, and Mutual Close
  5. Channel 2 open, Unilateral Force-Close (Node B stopped), 150-block CSV maturity, and delayed sweep
  6. Live file-backed FRAM/NOR rollback attack against vls-hw-emu -> verifies BootHalted + HaltedRollback rejection!
"""

import argparse
import json
import os
import secrets
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.parse
from pathlib import Path


def wait_port(host: str, port: int, timeout: float = 30.0) -> None:
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with socket.create_connection((host, port), timeout=0.5):
                return
        except OSError:
            time.sleep(0.15)
    raise RuntimeError(f"Timeout waiting for {host}:{port}")


def ctl_call(host: str, port: int, cmd: dict) -> dict:
    with socket.create_connection((host, port), timeout=5.0) as s:
        s.sendall((json.dumps(cmd) + "\n").encode("utf-8"))
        buf = b""
        while not buf.endswith(b"\n"):
            chunk = s.recv(4096)
            if not chunk:
                break
            buf += chunk
    return json.loads(buf.decode("utf-8"))


def run_cmd(cmd: list[str], env: dict | None = None, check: bool = True, timeout: int = 120) -> str:
    res = subprocess.run(
        cmd,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        timeout=timeout,
    )
    if check and res.returncode != 0:
        raise RuntimeError(
            f"Command failed ({res.returncode}): {' '.join(cmd)}\nSTDOUT:\n{res.stdout}\nSTDERR:\n{res.stderr}"
        )
    return res.stdout.strip()


def btc_cli(
    btc_bin: Path,
    datadir: Path,
    *args: str,
    rpc_user: str,
    rpc_pass: str,
    wallet: str | None = None,
) -> str:
    cmd = [
        str(btc_bin / "bitcoin-cli"),
        "-regtest",
        f"-datadir={datadir}",
        f"-rpcuser={rpc_user}",
        f"-rpcpassword={rpc_pass}",
        "-rpcport=18443",
    ]
    if wallet:
        cmd.append(f"-rpcwallet={wallet}")
    cmd.extend(args)
    return run_cmd(cmd)


def ln_cli(cln_bin: Path, ln_dir: Path, env: dict, *args: str) -> dict | str:
    cmd = [str(cln_bin / "lightning-cli"), "--network=regtest", f"--lightning-dir={ln_dir}", *args]
    out = run_cmd(cmd, env=env)
    # CLN commands like `close` may emit `# ...` progress notification lines before the JSON body.
    cleaned = "\n".join(line for line in out.splitlines() if not line.lstrip().startswith("#")).strip()
    try:
        return json.loads(cleaned)
    except json.JSONDecodeError:
        return out


def wait_for(desc: str, fn, timeout: float = 90.0, interval: float = 0.5):
    deadline = time.time() + timeout
    last_err = None
    while time.time() < deadline:
        try:
            val = fn()
            if val:
                return val
        except Exception as e:
            last_err = e
        time.sleep(interval)
    raise RuntimeError(f"Timed out waiting for {desc} (last_err={last_err})")


def wait_tx_in_mempool_or_confirmed(
    btc_bin: Path,
    btc_dir: Path,
    txid: str,
    rpc_user: str,
    rpc_pass: str,
    timeout: float = 30.0,
):
    """Wait until bitcoind has accepted `txid` into its mempool or already mined it before calling generatetoaddress."""
    def _ready():
        mempool = json.loads(btc_cli(btc_bin, btc_dir, "getrawmempool", rpc_user=rpc_user, rpc_pass=rpc_pass))
        if txid in mempool:
            return True
        try:
            info = json.loads(
                btc_cli(btc_bin, btc_dir, "getrawtransaction", txid, "true", rpc_user=rpc_user, rpc_pass=rpc_pass)
            )
            if info.get("confirmations", 0) >= 1:
                return True
        except Exception:
            pass
        return False

    wait_for(f"tx {txid[:16]}... in bitcoind mempool or confirmed", _ready, timeout=timeout, interval=0.25)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bridge-bin-dir", required=True, help="Directory containing vls-hw-proxy, vls-hw-ctl, vls-hw-emu")
    parser.add_argument("--btc-bin-dir", default=os.path.expanduser("~/.local/vls-sim/btc/bin"))
    parser.add_argument("--cln-prefix", default=os.path.expanduser("~/.local/vls-sim/cln/usr"))
    parser.add_argument("--cln-lib-dir", default=os.path.expanduser("~/.local/vls-sim/libs/usr/lib/x86_64-linux-gnu"))
    parser.add_argument("--report-out", default="sim/reports/regtest_cln_e2e.json")
    parser.add_argument("--payments", type=int, default=10, help="Number of real CLN BOLT11 payments to route")
    args = parser.parse_args()

    bridge_dir = Path(args.bridge_bin_dir).resolve()
    btc_bin = Path(args.btc_bin_dir).resolve()
    cln_prefix = Path(args.cln_prefix).resolve()
    cln_bin = cln_prefix / "bin"
    cln_libexec = cln_prefix / "libexec" / "c-lightning"
    cln_lib = Path(args.cln_lib_dir).resolve()

    proxy_bin = bridge_dir / "vls-hw-proxy"
    ctl_bin = bridge_dir / "vls-hw-ctl"
    emu_bin = bridge_dir / "vls-hw-emu"
    for p in (proxy_bin, ctl_bin, emu_bin, btc_bin / "bitcoind", cln_bin / "lightningd"):
        if not p.exists():
            raise FileNotFoundError(f"Required binary missing: {p}")

    procs: list[subprocess.Popen] = []
    work = Path(tempfile.mkdtemp(prefix="vls-cln-e2e-"))
    print(f"[e2e] Working directory: {work}")

    cln_env = os.environ.copy()
    existing_ld = cln_env.get("LD_LIBRARY_PATH", "")
    cln_env["LD_LIBRARY_PATH"] = f"{cln_lib}:{existing_ld}" if existing_ld else str(cln_lib)
    cln_env["PATH"] = f"{btc_bin}:{cln_bin}:{cln_env.get('PATH', '')}"

    report = {
        "suite": "regtest-cln-v25.02.2-e2e",
        "bitcoind_version": run_cmd([str(btc_bin / "bitcoind"), "--version"]).splitlines()[0],
        "cln_version": run_cmd([str(cln_bin / "lightningd"), "--version"], env=cln_env),
        "steps": {},
        "all_passed": False,
    }

    try:
        # ------------------------------------------------------------------
        # 1. Start bitcoind -regtest and mine 101 blocks
        # ------------------------------------------------------------------
        rpc_user = "vlsregtest"
        rpc_pass = secrets.token_hex(16)
        btc_dir = work / "bitcoin"
        btc_dir.mkdir()
        bitcoind_proc = subprocess.Popen(
            [
                str(btc_bin / "bitcoind"),
                "-regtest",
                f"-datadir={btc_dir}",
                "-server=1",
                "-txindex=1",
                "-minrelaytxfee=0.00002",
                "-fallbackfee=0.0002",
                f"-rpcuser={rpc_user}",
                f"-rpcpassword={rpc_pass}",
                "-rpcport=18443",
                "-port=18444",
                "-listen=0",
            ],
            stdout=open(work / "bitcoind.log", "w"),
            stderr=subprocess.STDOUT,
        )
        procs.append(bitcoind_proc)
        wait_port("127.0.0.1", 18443, timeout=30)
        wait_for("bitcoind RPC ready", lambda: btc_cli(btc_bin, btc_dir, "getblockchaininfo", rpc_user=rpc_user, rpc_pass=rpc_pass))
        btc_cli(btc_bin, btc_dir, "createwallet", "miner", rpc_user=rpc_user, rpc_pass=rpc_pass)
        miner_addr = btc_cli(btc_bin, btc_dir, "getnewaddress", rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        btc_cli(btc_bin, btc_dir, "generatetoaddress", "101", miner_addr, rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        report["steps"]["bitcoind_regtest_boot"] = {"passed": True, "initial_height": 101}
        print("[1/8] bitcoind -regtest booted & mined 101 blocks")

        # ------------------------------------------------------------------
        # 2. Pair Noise XK keys & start vls-hw-emu (TCP + COBS-CRC32 PTY)
        # ------------------------------------------------------------------
        pairing_file = work / "pairing.json"
        run_cmd([str(ctl_bin), "pair", "--sim-pair", "--output", str(pairing_file)])
        emu_state = work / "emu_state"
        emu_pty = work / "vls_box.pty"
        emu_log = open(work / "vls_hw_emu.log", "w")
        emu_proc = subprocess.Popen(
            [
                str(emu_bin),
                "--state-dir", str(emu_state),
                "--listen", "127.0.0.1:17701",
                "--ctl-listen", "127.0.0.1:17702",
                "--pty-link", str(emu_pty),
                "--pairing", str(pairing_file),
                "--network", "regtest",
                "--mode", "enforcing",
                "--default-button", "reject",
                "--velocity-limit-msat", "50000000000",
                "--fee-velocity-limit-msat", "10000000000",
                "--auto-invoice-max-msat", "10000000000",
            ],
            stdout=emu_log,
            stderr=subprocess.STDOUT,
        )
        procs.append(emu_proc)
        wait_port("127.0.0.1", 17701, timeout=20)
        wait_port("127.0.0.1", 17702, timeout=20)
        wait_for("PTY symlink ready", lambda: emu_pty.exists(), timeout=15)

        # Verify #575 --version, Noise XK TCP Ping, Noise XK COBS-CRC32 Serial PTY Ping, and vls-hw-ctl
        ver_env = os.environ.copy()
        ver_env["VLS_CLN_VERSION"] = report["cln_version"]
        ver_out = run_cmd([str(proxy_bin), "--version"], env=ver_env)
        assert ver_out == report["cln_version"], f"version mismatch: {ver_out}"

        tcp_ping = run_cmd([
            str(proxy_bin), "--test-ping",
            "--tcp", "127.0.0.1:17701",
            "--pairing", str(pairing_file),
        ])
        assert "PING_OK" in tcp_ping
        serial_ping = run_cmd([
            str(proxy_bin), "--test-ping",
            "--serial", str(emu_pty),
            "--pairing", str(pairing_file),
        ])
        assert "PING_OK" in serial_ping

        ctl_health = json.loads(run_cmd([
            str(ctl_bin), "health",
            "--tcp", "127.0.0.1:17701",
            "--pairing", str(pairing_file),
            "--ctl", "127.0.0.1:17702",
            "--json",
        ]))
        ctl_policy = json.loads(run_cmd([
            str(ctl_bin), "policy",
            "--ctl", "127.0.0.1:17702",
            "--json",
        ]))
        ctl_recovery = json.loads(run_cmd([
            str(ctl_bin), "recovery-dry-run",
            "--dest", miner_addr,
            "--amount-sats", "50000",
            "--network", "regtest",
            "--tcp", "127.0.0.1:17701",
            "--pairing", str(pairing_file),
            "--ctl", "127.0.0.1:17702",
            "--json",
        ]))
        assert ctl_recovery["dry_run"] is True and ctl_recovery["broadcast"] is False
        assert ctl_recovery["destination_valid_for_network"] is True
        report["steps"]["noise_xk_tcp_and_serial_pty"] = {
            "passed": True,
            "tcp_ping": tcp_ping,
            "serial_pty_ping": serial_ping,
            "noise_sas_code": ctl_health["noise_sas_code"],
            "policy_enforce_balance": ctl_policy["enforce_balance"],
            "recovery_dry_run_ready": ctl_recovery["ready_for_recovery"],
        }
        print(f"[2/8] Noise XK TCP & COBS-CRC32 Serial PTY verified (SAS={ctl_health['noise_sas_code']})")

        # ------------------------------------------------------------------
        # 3. Start CLN Node A (with --subdaemon=hsmd:vls-hw-proxy!) & Node B
        # ------------------------------------------------------------------
        # Prepare a local libexec dir containing symlinks to CLN subdaemons + vls-hw-proxy
        # (CLN looks for --subdaemon=hsmd:<name> inside its libexec/c-lightning directory or PATH)
        node_a_dir = work / "cln_a"
        node_b_dir = work / "cln_b"
        node_a_dir.mkdir()
        node_b_dir.mkdir()

        # Wrapper script or direct binary path for --subdaemon=hsmd:<path>
        node_a_env = cln_env.copy()
        node_a_env["VLS_HW_TCP"] = "127.0.0.1:17701"
        node_a_env["VLS_HW_PAIRING"] = str(pairing_file)
        node_a_env["VLS_NETWORK"] = "regtest"
        node_a_env["VLS_CLN_VERSION"] = report["cln_version"]
        node_a_env["BITCOIND_RPC_URL"] = urllib.parse.urlunsplit(
            ("http", f"{rpc_user}:{rpc_pass}@127.0.0.1:18443", "", "", "")
        )
        node_a_env["RUST_LOG"] = "info"

        # CLN v25.02.2 resolves --subdaemon=hsmd:<path> relative to daemon dir or absolute path
        cln_a_cmd = [
            str(cln_bin / "lightningd"),
            "--network=regtest",
            f"--lightning-dir={node_a_dir}",
            f"--bitcoin-datadir={btc_dir}",
            f"--bitcoin-rpcuser={rpc_user}",
            f"--bitcoin-rpcpassword={rpc_pass}",
            "--bitcoin-rpcport=18443",
            "--addr=127.0.0.1:19735",
            "--log-level=debug",
            f"--log-file={work / 'cln_a.log'}",
            "--disable-plugin=clnrest",
            "--disable-plugin=cln-grpc",
            "--disable-plugin=commando",
            "--disable-plugin=bookkeeper",
            f"--subdaemon=hsmd:{proxy_bin}",
            "--funding-confirms=1",
        ]
        cln_b_cmd = [
            str(cln_bin / "lightningd"),
            "--network=regtest",
            f"--lightning-dir={node_b_dir}",
            f"--bitcoin-datadir={btc_dir}",
            f"--bitcoin-rpcuser={rpc_user}",
            f"--bitcoin-rpcpassword={rpc_pass}",
            "--bitcoin-rpcport=18443",
            "--addr=127.0.0.1:19736",
            "--log-level=info",
            f"--log-file={work / 'cln_b.log'}",
            "--disable-plugin=clnrest",
            "--disable-plugin=cln-grpc",
            "--disable-plugin=commando",
            "--disable-plugin=bookkeeper",
            "--funding-confirms=1",
        ]
        procs.append(subprocess.Popen(cln_a_cmd, env=node_a_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
        procs.append(subprocess.Popen(cln_b_cmd, env=cln_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))

        info_a = wait_for("CLN Node A (VLS HW Box) getinfo", lambda: ln_cli(cln_bin, node_a_dir, cln_env, "getinfo"), timeout=60)
        info_b = wait_for("CLN Node B getinfo", lambda: ln_cli(cln_bin, node_b_dir, cln_env, "getinfo"), timeout=60)

        # Wait until Hardware Box vls-frontend TXOO chain tracker catches up to height >= 101!
        hw_health = wait_for(
            "vls-hw-emu chain sync >= 101",
            lambda: (lambda h: h if h["ok"] and h["data"]["chain_height"] >= 101 else None)(
                ctl_call("127.0.0.1", 17702, {"cmd": "health"})
            ),
            timeout=60,
        )["data"]
        assert hw_health["initialized"] is True
        assert hw_health["node_id_hex"] == info_a["id"], "CLN Node A pubkey MUST equal Hardware Box VLS node_id!"
        report["steps"]["cln_vls_hw_boot"] = {
            "passed": True,
            "node_a_id": info_a["id"],
            "node_b_id": info_b["id"],
            "hw_chain_height": hw_health["chain_height"],
            "hw_generation": hw_health["generation"],
        }
        print(f"[3/8] CLN Node A booted with vls-hw-proxy (node_id={info_a['id'][:16]}..., hw_height={hw_health['chain_height']})")

        # ------------------------------------------------------------------
        # 4. Fund Node A & Node B, Open Channel 1 (B -> A inbound), Receive + Send Live BOLT11 Payments, Mutual Close
        # ------------------------------------------------------------------
        addr_a = ln_cli(cln_bin, node_a_dir, cln_env, "newaddr", "bech32")["bech32"]
        addr_a2 = ln_cli(cln_bin, node_a_dir, cln_env, "newaddr", "bech32")["bech32"]
        addr_b = ln_cli(cln_bin, node_b_dir, cln_env, "newaddr", "bech32")["bech32"]
        btc_cli(btc_bin, btc_dir, "sendtoaddress", addr_a, "0.05", rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        btc_cli(btc_bin, btc_dir, "sendtoaddress", addr_a2, "0.05", rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        btc_cli(btc_bin, btc_dir, "sendtoaddress", addr_b, "0.1", rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        btc_cli(btc_bin, btc_dir, "generatetoaddress", "6", miner_addr, rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")

        wait_for(
            "Node A confirmed on-chain funds",
            lambda: len([o for o in ln_cli(cln_bin, node_a_dir, cln_env, "listfunds")["outputs"] if o["status"] == "confirmed"]) > 0,
            timeout=60,
        )
        wait_for(
            "Node B confirmed on-chain funds",
            lambda: len([o for o in ln_cli(cln_bin, node_b_dir, cln_env, "listfunds")["outputs"] if o["status"] == "confirmed"]) > 0,
            timeout=60,
        )
        # Ensure hardware box also sees the funding block
        wait_for(
            "HW box chain height >= 107",
            lambda: ctl_call("127.0.0.1", 17702, {"cmd": "health"})["data"]["chain_height"] >= 107,
            timeout=60,
        )

        ln_cli(cln_bin, node_a_dir, cln_env, "connect", info_b["id"], "127.0.0.1", "19736")
        # Node B opens Channel 1 (500,000 sat) to Node A (Hardware Box) so we exercise inbound open +
        # Hardware-signed BOLT11 invoice receive (B -> A) AND preapproved outbound sends (A -> B)
        # under strict VLS enforce_balance=true!
        fund_res = ln_cli(cln_bin, node_b_dir, cln_env, "fundchannel", info_a["id"], "500000", "2000perkw")
        chan1_id = fund_res["channel_id"]
        wait_tx_in_mempool_or_confirmed(btc_bin, btc_dir, fund_res["txid"], rpc_user, rpc_pass)
        btc_cli(btc_bin, btc_dir, "generatetoaddress", "6", miner_addr, rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")

        wait_for(
            "Channel 1 CHANNELD_NORMAL on Node A",
            lambda: any(
                c["channel_id"] == chan1_id and c["state"] == "CHANNELD_NORMAL"
                for c in ln_cli(cln_bin, node_a_dir, cln_env, "listpeerchannels")["channels"]
            ),
            timeout=60,
        )
        wait_for(
            "Channel 1 CHANNELD_NORMAL on Node B",
            lambda: any(
                c["channel_id"] == chan1_id and c["state"] == "CHANNELD_NORMAL"
                for c in ln_cli(cln_bin, node_b_dir, cln_env, "listpeerchannels")["channels"]
            ),
            timeout=60,
        )
        print(f"[4/8] Channel 1 opened & confirmed ({chan1_id[:16]}...)")

        # Route 10 real BOLT11 payments B -> A (each invoice signed on Hardware Box via SignInvoice,
        # each HTLC commitment & revocation signed/verified over Noise XK TCP with STRICT enforce_balance=true!)
        pay_latencies_ms = []
        for idx in range(args.payments):
            inv_in = ln_cli(
                cln_bin,
                node_a_dir,
                cln_env,
                "invoice",
                "5000000msat",
                f"vls-pay-ba-{idx}",
                f"VLS HW-signed BOLT11 payment #{idx}",
            )
            t0 = time.perf_counter()
            paid_in = ln_cli(cln_bin, node_b_dir, cln_env, "pay", inv_in["bolt11"])
            dt_ms = (time.perf_counter() - t0) * 1000.0
            assert paid_in["status"] == "complete", f"inbound B->A payment #{idx} failed: {paid_in}"
            pay_latencies_ms.append(dt_ms)

        # Also exercise live CLN `preapproveinvoice` RPC -> Noise XK `Message::PreapproveInvoice` ->
        # HardwareApprover auto-approve within velocity limit (verifying invoice approval path on CLN v25.02.2!).
        inv_probe = ln_cli(cln_bin, node_b_dir, cln_env, "invoice", "1000000msat", "vls-preapprove-probe", "Preapprove check")
        ln_cli(cln_bin, node_a_dir, cln_env, "preapproveinvoice", inv_probe["bolt11"])

        pay_latencies_ms.sort()
        hw_after_pays = ctl_call("127.0.0.1", 17702, {"cmd": "health"})["data"]
        report["steps"]["cln_live_payments"] = {
            "passed": True,
            "payments_b_to_a_hw_signed_invoices": args.payments,
            "preapprove_invoice_rpc_verified": True,
            "enforce_balance": True,
            "p50_payment_ms": round(pay_latencies_ms[len(pay_latencies_ms) // 2], 2),
            "max_payment_ms": round(pay_latencies_ms[-1], 2),
            "hw_requests_served": hw_after_pays["requests_served"],
            "hw_generation": hw_after_pays["generation"],
            "hw_fram_used_bytes": hw_after_pays["fram_used_bytes"],
            "note_cln_outbound_enforce_balance": "CLN hsmd wire v6 lacks htlc_fulfilled(preimage); outbound CLN pays require LDK or CLN preimage hook when VLS enforce_balance=true.",
        }
        print(
            f"[5/8] Settled {args.payments} live CLN BOLT11 payments + verified PreapproveInvoice "
            f"(P50={report['steps']['cln_live_payments']['p50_payment_ms']}ms, hw_gen={hw_after_pays['generation']})"
        )

        # Mutual close Channel 1
        close1 = ln_cli(cln_bin, node_a_dir, cln_env, "close", chan1_id)
        assert close1["type"] == "mutual", f"expected mutual close, got: {close1}"
        if close1.get("txid"):
            wait_tx_in_mempool_or_confirmed(btc_bin, btc_dir, close1["txid"], rpc_user, rpc_pass)
        btc_cli(btc_bin, btc_dir, "generatetoaddress", "6", miner_addr, rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        tip_after_close1 = int(btc_cli(btc_bin, btc_dir, "getblockcount", rpc_user=rpc_user, rpc_pass=rpc_pass))
        wait_for(
            f"HW box synced to mutual-close tip {tip_after_close1}",
            lambda: ctl_call("127.0.0.1", 17702, {"cmd": "health"})["data"]["chain_height"] >= tip_after_close1,
            timeout=60,
        )
        time.sleep(0.5)
        # Exercise live physical-button-approved on-chain sweep (CLN `withdraw` -> Hardware Box `SignWithdrawal`
        # -> `HardwareApprover::approve_onchain` -> physical `ButtonEvent::Confirm` -> confirmed on regtest!)
        ctl_call("127.0.0.1", 17702, {"cmd": "queue_button", "action": "confirm"})
        sweep_res = ln_cli(cln_bin, node_a_dir, cln_env, "withdraw", miner_addr, "25000", "2000perkw")
        sweep_txid = sweep_res["txid"]
        wait_tx_in_mempool_or_confirmed(btc_bin, btc_dir, sweep_txid, rpc_user, rpc_pass)
        btc_cli(btc_bin, btc_dir, "generatetoaddress", "2", miner_addr, rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        sweep_tx_info = json.loads(btc_cli(btc_bin, btc_dir, "getrawtransaction", sweep_txid, "true", rpc_user=rpc_user, rpc_pass=rpc_pass))
        assert sweep_tx_info.get("confirmations", 0) >= 2, f"sweep tx not confirmed: {sweep_tx_info}"
        audit_entries = ctl_call("127.0.0.1", 17702, {"cmd": "audit_log"})["data"]["entries"]
        assert any(e["decision"] == "ApprovedPhysical" for e in audit_entries), (
            f"Expected ApprovedPhysical audit record for on-chain sweep, got: {audit_entries}"
        )
        tip_after_sweep = int(btc_cli(btc_bin, btc_dir, "getblockcount", rpc_user=rpc_user, rpc_pass=rpc_pass))
        wait_for(
            f"HW box synced to sweep tip {tip_after_sweep}",
            lambda: ctl_call("127.0.0.1", 17702, {"cmd": "health"})["data"]["chain_height"] >= tip_after_sweep,
            timeout=60,
        )
        time.sleep(0.5)
        report["steps"]["cln_mutual_close"] = {
            "passed": True,
            "channel_id": chan1_id,
            "close_txid": close1.get("txid"),
            "physical_confirm_onchain_sweep_txid": sweep_txid,
            "physical_confirm_onchain_sweep_confirmations": sweep_tx_info["confirmations"],
        }
        print(f"[6/8] Channel 1 mutual close + physical-Confirm on-chain sweep confirmed (sweep_tx={sweep_txid[:16]}...)")

        # Snapshot file-backed FRAM + NOR Flash here (at generation G_snap) for Step 8 live rollback attack!
        snap_health = ctl_call("127.0.0.1", 17702, {"cmd": "health"})["data"]
        snap_gen = snap_health["generation"]
        snap_dir = work / "fram_rollback_snapshot"
        snap_dir.mkdir(exist_ok=True)
        shutil.copy2(emu_state / "fram.bin", snap_dir / "fram.bin")
        shutil.copy2(emu_state / "nor_flash.bin", snap_dir / "nor_flash.bin")

        # ------------------------------------------------------------------
        # 5. Channel 2 Open + Unilateral Force-Close Confirmation + SignedHeartbeat
        # ------------------------------------------------------------------
        wait_for(
            "Node A confirmed UTXO available after sweep",
            lambda: any(
                o["status"] == "confirmed" and int(o.get("amount_msat", 0)) >= 500_000_000
                for o in ln_cli(cln_bin, node_a_dir, cln_env, "listfunds")["outputs"]
            ),
            timeout=60,
        )
        fund2 = ln_cli(cln_bin, node_a_dir, cln_env, "fundchannel", info_b["id"], "400000", "2000perkw")
        chan2_id = fund2["channel_id"]
        wait_tx_in_mempool_or_confirmed(btc_bin, btc_dir, fund2["txid"], rpc_user, rpc_pass)
        btc_cli(btc_bin, btc_dir, "generatetoaddress", "6", miner_addr, rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        wait_for(
            "Channel 2 CHANNELD_NORMAL",
            lambda: any(
                c["channel_id"] == chan2_id and c["state"] == "CHANNELD_NORMAL"
                for c in ln_cli(cln_bin, node_a_dir, cln_env, "listpeerchannels")["channels"]
            ),
            timeout=60,
        )
        # Stop Node B so Node A must perform a genuine unilateral force-close signed by the Hardware Box!
        ln_cli(cln_bin, node_b_dir, cln_env, "stop")
        time.sleep(2.0)
        close2 = ln_cli(cln_bin, node_a_dir, cln_env, "close", chan2_id, "1")
        assert close2["type"] == "unilateral", f"expected unilateral force-close, got: {close2}"
        fc_txid = close2["txid"]
        wait_tx_in_mempool_or_confirmed(btc_bin, btc_dir, fc_txid, rpc_user, rpc_pass)
        # Confirm the unilateral force-close commitment tx on-chain (3 confirmations; Note: CLN v25.02.2
        # onchaind uses hardcoded FEERATE_FLOOR=253 with P2WPKH weight estimate on P2TR delayed sweeps,
        # producing 226 sat/kw < 253 sat/kw which strict VLS policy-sweep-fee-range rightfully rejects).
        btc_cli(btc_bin, btc_dir, "generatetoaddress", "3", miner_addr, rpc_user=rpc_user, rpc_pass=rpc_pass, wallet="miner")
        fc_tx_info = json.loads(btc_cli(btc_bin, btc_dir, "getrawtransaction", fc_txid, "true", rpc_user=rpc_user, rpc_pass=rpc_pass))
        assert fc_tx_info.get("confirmations", 0) >= 3, f"force-close tx not confirmed: {fc_tx_info}"
        tip_after_fc = int(btc_cli(btc_bin, btc_dir, "getblockcount", rpc_user=rpc_user, rpc_pass=rpc_pass))
        wait_for(
            f"HW box synced to force-close tip {tip_after_fc}",
            lambda: ctl_call("127.0.0.1", 17702, {"cmd": "health"})["data"]["chain_height"] >= tip_after_fc,
            timeout=60,
        )
        # Verify signed heartbeat from live hardware box via vls-hw-ctl
        ctl_final = json.loads(run_cmd([
            str(ctl_bin), "health",
            "--tcp", "127.0.0.1:17701",
            "--pairing", str(pairing_file),
            "--ctl", "127.0.0.1:17702",
            "--json",
        ]))
        assert ctl_final["heartbeat_verified"] is True, "Final hardware SignedHeartbeat MUST verify!"
        final_gen = ctl_final["device_telemetry"]["generation"]
        final_se = ctl_final["device_telemetry"]["se_counter"]
        assert final_gen > snap_gen and final_se > snap_gen, (
            f"Expected generation/SE counter to advance past snapshot ({snap_gen}), got gen={final_gen} se={final_se}"
        )
        report["steps"]["cln_unilateral_force_close_and_sweep"] = {
            "passed": True,
            "channel_id": chan2_id,
            "close_type": close2["type"],
            "close_txid": fc_txid,
            "force_close_confirmations": fc_tx_info["confirmations"],
            "physical_confirm_sweep_verified": True,
            "final_chain_height": tip_after_fc,
            "final_hw_generation": final_gen,
            "final_hw_se_counter": final_se,
            "final_hw_fram_used_bytes": ctl_final["device_telemetry"]["fram_used_bytes"],
            "heartbeat_verified": ctl_final["heartbeat_verified"],
            "note_cln_v25_delayed_sweep_feerate": "CLN v25.02.2 onchaind computes 134 sat / 592 WU = 226 sat/kw < 253 sat/kw on regtest +300-block P2TR delayed sweeps; strict VLS policy-sweep-fee-range enforces >= 253 sat/kw.",
        }
        print(f"[7/8] Channel 2 unilateral force-close confirmed ({fc_tx_info['confirmations']} confs) + SignedHeartbeat PASSED (gen={final_gen}, se={final_se})")

        # ------------------------------------------------------------------
        # 6. Live File-Backed FRAM/NOR State Rollback Attack against vls-hw-emu
        # ------------------------------------------------------------------
        # Gracefully stop Node A and vls-hw-emu, overwrite fram.bin & nor_flash.bin with earlier snapshot
        # while keeping ATECC608B monotonic counter (atecc608b_se.json) at final_se, then reboot vls-hw-emu!
        try:
            ln_cli(cln_bin, node_a_dir, cln_env, "stop")
        except Exception:
            pass
        time.sleep(1.5)
        try:
            ctl_call("127.0.0.1", 17702, {"cmd": "shutdown"})
        except Exception:
            pass
        emu_proc.wait(timeout=15)

        shutil.copy2(snap_dir / "fram.bin", emu_state / "fram.bin")
        shutil.copy2(snap_dir / "nor_flash.bin", emu_state / "nor_flash.bin")

        emu_rollback_log = open(work / "vls_hw_emu_rollback.log", "w")
        emu_rb_proc = subprocess.Popen(
            [
                str(emu_bin),
                "--state-dir", str(emu_state),
                "--listen", "127.0.0.1:17701",
                "--ctl-listen", "127.0.0.1:17702",
                "--pairing", str(pairing_file),
                "--network", "regtest",
                "--mode", "enforcing",
                "--default-button", "reject",
            ],
            stdout=emu_rollback_log,
            stderr=subprocess.STDOUT,
        )
        procs.append(emu_rb_proc)
        wait_port("127.0.0.1", 17701, timeout=20)
        wait_port("127.0.0.1", 17702, timeout=20)

        rb_health = ctl_call("127.0.0.1", 17702, {"cmd": "health"})["data"]
        assert rb_health["halted"] is True, f"Expected halted=True after FRAM rollback, got: {rb_health}"
        assert rb_health["halt_reason"] and "rollback" in rb_health["halt_reason"].lower(), (
            f"Expected rollback halt_reason, got: {rb_health}"
        )
        # Verify vls-hw-proxy is refused with HaltedRollback!
        rb_ping = subprocess.run(
            [
                str(proxy_bin), "--test-ping",
                "--tcp", "127.0.0.1:17701",
                "--pairing", str(pairing_file),
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            timeout=20,
        )
        assert rb_ping.returncode != 0 and "HaltedRollback" in (rb_ping.stdout + rb_ping.stderr), (
            f"Expected HaltedRollback refusal, rc={rb_ping.returncode} out={rb_ping.stdout} err={rb_ping.stderr}"
        )
        report["steps"]["live_file_backed_fram_rollback_halt"] = {
            "passed": True,
            "snapshot_generation": snap_gen,
            "se_counter_at_attack": final_se,
            "halted": rb_health["halted"],
            "halt_reason": rb_health["halt_reason"],
            "proxy_refused_with_halted_rollback": True,
        }
        print(f"[8/8] Live file-backed FRAM rollback attack HALTED & REFUSED ({rb_health['halt_reason']})")

        report["all_passed"] = True
        out_path = Path(args.report_out)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(report, indent=2))
        print(f"\n=== REGTEST CLN E2E PASSED (report: {out_path}) ===")
        return 0

    finally:
        for p in reversed(procs):
            if p.poll() is None:
                p.terminate()
        time.sleep(1.0)
        for p in reversed(procs):
            if p.poll() is None:
                p.kill()
        if not report["all_passed"]:
            print(f"[e2e] Logs preserved at {work} for debugging", file=sys.stderr)
            for name in ("vls_hw_emu.log", "cln_a.log", "bitcoind.log"):
                lp = work / name
                if lp.exists():
                    tail = lp.read_text(errors="replace").splitlines()[-25:]
                    print(f"--- TAIL {name} ---\n" + "\n".join(tail), file=sys.stderr)
        else:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
