import copy
import importlib.util
import unittest
from pathlib import Path


def load(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


live = load("validate-live-evidence")
sbom = load("check-lockfile-sbom")


def record():
    idle = {"duration_s": 60, "manager_supervisor_mib": 0, "mod_wakeups": 0,
            "queue_start": 0, "queue_end": 0, "queue_peak": 0}
    stock = {"event_latency_ms": [4.0] * 30, "full_strip_flashes": 0,
             "flash_observed_events": 30, "idle_runs": [dict(idle) for _ in range(3)]}
    modified = copy.deepcopy(stock)
    for run in modified["idle_runs"]:
        run["manager_supervisor_mib"] = 20
    return {"schema_version": 1, "evidence_kind": "synthetic", "source_revision": "a" * 40,
            "browser": {"version": "fixture", "machine": "AMD64", "codeview_guid": "b" * 32,
                        "codeview_age": 1, "file_size": 123, "sha256": "c" * 64,
                        "mapped_backing_file_sha256": "c" * 64, "mapped_image_attestation": "synthetic fixture", "adapter_version": "fixture",
                        "adapter_sha256": "d" * 64, "adapter_trust_evidence": "synthetic fixture"},
            "environment": {k: "synthetic" for k in ("os_build", "hardware", "display", "power_mode", "fixture", "warmup", "method")},
            "stock": stock, "modified": modified, "modified_broker_ms": [0.5] * 30,
            "regressions": {c: ["pass"] * 3 for c in live.CASES}}


class LiveEvidenceTests(unittest.TestCase):
    def test_synthetic_never_authorizes(self):
        result = live.validate(record())
        self.assertTrue(result["all_recorded_gates_pass"])
        self.assertFalse(result["activation_authorized"])
        with self.assertRaises(ValueError):
            live.validate(record(), require_live=True)

    def test_nearest_rank(self):
        self.assertEqual(live.summarize(list(range(1, 31)), "test"),
                         {"n": 30, "median": 15.5, "p95": 29, "max": 30})

    def test_budget_and_regression_failures(self):
        r = record()
        r["modified_broker_ms"] = [1.0] * 30
        r["modified"]["full_strip_flashes"] = 1
        r["modified"]["idle_runs"][0].update(mod_wakeups=1, manager_supervisor_mib=50,
                                               queue_end=1, queue_peak=1)
        r["regressions"]["crash_recovery"][0] = "not-run"
        result = live.validate(r)
        self.assertFalse(result["all_recorded_gates_pass"])
        self.assertEqual(sum(not passed for passed in result["gates"].values()), 6)

    def test_invalid_measurements_and_identity(self):
        for mutate in (
            lambda r: r["modified_broker_ms"].__setitem__(0, float("nan")),
            lambda r: r["modified_broker_ms"].__setitem__(0, True),
            lambda r: r["modified_broker_ms"].pop(),
            lambda r: r["browser"].__setitem__("mapped_backing_file_sha256", "e" * 64),
            lambda r: r["modified"]["idle_runs"][0].__setitem__("duration_s", 61),
            lambda r: r["regressions"].pop("unknown_build"),
        ):
            with self.subTest(mutate=mutate):
                r = record()
                mutate(r)
                with self.assertRaises(ValueError):
                    live.validate(r)


class SbomTests(unittest.TestCase):
    def test_missing_extra_and_format_rejected(self):
        lock = {"package": [{"name": "fixture", "version": "1.0.0", "source": "registry+example"}]}
        bom = {"bomFormat": "CycloneDX", "specVersion": "1.7", "components": [
            {"name": "fixture", "version": "1.0.0", "purl": "pkg:cargo/fixture@1.0.0"}]}
        sbom.validate(lock, bom)
        for mutation in (
            lambda b: b["components"].clear(),
            lambda b: b["components"][0].__setitem__("version", "2.0.0"),
            lambda b: b.__setitem__("bomFormat", "other"),
        ):
            b = copy.deepcopy(bom)
            mutation(b)
            with self.assertRaises(ValueError):
                sbom.validate(lock, b)


if __name__ == "__main__":
    unittest.main()
