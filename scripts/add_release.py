#!/usr/bin/env python3
"""Package a crate and add it to this Cargo index.

    python3 scripts/add_release.py path/to/crate

Writes packages/<name>/<name>-<version>.crate and adds one line to the crate's
index file. Nothing is committed. Needs Python 3.11+, cargo and git.
"""

import argparse
import hashlib
import json
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATES_IO = "https://github.com/rust-lang/crates.io-index"


def own_index_url():
    config = tomllib.loads((ROOT / ".cargo/config.toml").read_text(encoding="utf-8"))
    return config["registries"]["crates"]["index"]


def index_path(name):
    name = name.lower()
    if len(name) <= 2:
        return ROOT / str(len(name)) / name
    if len(name) == 3:
        return ROOT / "3" / name[0] / name
    return ROOT / name[:2] / name[2:4] / name


def index_dep(dep):
    # cargo metadata uses null for crates.io. The index uses null for itself.
    registry = dep["registry"] or CRATES_IO
    if registry.rstrip("/").lower() == own_index_url().rstrip("/").lower():
        registry = None
    entry = {
        "name": dep["rename"] or dep["name"],
        "req": dep["req"],
        "features": dep["features"],
        "optional": dep["optional"],
        "default_features": dep["uses_default_features"],
        "target": dep["target"],
        "kind": dep["kind"] or "normal",
        "registry": registry,
    }
    if dep["rename"]:
        entry["package"] = dep["name"]
    return entry


def index_entry(crate_file, scratch):
    """Build the index line from the manifest inside the packaged .crate file."""
    with tarfile.open(crate_file) as tar:
        tar.extractall(scratch, filter="data")
    manifest = scratch / crate_file.stem / "Cargo.toml"
    metadata = json.loads(subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1",
         "--manifest-path", str(manifest)],
        check=True, stdout=subprocess.PIPE, cwd=scratch,
    ).stdout)
    package = metadata["packages"][0]

    features, features2 = {}, {}
    for feature, values in package["features"].items():
        new_syntax = any(v.startswith("dep:") or "?/" in v for v in values)
        (features2 if new_syntax else features)[feature] = values

    entry = {
        "name": package["name"],
        "vers": package["version"],
        "deps": [index_dep(d) for d in package["dependencies"]],
        "cksum": hashlib.sha256(crate_file.read_bytes()).hexdigest(),
        "features": features,
        "yanked": False,
        "links": package["links"],
    }
    if features2:
        entry["features2"] = features2
        entry["v"] = 2
    if package["rust_version"]:
        entry["rust_version"] = package["rust_version"]
    return entry


def published_versions(path):
    if not path.exists():
        return set()
    lines = path.read_text(encoding="utf-8").splitlines()
    # Cargo treats versions that differ only in build metadata as the same.
    return {json.loads(line)["vers"].split("+")[0] for line in lines if line.strip()}


def main():
    parser = argparse.ArgumentParser(description="Package a crate and add it to this index.")
    parser.add_argument("crate", type=Path, help="folder that holds the crate's Cargo.toml")
    parser.add_argument("--allow-dirty", action="store_true",
                        help="package even if the crate has uncommitted changes")
    args = parser.parse_args()

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        # Build outside the repo so target/ never ends up in a commit.
        command = ["cargo", "package", "--target-dir", str(tmp / "target")]
        if args.allow_dirty:
            command.append("--allow-dirty")
        subprocess.run(command, check=True, cwd=args.crate)

        releases = []
        for number, crate_file in enumerate(sorted((tmp / "target/package").glob("*.crate"))):
            scratch = tmp / f"unpacked-{number}"
            scratch.mkdir()
            entry = index_entry(crate_file, scratch)
            if entry["vers"].split("+")[0] in published_versions(index_path(entry["name"])):
                sys.exit(f"{entry['name']} {entry['vers']} is already in the index. "
                         "Raise the version in Cargo.toml and try again.")
            releases.append((crate_file, entry))

        for crate_file, entry in releases:
            package = ROOT / "packages" / entry["name"] / crate_file.name
            package.parent.mkdir(parents=True, exist_ok=True)
            package.write_bytes(crate_file.read_bytes())

            path = index_path(entry["name"])
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("a", encoding="utf-8", newline="\n") as index:
                index.write(json.dumps(entry, separators=(",", ":")) + "\n")
            print(f"Added {entry['name']} {entry['vers']}:")
            print(f"  {package.relative_to(ROOT)}\n  {path.relative_to(ROOT)}")
    print("Commit these files and get them onto main to release.")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(f"{' '.join(error.cmd[:2])} failed, so nothing was added to the index.")
