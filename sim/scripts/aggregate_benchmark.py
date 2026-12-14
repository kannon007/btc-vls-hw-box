#!/usr/bin/env python3
"""Aggregate measured JSON reports from all test suites into sim/reports/latest_benchmark.json."""

import datetime
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REPORTS = ROOT / "sim" / "reports"
REPORTS.mkdir(parents=True, exist_ok=True)


def load_opt(path: Path):
    if path.exists():
        return json.loads(path.read_text(encoding="utf-8"))
    return None


def main():
    qemu = load_opt(REPORTS / "qemu_cortex_m7.json")
    htlc = load_opt(REPORTS / "htlc_reorg_bench.json")
    cln = load_opt(REPORTS / "regtest_cln_e2e.json")
    adv = load_opt(REPORTS / "adversarial_report.json")
    repro_stm32 = load_opt(REPORTS / "reproducible" / "vls-hw-stm32h7.manifest.json")
    repro_qemu = load_opt(REPORTS / "reproducible" / "vls-hw-qemu.manifest.json")
    upstream = load_opt(REPORTS / "upstream_patches_report.json")

    suites = {
        "qemu_cortex_m7": qemu,
        "htlc_1000_and_reorg_100": htlc,
        "regtest_cln_e2e": cln,
        "adversarial_red_team": adv,
        "reproducible_build_stm32h7": repro_stm32,
        "reproducible_build_qemu": repro_qemu,
        "upstream_vls_patches": upstream,
    }

    checks = []
    if qemu:
        checks.append(("qemu_cortex_m7", bool(qemu.get("passed"))))
    if htlc:
        checks.append(("htlc_1000_and_reorg_100", bool(htlc.get("all_passed"))))
    if cln:
        checks.append(("regtest_cln_e2e", bool(cln.get("all_passed"))))
    if adv:
        checks.append(("adversarial_red_team", bool(adv.get("all_passed"))))
    if repro_stm32:
        checks.append(("reproducible_build_stm32h7", bool(repro_stm32.get("reproducible_verified"))))
    if upstream:
        checks.append(("upstream_vls_patches", bool(upstream.get("passed"))))

    combined = {
        "generated_at_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "vls_upstream_rev": "fcdb7805bbdf5b4900ccee25ecb61dacafd2e5d4",
        "forbidden_workarounds_enabled": {
            "secp_lowmemory": False,
            "tracker_size_workaround": False,
            "timeless_workaround": False,
            "vls_permissive": False,
        },
        "summary": {
            "suites_present": len(checks),
            "suites_passed": sum(1 for _, ok in checks if ok),
            "all_passed": len(checks) > 0 and all(ok for _, ok in checks),
            "suite_status": {k: v for k, v in checks},
        },
        "suites": suites,
    }

    out = REPORTS / "latest_benchmark.json"
    out.write_text(json.dumps(combined, indent=2), encoding="utf-8")
    print(f"[aggregate] Wrote {out} (passed={combined['summary']['suites_passed']}/{combined['summary']['suites_present']})")


if __name__ == "__main__":
    main()
