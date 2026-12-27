#!/usr/bin/env python3
"""Drives a built Linux engine over the out-of-process channel, as the shell will.

Usage: out_of_process_engine.py ENGINE
"""
import contextlib
import functools
import http.server
import os
import pathlib
import queue
import socket
import struct
import subprocess
import sys
import tempfile
import threading

SECONDS = 60
EPOCH = 7
READY, HEARTBEAT_ACK, COMMAND_ACK, COMMITTED = 1, 2, 3, 4


def check(condition, what):
    if not condition:
        raise SystemExit(f'FAIL {what}')
    print(f'ok   {what}', flush=True)


def open_descriptors(pid):
    process = pathlib.Path(f'/proc/{pid}')
    found = {}
    try:
        for link in (process / 'fd').iterdir():
            with contextlib.suppress(FileNotFoundError):
                found[int(link.name)] = os.readlink(link)
    except (ProcessLookupError, FileNotFoundError):
        pass
    except PermissionError:
        with contextlib.suppress(ProcessLookupError, FileNotFoundError):
            if (process / 'cmdline').read_bytes():
                raise
    return found


class Page(http.server.BaseHTTPRequestHandler):
    def __init__(self, sizes, *args):
        self.sizes = sizes
        super().__init__(*args)

    def do_GET(self):
        if self.path.startswith('/size?'):
            self.sizes.put(self.path[6:])
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
        self.end_headers()
        self.wfile.write(b'<script>fetch("/size?" + innerWidth + "x" + innerHeight)</script>')

    def log_message(self, *args):
        pass


class Engine:
    def __init__(self, program, profile, epoch=str(EPOCH)):
        self.shell, child = socket.socketpair()
        self.shell.settimeout(SECONDS)
        env = {key: value for key, value in os.environ.items() if not key.startswith(('ARDIA_', 'XDG_'))}
        env['HOME'] = profile
        if epoch is not None:
            env['ARDIA_ENGINE_EPOCH'] = epoch
        self.process = subprocess.Popen(
            [program, '--ardia-out-of-process-engine', f'--user-data-dir={profile}/Chromium', '--ozone-platform=headless',
             '--no-sandbox', '--disable-gpu', '--password-store=basic'],
            stdin=child, env=env, start_new_session=True)
        self.channel = f'socket:[{os.fstat(child.fileno()).st_ino}]'
        child.close()

    def send(self, kind, payload=b''):
        self.shell.sendall(b'AE\x01' + struct.pack('<BI', kind, len(payload)) + payload)

    def command(self, seq, command, tab, rest=b''):
        self.send(2, struct.pack('<QBQ', seq, command, tab) + rest)

    def navigate(self, seq, tab, url):
        self.command(seq, 1, tab, struct.pack('<I', len(url)) + url.encode())

    def exactly(self, size):
        data = b''
        while len(data) < size:
            more = self.shell.recv(size - len(data))
            if not more:
                raise SystemExit(f'FAIL the engine closed the channel after {len(data)} of {size} bytes')
            data += more
        return data

    def receive(self):
        header = self.exactly(8)
        if header[:3] != b'AE\x01':
            raise SystemExit(f'FAIL not a frame: {header!r}')
        kind, size = struct.unpack('<BI', header[3:])
        payload = self.exactly(size)
        if struct.unpack('<Q', payload[:8])[0] != EPOCH:
            raise SystemExit('FAIL a frame has another epoch')
        return kind, payload[8:]

    def processes(self):
        found = {}
        for entry in pathlib.Path('/proc').iterdir():
            try:
                if entry.name.isdigit() and os.getsid(int(entry.name)) == self.process.pid:
                    found[int(entry.name)] = (entry / 'cmdline').read_bytes().replace(b'\0', b' ').decode()
            except (ProcessLookupError, FileNotFoundError):
                pass
        return found

    def holders(self, processes):
        held = {}
        for pid in processes:
            descriptors = open_descriptors(pid)
            if self.channel in descriptors.values():
                held[pid] = sorted(number for number, target in descriptors.items() if target == self.channel)
        return held

    def keeps_the_channel_to_itself(self):
        processes = self.processes()
        held = self.holders(processes)
        own = open_descriptors(self.process.pid)
        check(own, 'the engine is still running')
        children = [command for pid, command in processes.items() if pid != self.process.pid]
        check(any('--type=renderer' in command for command in children), f'a renderer is among its {len(children)} children')
        check(own.get(0) == '/dev/null', 'stdin is /dev/null, not the channel')
        check(list(held) == [self.process.pid] and min(held[self.process.pid]) > 2, f'only the engine itself holds the channel {held}')

    def exits(self, what):
        try:
            code = self.process.wait(SECONDS)
        except subprocess.TimeoutExpired:
            raise SystemExit(f'FAIL {what}: still running after {SECONDS} s')
        check(code == 0, f'{what} (exit {code})')

    def close(self):
        self.shell.close()
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()


