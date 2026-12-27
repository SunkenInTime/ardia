import concurrent.futures
import contextlib
import ctypes
import functools
import os
import signal
import subprocess
import sys
import threading
import time

CHECK_SECONDS = 0.2
STOP_SECONDS = 10
FLUSH_SECONDS = 5
JOBS = "interruptible-job"
PR_SET_CHILD_SUBREAPER = 36
SIGNALS = (signal.SIGINT, signal.SIGTERM)


def at_once(work, items, workers):
    executor = concurrent.futures.ThreadPoolExecutor(max_workers=workers, thread_name_prefix=JOBS)
    interrupted = True
    try:
        futures = [executor.submit(work, item) for item in items]
        while waiting := [future for future in futures if not future.done()]:
            concurrent.futures.wait(waiting, timeout=CHECK_SECONDS, return_when="FIRST_EXCEPTION")
            if any(future.done() and not future.cancelled() and future.exception() for future in futures):
                for future in waiting:
                    future.cancel()
        interrupted = False
    finally:
        executor.shutdown(wait=not interrupted, cancel_futures=True)
    return [future.result(timeout=0) for future in futures]


def write(stream, text=""):
    def work():
        with contextlib.suppress(OSError, ValueError):
            stream.write(text)
            stream.flush()

    if signal.getsignal(signal.SIGTERM) is not keep_stopping:
        return work()
    writer = threading.Thread(target=work, daemon=True)
    writer.start()
    writer.join(FLUSH_SECONDS)


@functools.cache
def warn(problem):
    write(sys.stderr, f"{problem}, so an interrupted build may leave processes running\n")


def processes():
    try:
        ps = subprocess.Popen(["ps", "-A", "-o", "pid=,ppid=,stat=,lstart="], stdout=subprocess.PIPE, text=True)
    except OSError as error:
        warn(f"ps can't start ({error})")
        return {}
    with ps:
        try:
            listed = ps.communicate(timeout=2)[0]
        except subprocess.TimeoutExpired:
            ps.kill()
            raise
    rows = (line.split(None, 3) for line in listed.splitlines())
    return {int(pid): (int(parent), started) for pid, parent, state, started in rows if not state.startswith("Z") and int(pid) != ps.pid}


def adopt_orphans():
    if sys.platform == "linux":
        libc = ctypes.CDLL(None, use_errno=True)
        if libc.prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) != 0:
            warn(f"the kernel won't hand over orphans ({os.strerror(ctypes.get_errno())})")


def keep_stopping(*_):
    return


def hold_signals():
    for number in SIGNALS:
        signal.signal(number, keep_stopping)


def interrupted(number, frame):
    hold_signals()
    while frame is not None:
        if frame.f_code is interrupted.__code__:
            return
        frame = frame.f_back
    raise KeyboardInterrupt(number)


def stop_all(jobs=False):
    hold_signals()
    known = set()
    end = time.monotonic() + STOP_SECONDS
    while time.monotonic() < end:
        busy = jobs and any(thread.name.startswith(JOBS) for thread in threading.enumerate())
        with contextlib.suppress(subprocess.TimeoutExpired):
            listed = processes()
            tree = [os.getpid()]
            for parent in tree:
                tree += [pid for pid, (above, _) in listed.items() if above == parent]
            known.update((pid, listed[pid][1]) for pid in tree[1:])
            for pid, started in known:
                if pid in listed and listed[pid][1] == started:
                    try:
                        os.kill(pid, signal.SIGTERM if time.monotonic() < end - STOP_SECONDS / 2 else signal.SIGKILL)
                    except PermissionError:
                        continue
                    except ProcessLookupError:
                        pass
                    busy = True
            if not busy:
                return
        time.sleep(CHECK_SECONDS)


def let_go():
    for number in SIGNALS:
        if signal.getsignal(number) is interrupted:
            signal.signal(number, signal.SIG_DFL)


def run(main):
    try:
        adopt_orphans()
        for number in SIGNALS:
            if signal.getsignal(number) != signal.SIG_IGN:
                signal.signal(number, interrupted)
        try:
            result = main()
        except KeyboardInterrupt:
            raise
        except BaseException:
            let_go()
            raise
        let_go()
        return result
    except KeyboardInterrupt as stopped:
        number = stopped.args[0] if stopped.args else signal.SIGINT
        stop_all()
        try:
            write(sys.stdout)
        finally:
            signal.signal(number, signal.SIG_DFL)
            signal.raise_signal(number)
            os._exit(128 + number)
