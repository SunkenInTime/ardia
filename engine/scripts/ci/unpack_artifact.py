#!/usr/bin/env python3
"""Reads an untrusted Engine CI artifact for Engine store, and builds the pointer Engine store publishes.

  unpack_artifact.py --zip Z --into DIR --max-bytes N --expect-pr N --expect-head SHA --expect-attempt N --expect-platform P
      checks the end-of-central-directory record (entry count and directory size) before the zip is parsed, refuses
      duplicate, nested or unlisted names, checks meta.json against the run, unpacks with byte limits, and prints
      name<TAB>sha256<TAB>size per listed file
  unpack_artifact.py --pointer --files TSV --meta M --pr N --head SHA --attempt RUN-ATTEMPT --platform P --prefix X
      prints the manifest JSON from checked values: each file under its stored asset name <X>-<name>, and the pull
      request's claimed engine key kept as claimed_key
"""

import argparse
import json
import os
import re
import struct
import sys
import zipfile

NAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")
SHA = re.compile(r"^[0-9a-f]{64}$")
KEY = re.compile(r"^([0-9a-f]{40})?$")
PLATFORMS = {"linux-x64", "win-x64", "mac-arm64"}
MAX_FILES = 8
MAX_META = 64 * 1024
MAX_DIRECTORY = 64 * 1024


def fail(message):
    sys.exit(f"unpack_artifact: {message}")


def precheck(path):
    size = os.path.getsize(path)
    with open(path, "rb") as f:
        f.seek(max(0, size - 65557))
        tail = f.read()
    at = tail.rfind(b"PK\x05\x06")
    if at < 0 or len(tail) - at < 22:
        fail("no end-of-central-directory record")
    _, _, _, entries, total, dir_size, dir_offset, _ = struct.unpack("<IHHHHIIH", tail[at:at + 22])
    if entries == 0xFFFF or dir_size == 0xFFFFFFFF or dir_offset == 0xFFFFFFFF:
        fail("zip64 artifacts aren't expected")
    if total > MAX_FILES + 1 or dir_size > MAX_DIRECTORY or dir_offset + dir_size > size:
        fail(f"{total} entries in a {dir_size}-byte directory")


def unpack(a):
    precheck(a.zip)
    with zipfile.ZipFile(a.zip) as z:
        entries = z.infolist()
        names = {}
        total = 0
        for e in entries:
            if e.filename in names:
                fail(f"duplicate entry {e.filename!r}")
            if e.is_dir() or "/" in e.filename or "\\" in e.filename:
                fail(f"unexpected entry {e.filename!r}")
            if e.filename != "meta.json" and not (e.filename.endswith(".age") and NAME.match(e.filename[:-4])):
                fail(f"unexpected entry {e.filename!r}")
            total += e.file_size
            if total > a.max_bytes:
                fail("artifact too large once unpacked")
            names[e.filename] = e
        if "meta.json" not in names or names["meta.json"].file_size > MAX_META:
            fail("no usable meta.json")
        meta = json.loads(z.read(names["meta.json"]).decode("utf-8"))
        if not isinstance(meta, dict) or meta.get("format") != 1:
            fail("meta.json format")
        if meta.get("pr") != a.expect_pr or meta.get("head") != a.expect_head:
            fail("meta.json names another pull request or head")
        if type(meta.get("attempt")) is not int or meta["attempt"] != a.expect_attempt:
            fail("meta.json names another run attempt")
        if a.expect_platform not in PLATFORMS or meta.get("platform") != a.expect_platform:
            fail("meta.json names another platform")
        if not isinstance(meta.get("key"), str) or not KEY.match(meta["key"]):
            fail("meta.json key")
        files = meta.get("files")
        if not isinstance(files, list) or not 0 < len(files) <= MAX_FILES:
            fail("meta.json files")
        listed, out = set(), []
        for f in files:
            if not isinstance(f, dict) or not NAME.match(str(f.get("name", ""))) or not SHA.match(str(f.get("sha256", ""))):
                fail("meta.json file entry")
            if type(f.get("size")) is not int or not 0 < f["size"] <= a.max_bytes:
                fail("meta.json file size")
            if f["name"] in listed or f"{f['name']}.age" not in names:
                fail(f"{f['name']} listed twice or missing")
            listed.add(f["name"])
            out.append((f["name"], f["sha256"], f["size"]))
        if set(names) != {"meta.json"} | {f"{n}.age" for n in listed}:
            fail("artifact holds files meta.json doesn't list")
        os.makedirs(a.into, exist_ok=True)
        for name, e in names.items():
            left = e.file_size
            with z.open(e) as src, open(os.path.join(a.into, name), "xb") as dst:
                for chunk in iter(lambda: src.read(1 << 20), b""):
                    left -= len(chunk)
                    if left < 0:
                        fail(f"{name} is longer than its header says")
                    dst.write(chunk)
    for name, digest, size in out:
        print(f"{name}\t{digest}\t{size}")


def pointer(a):
    meta = json.load(open(a.meta))
    files = []
    for line in open(a.files):
        name, digest, size = line.rstrip("\n").split("\t")
        if not NAME.match(name) or not SHA.match(digest):
            fail("files.tsv")
        files.append({"name": name, "asset": f"{a.prefix}-{name}", "sha256": digest, "size": int(size)})
    claimed = meta.get("key") if isinstance(meta.get("key"), str) and KEY.match(meta["key"]) else ""
    print(json.dumps({"format": 1, "pr": a.pr, "head": a.head, "attempt": a.attempt, "platform": a.platform,
                      "claimed_key": claimed, "files": files}, sort_keys=True))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--pointer", action="store_true")
    p.add_argument("--zip")
    p.add_argument("--into")
    p.add_argument("--max-bytes", type=int)
    p.add_argument("--expect-pr", type=int)
    p.add_argument("--expect-head")
    p.add_argument("--expect-attempt", type=int)
    p.add_argument("--expect-platform")
    p.add_argument("--files")
    p.add_argument("--meta")
    p.add_argument("--pr", type=int)
    p.add_argument("--head")
    p.add_argument("--attempt")
    p.add_argument("--platform")
    p.add_argument("--prefix")
    a = p.parse_args()
    pointer(a) if a.pointer else unpack(a)


if __name__ == "__main__":
    main()
