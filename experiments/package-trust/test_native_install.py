"""Cross-process offline install acceptance with real SDK bundles and TUF signatures."""
import copy
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from catalog_reference import CatalogRefusal, build_index, canonical, parse_index, sha
from native_package_fixture import pack_reviewed, publish_reviewed
from test_catalog_reference import CatalogRepository
from test_trust_reference import hashed_target

ROOT = Path(__file__).resolve().parents[2]
PROBE = os.environ.get("BMS_NATIVE_TUF_PROBE")
SDK = os.environ.get("BMS_SDK_INSPECTOR")


@unittest.skipUnless(PROBE and SDK, "requires native verifier and SDK")
class NativeInstallTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="bms-native-install-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.store = self.root / "store"
        self.store.mkdir()
        self.repo = CatalogRepository()
        self.entry, self.package = self.fixture("1.0.0")
        self.id = self.entry["preview"]["manifest"]["id"]
        self.state = self.store / "packages" / "state.json"
        self.objects = self.store / "packages" / "objects"
        self.assertEqual(self.invoke(mode="store-init")["entries"], [])

    def fixture(self, version, *, label="original", chooser=False):
        example = "file-chooser" if chooser else "compact-layout"
        source = self.root / f"source-{example}-{version}-{label}"
        shutil.copytree(ROOT / "sdk" / "examples" / example, source)
        manifest = source / "manifest.json"
        value = json.loads(manifest.read_text(encoding="utf-8"))
        value["version"] = version
        if label != "original":
            value["name"] = "Different reviewed layout"
        manifest.write_text(json.dumps(value), encoding="utf-8")
        output = self.root / f"{example}-{version}-{label}.bmsdev"
        return pack_reviewed(SDK, source, output, "BMSDEV02" if chooser else "BMSDEV01")

    def publish(self, revision=1, *, entry=None, package=None, revoked=()):
        self.selection = publish_reviewed(
            self.repo, self.entry if entry is None else entry,
            self.package if package is None else package,
            revision, revoked=revoked)
        self.selection["confirmed"] = True

    def invoke(self, operation=None, *, mode="store-open", success=True, pin=None):
        operation = operation or {"operation": "status"}
        reads_mirror = operation["operation"] == "install" or operation.get("refresh", False)
        files = self.repo.fetcher.files if reads_mirror else {}
        fixture = {
            "root_hex": (self.repo.pinned_root if pin is None else pin).hex(),
            "files": {k: v.hex() for k, v in files.items()},
            "store_operation": operation,
        }
        result = subprocess.run([PROBE, mode, str(self.store)],
                                input=json.dumps(fixture).encode(),
                                capture_output=True, timeout=45)
        if not success:
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(result.stdout, b"")
            return None
        self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
        report = json.loads(result.stdout)
        self.assertFalse(report["activationAuthorized"])
        self.assertFalse((self.store / "trust" / "refresh.pending").exists())
        return report

    def install(self, *, success=True, request=None):
        return self.invoke(
            {"operation": "install", "selection": self.selection if request is None else request},
            success=success)

    def remove(self):
        return self.invoke({"operation": "remove", "id": self.id})

    def remove_exact(self, package, *, confirmed=True, success=True):
        return self.invoke({
            "operation": "removeExact",
            "selection": {
                "id": self.id, "packageSha256": sha(package), "confirmed": confirmed,
            },
        }, success=success)

    def assert_package(self, status, package, version, *, revoked=False):
        self.assertEqual(status["entries"], [{
            "id": self.id, "version": version, "sha256": sha(package),
            "bytes": len(package), "knownRevoked": revoked,
        }])
        self.assertEqual((self.objects / f"{sha(package)}.bmsdev").read_bytes(), package)

    def test_requires_exact_consent_and_persists_disabled_bytes(self):
        self.publish()
        initial = self.state.read_bytes()
        for changes in ({"confirmed": False}, {"installedFloor": None}):
            request = dict(self.selection, **changes)
            self.install(success=False, request=request)
            self.assertEqual(self.state.read_bytes(), initial)
            self.assertEqual(list(self.objects.iterdir()), [])
        first = self.install()
        self.assert_package(first, self.package, "1.0.0")
        second = self.install()
        self.assertEqual(first["packageStoreRevision"], second["packageStoreRevision"])
        self.assertGreater(second["trustCacheRevision"], first["trustCacheRevision"])
        self.assert_package(self.invoke(), self.package, "1.0.0")

    def test_reviewed_discovery_install_and_update_share_the_native_store(self):
        self.publish()
        sync = self.invoke({"operation": "catalog", "refresh": True})
        snapshot = sync["view"]["snapshot"]
        [entry] = snapshot["entries"]
        self.assertEqual(entry["id"], self.id)
        self.assertEqual(snapshot["indexSha256"], self.selection["indexSha256"])
        self.assertEqual(entry["packageSha256"], self.selection["packageSha256"])
        self.assertEqual(sync["updates"], [])
        self.assert_package(self.install(), self.package, "1.0.0")

        offline = self.invoke({"operation": "catalog", "refresh": False})
        self.assertEqual(offline["view"]["status"]["kind"], "fresh")
        self.assertEqual(offline["updates"], [])
        newer_entry, newer = self.fixture("2.0.0")
        self.publish(2, entry=newer_entry, package=newer)
        report = self.invoke({"operation": "catalog", "refresh": True,
                              "braveBuild": "158.1.100.59"})
        [update] = report["updates"]
        self.assertEqual(update["installedVersion"], "1.0.0")
        self.assertEqual(update["catalogVersion"], "2.0.0")
        self.assertEqual(update["finding"], {
            "kind": "needs-decision", "detectedBraveBuild": "158.1.100.59",
            "newCapabilities": ["settings.local", "ui.layout.tabs"],
        })
        self.assert_package(self.install(), newer, "2.0.0")

    def test_chooser_reviewed_install_update_and_sticky_revocation(self):
        self.entry, self.package = self.fixture("1.0.0", chooser=True)
        self.id = self.entry["preview"]["manifest"]["id"]
        self.publish()
        report = self.invoke({"operation": "catalog", "refresh": True})
        [entry] = report["view"]["snapshot"]["entries"]
        self.assertEqual(entry["id"], self.id)
        self.assertEqual(entry["packageSha256"], sha(self.package))
        self.install(success=False, request=dict(self.selection, confirmed=False))
        self.assertEqual(list(self.objects.iterdir()), [])
        self.assert_package(self.install(), self.package, "1.0.0")
        stored = self.objects / f"{sha(self.package)}.bmsdev"
        policy = json.loads(subprocess.check_output(
            [SDK, "chooser-policy", str(stored)], timeout=15))
        self.assertFalse(policy["activation_authorized"])
        self.assertEqual(policy["sha256"], sha(self.package))
        self.assertEqual(policy["policy"]["maxRecentSuggestions"], 24)

        newer_entry, newer = self.fixture("2.0.0", chooser=True)
        self.publish(2, entry=newer_entry, package=newer)
        [update] = self.invoke({"operation": "catalog", "refresh": True})["updates"]
        self.assertEqual(update["finding"]["kind"], "needs-decision")
        self.assertEqual(update["finding"]["newCapabilities"], ["ui.file-chooser"])
        self.assert_package(self.install(), newer, "2.0.0")
        self.publish(3, entry=newer_entry, package=newer, revoked=(sha(newer),))
        self.install(success=False)
        self.assert_package(self.invoke(), newer, "2.0.0", revoked=True)
        self.assertEqual(self.remove()["entries"], [])
        self.publish(4, entry=newer_entry, package=newer)
        self.install(success=False)
        self.assertEqual(self.invoke()["entries"], [])

    def test_chooser_cannot_install_with_tab_review(self):
        self.entry, self.package = self.fixture("1.0.0", chooser=True)
        self.entry["review"]["kind"] = "synthetic-catalog-review"
        self.publish()
        initial = self.state.read_bytes()
        self.install(success=False)
        self.assertEqual(self.state.read_bytes(), initial)
        self.assertEqual(list(self.objects.iterdir()), [])

    def test_exact_tab_group_catalog_install_and_revocation(self):
        source = Path(__file__).with_name("fixtures") / "tab-groups"
        self.entry, self.package = pack_reviewed(
            SDK, source, self.root / "tab-groups.bmsdev", "BMSDEV01")
        self.id = self.entry["preview"]["manifest"]["id"]
        self.assertEqual(parse_index(build_index(1, [self.entry]))["entries"], [self.entry])

        missing_groups = copy.deepcopy(self.entry)
        preview = missing_groups["preview"]
        preview["manifest"]["capabilities"].remove("ui.tab-groups")
        missing_groups["review"].update(
            approvedCapabilities=sorted(preview["manifest"]["capabilities"]),
            previewSha256=sha(canonical(preview)))
        with self.assertRaises(CatalogRefusal):
            build_index(1, [missing_groups])
        self.publish(entry=missing_groups)
        self.install(success=False)
        self.assertEqual(list(self.objects.iterdir()), [])

        self.publish(2)
        report = self.invoke({"operation": "catalog", "refresh": True})
        [entry] = report["view"]["snapshot"]["entries"]
        self.assertEqual(entry["id"], self.id)
        self.assertEqual(entry["review"]["approvedCapabilities"],
                         ["ui.layout.rows", "ui.layout.tabs", "ui.tab-groups"])
        self.assert_package(self.install(), self.package, "1.0.0")
        self.assert_package(self.invoke(), self.package, "1.0.0")

        self.publish(3, revoked=(sha(self.package),))
        self.install(success=False)
        self.assert_package(self.invoke(), self.package, "1.0.0", revoked=True)

    def test_upgrade_remove_and_persist_floor_across_restarts(self):
        self.publish()
        self.install()
        newer_entry, newer = self.fixture("2.0.0")
        self.publish(2, entry=newer_entry, package=newer)
        self.assert_package(self.install(), newer, "2.0.0")
        self.assertEqual(self.remove()["entries"], [])
        floor_state = self.state.read_bytes()
        self.publish(3)
        self.install(success=False)
        self.assertEqual(self.state.read_bytes(), floor_state)
        replacement_entry, replacement = self.fixture("2.0.0", label="changed")
        self.publish(4, entry=replacement_entry, package=replacement)
        self.install(success=False)
        self.assertEqual(self.state.read_bytes(), floor_state)
        self.publish(5, entry=newer_entry, package=newer)
        self.assert_package(self.install(), newer, "2.0.0")
        self.assertTrue((self.objects / f"{sha(self.package)}.bmsdev").is_file())

    def test_explicit_migration_preserves_install_floor_and_trust(self):
        newer_entry, newer = self.fixture("2.0.0")
        self.publish(entry=newer_entry, package=newer)
        self.install()
        before = self.remove()

        state = json.loads(self.state.read_bytes())["state"]
        del state["overrides"]
        floors = state.pop("floors")

        def write_legacy(version):
            state["schema_version"] = version
            encoded_state = json.dumps(state, separators=(",", ":")).encode()
            snapshot = json.dumps({"state": state, "sha256": sha(encoded_state)}).encode()
            self.state.write_bytes(snapshot)
            return snapshot

        legacy = write_legacy(1)
        self.invoke(mode="store-migrate", success=False)
        self.assertEqual(self.state.read_bytes(), legacy)

        state["floors"] = floors
        legacy = write_legacy(2)
        self.invoke(success=False)
        self.invoke(mode="store-migrate", pin=CatalogRepository().pinned_root, success=False)
        self.assertEqual(self.state.read_bytes(), legacy)

        migrated = self.invoke(mode="store-migrate")
        self.assertEqual(migrated["packageStoreRevision"], before["packageStoreRevision"] + 1)
        self.assertEqual(migrated["trustCacheRevision"], before["trustCacheRevision"])
        self.assertEqual(migrated["entries"], [])
        self.assertEqual(self.invoke(), migrated)
        self.publish(2)
        self.install(success=False)
        self.assertEqual(self.invoke()["entries"], [])

    def test_failed_install_preserves_sticky_revocation_of_cached_package(self):
        self.publish()
        self.install()
        old = self.state.read_bytes()
        self.publish(2, revoked=(sha(self.package),))
        self.install(success=False)
        self.assertEqual(self.state.read_bytes(), old)
        self.assert_package(self.invoke(), self.package, "1.0.0", revoked=True)
        self.publish(3)
        self.install(success=False)
        self.assert_package(self.invoke(), self.package, "1.0.0", revoked=True)
        self.remove()
        self.publish(4)
        self.install(success=False)
        self.assertEqual(self.invoke()["entries"], [])

    def test_removal_requires_consent_for_the_current_digest(self):
        self.publish()
        self.install()
        newer_entry, newer = self.fixture("2.0.0")
        self.publish(2, entry=newer_entry, package=newer)
        self.install()
        old = self.state.read_bytes()
        self.remove_exact(self.package, success=False)
        self.remove_exact(newer, confirmed=False, success=False)
        self.assertEqual(self.state.read_bytes(), old)
        self.assert_package(self.invoke(), newer, "2.0.0")

        self.publish(3, entry=newer_entry, package=newer, revoked=(sha(newer),))
        self.install(success=False)
        self.assert_package(self.invoke(), newer, "2.0.0", revoked=True)
        removed = self.remove_exact(newer)
        self.assertEqual(removed["entries"], [])
        self.assertEqual((self.objects / f"{sha(newer)}.bmsdev").read_bytes(), newer)
        self.publish(4)
        self.install(success=False)
        self.publish(5, entry=newer_entry, package=newer)
        self.install(success=False)
        self.assertEqual(self.invoke()["entries"], [])

    def test_changed_selection_and_tamper_do_not_publish_objects(self):
        self.publish()
        stale = self.selection.copy()
        old = self.state.read_bytes()
        self.publish(2)
        self.install(success=False, request=stale)
        self.assertEqual(self.state.read_bytes(), old)
        target = hashed_target(self.entry["packageTarget"], self.package)
        self.repo.fetcher.files[target] = b"x" * len(self.package)
        self.install(success=False)
        self.assertEqual(self.state.read_bytes(), old)
        self.assertEqual(list(self.objects.iterdir()), [])

    def test_object_conflict_after_verified_refresh_preserves_bytes_and_state(self):
        self.publish(revoked=("b" * 64,))
        old = self.state.read_bytes()
        before = self.invoke()["trustCacheRevision"]
        conflict = self.objects / f"{sha(self.package)}.bmsdev"
        conflict.write_bytes(b"conflicting immutable bytes")
        self.install(success=False)
        self.assertEqual(self.state.read_bytes(), old)
        self.assertEqual(conflict.read_bytes(), b"conflicting immutable bytes")
        after = self.invoke()
        self.assertEqual(after["entries"], [])
        self.assertGreater(after["trustCacheRevision"], before)

    def test_wrong_root_and_reinitialization_are_refused(self):
        self.publish()
        self.install()
        old = self.state.read_bytes()
        other = CatalogRepository()
        self.invoke(pin=other.pinned_root, success=False)
        self.invoke(mode="store-init", success=False)
        self.assertEqual(self.state.read_bytes(), old)
        self.assert_package(self.invoke(), self.package, "1.0.0")

    def test_corrupt_immutable_object_refuses_reopen(self):
        self.publish()
        self.install()
        object_path = self.objects / f"{sha(self.package)}.bmsdev"
        object_path.write_bytes(b"not a valid package")
        self.invoke(success=False)
        self.install(success=False)
        self.invoke(mode="store-init", success=False)
        self.assertEqual(object_path.read_bytes(), b"not a valid package")

    def test_missing_binding_refuses_reopen_and_reinitialization(self):
        self.publish()
        self.install()
        marker = self.store / "store-binding"
        marker.unlink()
        self.invoke(success=False)
        self.invoke(mode="store-init", success=False)
        self.assertFalse(marker.exists())
        self.assertTrue(self.state.is_file())

    def test_incomplete_trust_refresh_refuses_reopen(self):
        self.publish()
        self.install()
        old = self.state.read_bytes()
        self.publish(2)
        self.repo.fetcher.files["metadata/timestamp.json"] = b"invalid"
        self.install(success=False)
        self.assertTrue((self.store / "trust" / "refresh.pending").exists())
        self.assertEqual(self.state.read_bytes(), old)
        self.invoke(success=False)
        self.invoke(mode="store-init", success=False)

    def test_explicit_unchanged_recovery_preserves_signed_install_and_revocation(self):
        self.publish()
        self.install()
        self.publish(2, revoked=(sha(self.package),))
        self.install(success=False)
        before = self.invoke()
        trust = self.store / "trust"
        checkpoint = trust / "checkpoint.json"
        checkpoint_bytes = checkpoint.read_bytes()
        package_state = self.state.read_bytes()
        marker_bytes = json.loads(checkpoint_bytes)["sha256"].encode("ascii")
        marker = trust / "refresh.pending"
        self.invoke(mode="store-recover", success=False)

        # Model an interruption immediately after publishing the durable marker.
        marker.write_bytes(marker_bytes)
        self.invoke(success=False)
        self.invoke(mode="store-recover", pin=CatalogRepository().pinned_root, success=False)
        marker.write_bytes(b"x" * len(marker_bytes))
        self.invoke(mode="store-recover", success=False)
        self.assertEqual(marker.read_bytes(), b"x" * len(marker_bytes))
        marker.write_bytes(marker_bytes)
        metadata = trust / "metadata" / "timestamp.json"
        metadata_bytes = metadata.read_bytes()
        metadata.write_bytes(metadata_bytes + b"\n")
        self.invoke(mode="store-recover", success=False)
        self.assertEqual(marker.read_bytes(), marker_bytes)
        self.assertEqual(metadata.read_bytes(), metadata_bytes + b"\n")
        metadata.write_bytes(metadata_bytes)

        self.assertEqual(self.invoke(mode="store-recover"), before)
        self.assertEqual(checkpoint.read_bytes(), checkpoint_bytes)
        self.assertEqual(self.state.read_bytes(), package_state)
        self.publish(3)
        self.install(success=False)
        self.assert_package(self.invoke(), self.package, "1.0.0", revoked=True)

    def test_removal_and_upgrade_remain_disabled_and_source_is_untrusted(self):
        self.publish()
        self.install()
        next_entry, next_package = self.fixture("2.0.0")
        next_entry = copy.deepcopy(next_entry)
        next_entry["review"]["sourceReviewed"] = False
        old = self.state.read_bytes()
        self.publish(2, entry=next_entry, package=next_package)
        self.install(success=False)
        self.assertEqual(self.state.read_bytes(), old)
        self.assert_package(self.invoke(), self.package, "1.0.0")
