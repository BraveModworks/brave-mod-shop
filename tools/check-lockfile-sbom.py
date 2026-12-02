"""Reject a missing, empty, or incomplete CycloneDX Cargo.lock inventory."""

import argparse
import json
import tomllib
from pathlib import Path
from urllib.parse import unquote


def validate(lock: dict, bom: dict) -> None:
    if bom.get("bomFormat") != "CycloneDX" or not bom.get("specVersion"):
        raise ValueError("Not a CycloneDX BOM")
    expected = {
        (p["name"], p["version"])
        for p in lock["package"]
        if p.get("source", "").startswith("registry+")
    }
    actual = {
        (c.get("name"), c.get("version"))
        for c in bom.get("components", [])
        if unquote(c.get("purl", "")).startswith("pkg:cargo/")
    }
    if not expected:
        raise ValueError("Expected a nonempty registry dependency inventory")
    missing = expected - actual
    extra = actual - expected
    if missing or extra:
        raise ValueError(f"Cargo component mismatch: missing={sorted(missing)}, extra={sorted(extra)}")
    print(f"Verified CycloneDX inventory of {len(expected)} locked registry dependencies")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bom", type=Path)
    parser.add_argument("--lockfile", type=Path, default=Path("Cargo.lock"))
    args = parser.parse_args()
    with args.lockfile.open("rb") as lockfile:
        lock = tomllib.load(lockfile)
    bom = json.loads(args.bom.read_text(encoding="utf-8"))
    validate(lock, bom)
