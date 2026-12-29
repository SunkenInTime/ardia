#!/usr/bin/env python3
"""Runs the unittest files of a folder with several tests at once, each worker in a process and a temp folder of its own.

  parallel_tests.py <folder> [--workers <n>] [--limit <seconds>]

A worker takes one test at a time, so a test that ends its process or runs past --limit fails by name with what it
wrote, and a new worker goes on with the rest. Results print in the order unittest finds the tests, whoever ran them.
Exits 1 when a test fails, a file can't be loaded or the folder has no tests.
"""

import argparse
import contextlib
import faulthandler
import json
import os
import pathlib
import selectors
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
import unittest


def each_test(suite):
    for item in suite:
        if isinstance(item, unittest.TestSuite):
            yield from each_test(item)
        else:
            yield item.id()


def outcome(name):
    result = unittest.TestResult()
    unittest.defaultTestLoader.loadTestsFromName(name).run(result)
    details = [trace for _, trace in (*result.errors, *result.failures)]
    details += ["passed, but is marked as an expected failure"] * len(result.unexpectedSuccesses)
    if details or result.testsRun != 1:
        return "FAIL", "\n".join(details) or f"{result.testsRun} tests ran instead of one"
    return ("skipped", result.skipped[0][1]) if result.skipped else ("ok", "")


def work(folder, limit):
    sys.path.insert(0, folder)
    asked, replies = os.fdopen(os.dup(0)), os.fdopen(os.dup(1), "w")
    os.dup2(os.open(os.devnull, os.O_RDONLY), 0)
    log = open(f"{tempfile.gettempdir()}.log", "wb", buffering=0)
    os.dup2(log.fileno(), 1)
    os.dup2(log.fileno(), 2)
    while name := asked.readline().strip():
        log.seek(0)
        log.truncate()
        faulthandler.dump_traceback_later(limit, exit=True, file=log)
        found = outcome(name)
        faulthandler.cancel_dump_traceback_later()
        sys.stdout.flush()
        sys.stderr.flush()
        print(json.dumps(found), file=replies, flush=True)


class Worker:
    def __init__(self, folder, scratch, limit):
        self.scratch = tempfile.mkdtemp(dir=scratch)
        self.process = subprocess.Popen([sys.executable, "-I", __file__, folder, "--limit", str(limit), "--worker"], text=True,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=dict(os.environ, TMPDIR=self.scratch))

    def start(self, name):
        self.name, self.started = name, time.monotonic()
        with contextlib.suppress(BrokenPipeError):
            print(name, file=self.process.stdin, flush=True)

    def finish(self):
        reply = self.process.stdout.readline()
        if reply:
            status, detail = json.loads(reply)
        else:
            status, detail = "FAIL", f"its process ended with exit code {self.process.wait()}"
        if status == "FAIL" and (text := pathlib.Path(f"{self.scratch}.log").read_text(errors="replace").strip()):
            detail += f"\nIt wrote:\n{text[-4000:]}"
        return status, detail, time.monotonic() - self.started

    def close(self):
        self.process.kill()
        self.process.wait()
        self.process.stdout.close()
        with contextlib.suppress(BrokenPipeError):
            self.process.stdin.close()


def run(folder, names, workers, limit, scratch):
    waiting, results = list(reversed(names)), {}
    with selectors.DefaultSelector() as busy:
        def give(worker):
            busy.register(worker.process.stdout, selectors.EVENT_READ, worker)
            worker.start(waiting.pop())

        for _ in range(min(workers, len(names))):
            give(Worker(folder, scratch, limit))
        while busy.get_map():
            for key, _ in busy.select():
                worker = key.data
                busy.unregister(key.fileobj)
                results[worker.name] = worker.finish()
                if waiting and worker.process.returncode is None:
                    give(worker)
                    continue
                worker.close()
                if waiting:
                    give(Worker(folder, scratch, limit))
    return results


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("folder")
    p.add_argument("--workers", type=int, default=os.cpu_count() or 1)
    p.add_argument("--limit", type=float, default=300)
    p.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    a = p.parse_args()
    if a.workers < 1 or a.limit <= 0:
        p.error("--workers and --limit must be positive")
    folder = os.path.abspath(a.folder)
    if a.worker:
        try:
            work(folder, a.limit)
        except BaseException:
            traceback.print_exc()
            os._exit(1)
        os._exit(0)
    started = time.monotonic()
    loader = unittest.TestLoader()
    names = list(each_test(loader.discover(folder)))
    if loader.errors or not names:
        sys.exit("\n".join(loader.errors) or f"parallel_tests: no tests in {a.folder}")
    scratch = tempfile.mkdtemp(prefix="tests-")
    try:
        results = run(folder, names, a.workers, a.limit, scratch)
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
    for name in names:
        status, detail, seconds = results[name]
        print(f"{name} ... {status}{f' {detail!r}' if status == 'skipped' else ''} ({seconds:.2f}s)")
    failed = [name for name in names if results[name][0] == "FAIL"]
    for name in failed:
        print(f"\n{'=' * 70}\nFAIL: {name}\n{'-' * 70}\n{results[name][1]}")
    skipped = sum(status == "skipped" for status, _, _ in results.values())
    print(f"\nRan {len(names)} tests in {time.monotonic() - started:.3f}s ({min(a.workers, len(names))} workers)")
    print(f"FAILED ({len(failed)})" if failed else "OK" + (f" (skipped={skipped})" if skipped else ""))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
