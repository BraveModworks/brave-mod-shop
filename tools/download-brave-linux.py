#!/usr/bin/env python3
"""Download one official Brave Linux x64 release and its published symbols.

Writes the program as `brave` and its symbol file as `brave.sym` for
tools/build-linux-runtime.sh. Nothing from the archives is run.
"""

import argparse
import hashlib
import importlib.util
import json
import re
import shutil
import subprocess
import urllib.request
import zipfile
from pathlib import Path

PROGRAM = re.compile(r"brave\Z")
SYMBOLS = re.compile(r"brave\.breakpad\.syms/brave/[0-9A-F]{33}/brave\.sym\Z")
MAX_ARCHIVE = 1024 * 1024 * 1024
MAX_MEMBER = 4 * 1024 * 1024 * 1024


def load(name):
    path = Path(__file__).with_name(f"{name}.py")
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def linux_release(target_tag=None, get=None):
    """The verified release, plus its Linux archive and symbols."""
    planner = load("plan-brave-runtime-release")
    intake = planner.load_intake()
    get = get or intake.github
    release = planner.official_release_for_tag(intake, target_tag=target_tag, get=get)
    tag = release["tag"]
    files = get(f"releases/tags/{tag}")
    intake.require(files["id"] == release["release_id"], "The release changed while it was read")
    return {
        "tag": tag,
        "build": release["windows_x64_build"],
        "program": intake.release_asset(files, tag, f"brave-browser-{tag[1:]}-linux-amd64.zip"),
        "symbols": intake.release_asset(files, tag, f"brave-{tag}-linux-x64-symbols.zip"),
    }


def download(asset, path, open_url=urllib.request.urlopen):
    if asset["bytes"] > MAX_ARCHIVE:
        raise ValueError(f"{asset['name']} is larger than expected")
    digest, size = hashlib.sha256(), 0
    with open_url(asset["download_url"], timeout=60) as source, path.open("xb") as target:
        while chunk := source.read(1 << 20):
            size += len(chunk)
            if size > asset["bytes"]:
                break
            digest.update(chunk)
            target.write(chunk)
    if size != asset["bytes"] or digest.hexdigest() != asset["sha256"]:
        raise ValueError(f"{asset['name']} doesn't match its published size and SHA-256")


def extract(archive, pattern, path):
    """Copy the one member that matches to a path of our own."""
    with zipfile.ZipFile(archive) as files:
        members = [info for info in files.infolist() if pattern.match(info.filename)]
        if len(members) != 1 or members[0].file_size > MAX_MEMBER:
            raise ValueError(f"Expected one {path.name} in {archive.name}")
        with files.open(members[0]) as source, path.open("xb") as target:
            shutil.copyfileobj(source, target, 1 << 20)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("output", type=Path, help="new folder for brave and brave.sym")
    parser.add_argument("--target-tag", default=None, help="Brave tag; the latest stable one by default")
    args = parser.parse_args()
    try:
        release = linux_release(args.target_tag or None)
        args.output.mkdir(parents=True)
        for kind, pattern, name in (("program", PROGRAM, "brave"), ("symbols", SYMBOLS, "brave.sym")):
            archive = args.output / f"{kind}.zip"
            download(release[kind], archive)
            extract(archive, pattern, args.output / name)
            archive.unlink()
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError, zipfile.BadZipFile) as error:
        parser.exit(2, f"Could not download Brave for Linux: {error}\n")
    print(json.dumps(release, indent=2))


if __name__ == "__main__":
    main()
