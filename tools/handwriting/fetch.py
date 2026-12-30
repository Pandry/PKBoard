#!/usr/bin/env python3
"""Download the handwriting that sources.json lists, and unpack it.

Usage: fetch.py FOLDER [--benchmark]

A file that is already in FOLDER/raw is used as it is, and one with another
checksum than in sources.json is refused. `--benchmark` adds the one that may
be used only to measure a finished model.
"""

import argparse
import hashlib
import json
import pathlib
import sys
import tarfile
import urllib.request

KEPT = {".hwr", ".lbl", ".dat"}
HERE = pathlib.Path(__file__).parent


def digest(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def unpack(file, folder):
    """Only the data in it: no links, and nothing outside `folder`."""
    with tarfile.open(file) as archive:
        for member in archive:
            path = pathlib.PurePosixPath(member.name)
            if member.isfile() and path.suffix in KEPT and not path.is_absolute() and ".." not in path.parts:
                to = folder / path
                to.parent.mkdir(parents=True, exist_ok=True)
                to.write_bytes(archive.extractfile(member).read())


def fetch(source, folder):
    raw = folder / "raw" / source["name"]
    raw.mkdir(parents=True, exist_ok=True)
    file = raw / source["file"]
    if not file.exists():
        print("Downloading", source["url"])
        partial = file.with_suffix(".partial")
        with urllib.request.urlopen(source["url"], timeout=60) as answer, open(partial, "wb") as out:
            while block := answer.read(1 << 20):
                out.write(block)
        partial.rename(file)
    if digest(file) != source["sha256"]:
        sys.exit(f"{file} is not the file that sources.json describes. Look into why before you use it.")
    unpacked = folder / "data" / source["name"]
    if not unpacked.exists():
        unpacked.mkdir(parents=True)
        if file.suffix == ".tgz":
            unpack(file, unpacked)
        else:
            (unpacked / file.name).write_bytes(file.read_bytes())
    print(f"{source['title']}\n  by {source['by']}, https://doi.org/{source['doi']}\n  {source['licence']}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=pathlib.Path)
    parser.add_argument("--benchmark", action="store_true")
    args = parser.parse_args()
    for source in json.loads((HERE / "sources.json").read_text()):
        if source["use"] != "benchmark":
            fetch(source, args.folder)
        elif args.benchmark:
            fetch(source, args.folder)
            print("  NEVER train on this one, choose anything with it, or look at its mistakes to decide what to change.")
            print("  It is only there to measure a finished model.")
