import os
import re
import sys
import time
from collections import Counter, defaultdict

HASHED = re.compile(r"((?:lib)?[A-Za-z0-9_]+)-([0-9a-f]{16})(\..+)?")
UNIT = re.compile(r"[0-9a-f]{16}")
KINDS = {f".{kind}": f"deps/*.{kind}" for kind in ("exe", "rlib", "rmeta", "lib", "dll", "pdb")}
SESSION = re.compile(r"s-[0-9a-z]+-[0-9a-z]+-[0-9a-z]+")
BUILD, FINGERPRINT, INCREMENTAL, OTHER = "build/", ".fingerprint/", "incremental", "other"
OTHER_DETAIL_BYTES = 50 * 2**20


def megabytes(size):
    return f"{size / 2**20:.1f}MB"


def largest(sizes, count):
    return ", ".join(f"{name}={size / 2**20:.0f}MB" for name, size in sizes.most_common(count) if size)


def is_folder(entry):
    return entry.is_dir(follow_symlinks=False)


class OutOfTime(Exception):
    pass


class Stats:
    def __init__(self, deadline):
        self.deadline = deadline
        self.unreadable = 0
        self.sizes = Counter()
        self.others = Counter()
        self.crates = Counter()
        self.sessions = 0
        self.live = defaultdict(set)
        self.hashed = defaultdict(list)

    def check_time(self):
        if time.monotonic() >= self.deadline:
            raise OutOfTime

    def file_size(self, entry):
        self.check_time()
        return entry.stat(follow_symlinks=False).st_size

    def entries(self, folder):
        self.check_time()
        found = []
        try:
            with os.scandir(folder) as listing:
                for entry in listing:
                    self.check_time()
                    found.append(entry)
        except OSError:
            self.unreadable += 1
        return found

    def folder_size(self, folder):
        size = 0
        pending = [folder]
        while pending:
            for entry in self.entries(pending.pop()):
                if is_folder(entry):
                    pending.append(entry.path)
                else:
                    size += self.file_size(entry)
        return size

    def size(self, entry):
        return self.folder_size(entry.path) if is_folder(entry) else self.file_size(entry)

    def add_other(self, name, size):
        self.sizes[OTHER] += size
        self.others[name] += size

    def outputs(self, folder, profile, package):
        for entry in self.entries(folder):
            if is_folder(entry):
                size = self.folder_size(entry.path)
                if package:
                    self.sizes[BUILD] += size
                else:
                    self.add_other("deps/*/", size)
                continue
            size = self.file_size(entry)
            extension = os.path.splitext(entry.name)[1].lower()
            if extension in KINDS:
                self.sizes[KINDS[extension]] += size
            else:
                self.add_other(f"deps/*{extension}", size)
            match = HASHED.fullmatch(entry.name)
            if match:
                stem, digest, extension = match.groups()
                self.hashed[(profile, package, stem, extension)].append((size, digest))

    def unit(self, folder, profile, package):
        parts = {entry.name: entry for entry in self.entries(folder.path)}
        fingerprint = parts.pop("fingerprint", None)
        script = "run" in parts
        if fingerprint:
            self.live[profile].add(folder.name)
            for entry in self.entries(fingerprint.path):
                self.sizes[FINGERPRINT] += self.size(entry)
                script = script or entry.name.startswith("run-build-script-")
        for name, entry in parts.items():
            if name == "out" and is_folder(entry) and not script:
                self.outputs(entry.path, profile, package)
            else:
                self.sizes[BUILD] += self.size(entry)

    def build(self, folder, profile):
        for package in self.entries(folder):
            if not is_folder(package):
                self.sizes[BUILD] += self.file_size(package)
                continue
            for entry in self.entries(package.path):
                if is_folder(entry) and UNIT.fullmatch(entry.name):
                    self.unit(entry, profile, package.name)
                else:
                    self.sizes[BUILD] += self.size(entry)

    def incremental(self, folder):
        for unit in self.entries(folder):
            crate = unit.name.rpartition("-")[0] or unit.name
            for entry in self.entries(unit.path) if is_folder(unit) else [unit]:
                size = self.size(entry)
                self.sizes[INCREMENTAL] += size
                self.crates[crate] += size
                if is_folder(entry) and SESSION.fullmatch(entry.name):
                    self.sessions += 1

    def target(self, folder, parents=()):
        for entry in self.entries(folder):
            path = (*parents, entry.name)
            if not is_folder(entry):
                depth = 3 if path[0].count("-") > 1 else 2
                self.add_other("/".join(path[:depth]), self.file_size(entry))
            elif path == ("windows-incremental",):
                self.incremental(entry.path)
            elif entry.name == "deps":
                self.outputs(entry.path, folder, "")
            elif entry.name == "build":
                self.build(entry.path, folder)
            elif entry.name == ".fingerprint":
                for unit in self.entries(entry.path):
                    self.sizes[FINGERPRINT] += self.size(unit)
                    if is_folder(unit):
                        self.live[folder].add(unit.name.rpartition("-")[2])
            else:
                self.target(entry.path, path)

    def orphans(self):
        return [size for (profile, *_), copies in self.hashed.items() for size, digest in copies if digest not in self.live[profile]]

    def duplicates(self):
        return [size for copies in self.hashed.values() for size, _ in sorted(copies, reverse=True)[1:]]


def report(stage, archive, seconds):
    started = time.monotonic()
    stats = Stats(started + seconds)
    target, cargo = (os.path.join(stage, name) for name in ("target", ".cargo"))
    if os.path.isdir(target):
        stats.target(target)
    cargo_size = stats.folder_size(cargo) if os.path.isdir(cargo) else 0
    crates = largest(stats.crates, 4)
    fields = [
        f"archive={megabytes(os.path.getsize(archive))}",
        f"target={megabytes(sum(stats.sizes.values()))}",
        f".cargo={megabytes(cargo_size)}",
        *(f"{kind}={megabytes(stats.sizes[kind])}" for kind in (*KINDS.values(), BUILD, FINGERPRINT)),
        f"{INCREMENTAL}={megabytes(stats.sizes[INCREMENTAL])}({stats.sessions}s{f': {crates}' if crates else ''})",
        f"{OTHER}={megabytes(stats.sizes[OTHER])}",
        *([f"other_top=[{largest(stats.others, 3)}]"] if stats.sizes[OTHER] > OTHER_DETAIL_BYTES else []),
        *(f"{name}={len(sizes)} files/{megabytes(sum(sizes))}" for name, sizes in (("orphaned", stats.orphans()), ("duplicate", stats.duplicates()))),
    ]
    if stats.unreadable:
        fields.append(f"unreadable={stats.unreadable} folders")
    stats.check_time()
    return f"{', '.join(fields)} (measured in {time.monotonic() - started:.2f}s)"


if __name__ == "__main__":
    stage, archive, seconds = sys.argv[1:]
    try:
        print(f"Cargo cache pack stats: {report(stage, archive, float(seconds))}")
    except OutOfTime:
        print(f"Cargo cache pack stats: skipped, because measuring took over {seconds}s")
