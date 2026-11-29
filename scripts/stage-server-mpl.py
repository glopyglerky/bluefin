#!/usr/bin/env python3
"""Stage exact MPL server component sources and preserved license notices."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import tomllib


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def regular_file(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Expected a regular source file: {path}")
    return path


def stage(source, cache, output):
    legal = source / "docs/legal/bluefin-server"
    manifest_path = regular_file(legal / "mpl-components.json")
    manifest = json.loads(manifest_path.read_text())
    if manifest["schema"] != 1:
        raise ValueError("Unsupported MPL component manifest")
    lock_path = regular_file(source / "Cargo.lock")
    lock = tomllib.loads(lock_path.read_text())
    locked = {(p["name"], p["version"]): p for p in lock["package"]}
    copies = {
        "Cargo.lock": lock_path,
        "GPL-3.0.txt": regular_file(source / "LICENSE"),
        "MPL-NOTICE.md": regular_file(legal / "MPL-NOTICE.md"),
        "mpl-components.json": manifest_path,
    }
    seen = set()
    for package in manifest["packages"]:
        name, version = package["name"], package["version"]
        identity = (name, version)
        if identity in seen or any("/" in part or "\\" in part for part in identity):
            raise ValueError("Duplicate or invalid component identity")
        seen.add(identity)
        entry = locked.get(identity)
        if (entry is None
                or entry.get("source") != "registry+https://github.com/rust-lang/crates.io-index"
                or entry.get("checksum") != package["archiveSHA256"]):
            raise ValueError(f"Component does not match the current lockfile: {name} {version}")
        archive_name = f"{name}-{version}.crate"
        archive = regular_file(cache / archive_name)
        if sha256(archive) != package["archiveSHA256"]:
            raise ValueError(f"Source archive checksum mismatch: {archive_name}")
        copies["sources/" + archive_name] = archive
        license_name = package["licenseFile"]
        license_path = legal / license_name
        if not license_path.resolve().is_relative_to(legal.resolve()):
            raise ValueError("License path leaves the notice directory")
        regular_file(license_path)
        if sha256(license_path) != package["licenseSHA256"]:
            raise ValueError(f"License checksum mismatch: {license_name}")
        copies[license_name] = license_path
    if not seen:
        raise ValueError("No MPL components were supplied")
    output.mkdir(parents=True, exist_ok=False)
    for relative, original in sorted(copies.items()):
        target = output / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(original, target)
    sums = "".join(f"{sha256(output / name)}  {name}\n" for name in sorted(copies))
    (output / "SHA256SUMS").write_text(sums)
    print(f"Staged {len(seen)} exact MPL source archives and notices in {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--crate-cache", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    stage(args.source.resolve(), args.crate_cache.resolve(), args.output.absolute())


if __name__ == "__main__":
    main()
