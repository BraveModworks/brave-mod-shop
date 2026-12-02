"""Summarize a stock/mod evidence record without authorizing activation."""

import argparse
import json
import math
import re
import statistics
from pathlib import Path

CASES = (
    "native_grouping", "drag_reorder", "unstack", "rapid_switching",
    "window_controls", "focus_keyboard_accessibility", "dpi_overflow",
    "pinned_split_multi_window", "unknown_build", "modified_build",
    "invalid_metadata", "expired_metadata", "revoked_metadata", "startup_failure",
    "crash_recovery", "safe_mode", "clean_stop_restore", "profile_preservation",
)
HEX40 = re.compile(r"[0-9a-fA-F]{40}\Z")
HEX64 = re.compile(r"[0-9a-fA-F]{64}\Z")
HEX32 = re.compile(r"[0-9a-fA-F]{32}\Z")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def number(value, label, *, integral=False):
    require(type(value) in (int, float) and math.isfinite(value) and value >= 0,
            f"Invalid nonnegative number: {label}")
    if integral:
        require(type(value) is int, f"Expected integer: {label}")
    return value


def text(value, label):
    require(isinstance(value, str) and 0 < len(value.strip()) <= 512,
            f"Missing or invalid text: {label}")


def hex_value(value, pattern, label):
    require(isinstance(value, str) and pattern.fullmatch(value), f"Invalid {label}")


def summarize(values, label, *, minimum=30):
    require(isinstance(values, list) and minimum <= len(values) <= 100_000,
            f"{label}: expected {minimum} to 100000 samples")
    data = sorted(number(v, label) for v in values)
    return {"n": len(data), "median": statistics.median(data),
            "p95": data[math.ceil(0.95 * len(data)) - 1], "max": data[-1]}


def summarize_mode(mode, label):
    latency = summarize(mode["event_latency_ms"], label + " event latency")
    flashes = number(mode["full_strip_flashes"], label + " flashes", integral=True)
    events = number(mode["flash_observed_events"], label + " observed events", integral=True)
    require(events >= 30 and flashes <= events, f"{label}: invalid flash observation counts")
    idle = mode["idle_runs"]
    require(isinstance(idle, list) and 3 <= len(idle) <= 1000, f"{label}: need at least 3 idle runs")
    durations, memories, wakeups, queues = [], [], [], []
    for i, run in enumerate(idle):
        name = f"{label} idle run {i}"
        duration = number(run["duration_s"], name + " duration")
        require(duration > 0, name + ": zero duration")
        durations.append(duration)
        memories.append(number(run["manager_supervisor_mib"], name + " memory"))
        wakeups.append(number(run["mod_wakeups"], name + " wakeups", integral=True))
        start = number(run["queue_start"], name + " queue start", integral=True)
        end = number(run["queue_end"], name + " queue end", integral=True)
        peak = number(run["queue_peak"], name + " queue peak", integral=True)
        require(peak >= max(start, end), name + ": inconsistent queue peak")
        queues.append((start, end, peak))
    require(len(set(durations)) == 1, label + ": idle durations must match")
    return {"latency_ms": latency, "flashes": flashes, "observed_events": events,
            "idle_duration_s": durations[0], "idle_count": len(idle),
            "idle_memory_mib": summarize(memories, label + " memory", minimum=3),
            "idle_mod_wakeups": sum(wakeups), "queue_peak": max(q[2] for q in queues),
            "queue_growth_observed": any(end > start for start, end, _ in queues)}


def validate(record, *, require_live=False):
    require(type(record["schema_version"]) is int and record["schema_version"] == 1, "Unsupported schema")
    kind = record["evidence_kind"]
    require(kind in ("live", "synthetic"), "Unknown evidence kind")
    require(not require_live or kind == "live", "Synthetic evidence is not live qualification")
    hex_value(record["source_revision"], HEX40, "source revision")
    browser = record["browser"]
    text(browser["version"], "browser version")
    require(browser["machine"] == "AMD64", "Expected Windows x64 identity")
    hex_value(browser["codeview_guid"], HEX32, "CodeView GUID")
    require(number(browser["codeview_age"], "CodeView age", integral=True) > 0, "Invalid CodeView age")
    require(number(browser["file_size"], "browser size", integral=True) > 0, "Invalid browser size")
    hex_value(browser["sha256"], HEX64, "browser hash")
    hex_value(browser["mapped_backing_file_sha256"], HEX64, "mapped backing file hash")
    require(browser["sha256"].lower() == browser["mapped_backing_file_sha256"].lower(), "Mapped backing file identity mismatch")
    text(browser["mapped_image_attestation"], "mapped image attestation reference")
    text(browser["adapter_version"], "adapter version")
    hex_value(browser["adapter_sha256"], HEX64, "adapter hash")
    text(browser["adapter_trust_evidence"], "adapter trust evidence reference")
    env = record["environment"]
    for field in ("os_build", "hardware", "display", "power_mode", "fixture", "warmup", "method"):
        text(env[field], field)
    stock = summarize_mode(record["stock"], "stock")
    modified = summarize_mode(record["modified"], "modified")
    require(stock["latency_ms"]["n"] == modified["latency_ms"]["n"], "Event sample counts differ")
    require(stock["observed_events"] == modified["observed_events"], "Flash observation counts differ")
    require(stock["idle_duration_s"] == modified["idle_duration_s"] and
            stock["idle_count"] == modified["idle_count"], "Idle observations differ")
    broker = summarize(record["modified_broker_ms"], "modified broker")
    require(broker["n"] == modified["latency_ms"]["n"], "Broker and event sample counts differ")
    incremental = modified["idle_memory_mib"]["max"] - stock["idle_memory_mib"]["max"]
    gates = {
        "broker_p95_below_1_ms": broker["p95"] < 1,
        "no_full_strip_flash": modified["flashes"] == 0,
        "no_idle_mod_wakeup": modified["idle_mod_wakeups"] == 0,
        "no_queue_growth_observed": not modified["queue_growth_observed"],
        "incremental_idle_memory_below_50_mib": incremental < 50,
    }
    cases = record["regressions"]
    require(set(cases) == set(CASES), "Missing or unexpected regression case")
    for name in CASES:
        runs = cases[name]
        require(isinstance(runs, list) and 3 <= len(runs) <= 1000, f"{name}: need at least 3 results")
        require(all(r in ("pass", "fail", "not-run") for r in runs), f"{name}: invalid result")
        gates["regression:" + name] = all(r == "pass" for r in runs)
    return {"evidence_kind": kind, "stock": stock, "modified": modified,
            "broker_ms": broker, "incremental_idle_peak_mib": incremental,
            "gates": gates, "all_recorded_gates_pass": all(gates.values()),
            "activation_authorized": False,
            "note": "Recorded checks only; actual measurements, mapped identity, bounded queues, and independent review still require verification."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("record", type=Path)
    parser.add_argument("--require-live", action="store_true")
    args = parser.parse_args()
    try:
        require(args.record.stat().st_size <= 32 * 1024 * 1024, "Evidence file too large")
        report = validate(json.loads(args.record.read_text(encoding="utf-8-sig")), require_live=args.require_live)
    except (OSError, ValueError, KeyError, TypeError, OverflowError) as exc:
        parser.exit(2, f"Invalid evidence: {exc}\n")
    print(json.dumps(report, indent=2, allow_nan=False))
    return 0 if report["all_recorded_gates_pass"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