def serves_the_shell(engine, sizes, address):
    check(engine.receive() == (READY, b''), 'Ready comes first')
    engine.send(1, struct.pack('<Q', 99))
    check(engine.receive() == (HEARTBEAT_ACK, struct.pack('<Q', 99)), 'a heartbeat is answered')
    engine.command(1, 2, 3, struct.pack('<IIf', 1280, 800, 2.0))
    check(engine.receive() == (COMMAND_ACK, struct.pack('<Q', 1)), 'a resize is acknowledged')
    engine.navigate(2, 3, address)
    check(engine.receive() == (COMMAND_ACK, struct.pack('<Q', 2)), 'a navigation is acknowledged')
    committed = struct.pack('<QI', 3, len(address)) + address.encode()
    check(engine.receive() == (COMMITTED, committed), 'the committed address is reported')
    size = sizes.get(timeout=SECONDS)
    check(size == '640x400', f'the page is laid out at the size over the scale ({size})')
    engine.keeps_the_channel_to_itself()
    engine.send(77, b'later version')
    engine.navigate(3, 3, 'chrome://crash/')
    check(engine.receive() == (COMMAND_ACK, struct.pack('<Q', 3)), 'an unknown kind is skipped, a debug address only acknowledged')
    engine.command(4, 3, 3)
    check(engine.receive() == (COMMAND_ACK, struct.pack('<Q', 4)), 'a close is acknowledged')
    engine.send(3)
    engine.exits('Shutdown quits the engine')


def main():
    if len(sys.argv) != 2 or sys.argv[1] in ('-h', '--help'):
        raise SystemExit(__doc__)
    program = str(pathlib.Path(sys.argv[1]).resolve())
    sizes = queue.Queue()
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Page, sizes))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    address = f'http://127.0.0.1:{server.server_port}/'
    with tempfile.TemporaryDirectory(prefix='ardia-oop-', ignore_cleanup_errors=True) as profile:
        def run(scenario, **options):
            engine = Engine(program, profile, **options)
            try:
                scenario(engine)
            finally:
                engine.close()

        def shell_goes_away(engine):
            engine.receive()
            engine.shell.shutdown(socket.SHUT_WR)
            engine.exits('a closed channel quits the engine')

        def oversized(engine):
            engine.receive()
            engine.shell.sendall(b'AE\x01\x01' + struct.pack('<I', 65537))
            engine.exits('an oversized frame quits the engine')

        def stops_listening(engine):
            engine.receive()
            engine.shell.shutdown(socket.SHUT_RD)
            engine.send(1, struct.pack('<Q', 1))
            engine.exits('a shell that stops listening quits the engine')

        def no_epoch(engine):
            engine.exits('an engine with no epoch quits')
            check(engine.shell.recv(1) == b'', 'and sends nothing')

        run(lambda engine: serves_the_shell(engine, sizes, address))
        run(shell_goes_away)
        run(oversized)
        run(stops_listening)
        run(no_epoch, epoch=None)
        run(no_epoch, epoch='0')


if __name__ == '__main__':
    main()
