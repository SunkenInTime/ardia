import contextlib
import io
import os
import pathlib
import select
import signal
import sys
import tempfile
import unittest
from unittest import mock
import out_of_process_engine

ENGINE = f'''#!{sys.executable}
import os, signal, subprocess, sys
fault = os.environ.get('FAULT', '')
passing = os.open(os.devnull, os.O_RDONLY)
channel = os.dup(0)
renderer = subprocess.Popen([sys.executable, '-c', 'import sys; print(flush=True); sys.stdin.read()', '--type=renderer'],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, pass_fds=[channel] if fault == 'child' else [])
renderer.stdout.readline()
if fault != '0':
    os.dup2(os.open(os.devnull, os.O_RDWR), 0)
if fault in ('1', '2'):
    os.dup2(channel, int(fault))
if fault == 'none':
    os.close(channel)
    signal.pause()
os.write(channel, bytes([passing]))
os.read(channel, 1)
os.close(passing)
os.write(channel, b'x')
signal.pause()
'''


@unittest.skipUnless(sys.platform == 'linux', 'reads /proc')
class ChannelHolderTests(unittest.TestCase):
    def start(self, fault=''):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        program = pathlib.Path(directory.name) / 'engine'
        program.write_text(ENGINE)
        program.chmod(0o755)
        with mock.patch.dict(os.environ, FAULT=fault):
            engine = out_of_process_engine.Engine(str(program), directory.name)
        self.addCleanup(engine.close)
        self.passing = engine.shell.recv(1)
        return engine

    def check(self, engine):
        with contextlib.redirect_stdout(io.StringIO()):
            engine.keeps_the_channel_to_itself()

    def check_while(self, engine, pid, number, happens):
        read = os.readlink
        happened = []

        def readlink(link):
            if str(link) == f'/proc/{pid}/fd/{number}' and not happened:
                happened.append(link)
                happens()
            return read(link)

        try:
            with mock.patch.object(os, 'readlink', readlink):
                self.check(engine)
        finally:
            self.assertTrue(happened)

    def end(self, pid):
        watch = os.pidfd_open(pid)
        self.addCleanup(os.close, watch)
        os.kill(pid, signal.SIGKILL)
        self.assertTrue(select.select([watch], [], [], out_of_process_engine.SECONDS)[0])

    def test_an_engine_that_keeps_the_channel_to_itself_passes(self):
        self.check(self.start())

    def test_a_file_the_engine_closes_during_the_check_is_skipped(self):
        engine = self.start()

        def close():
            engine.shell.sendall(b'x')
            self.assertEqual(engine.shell.recv(1), b'x')

        self.check_while(engine, engine.process.pid, self.passing[0], close)

    def test_a_child_that_exits_during_the_check_is_skipped(self):
        engine = self.start()
        renderer = next(pid for pid in engine.processes() if pid != engine.process.pid)
        self.check_while(engine, renderer, 0, lambda: self.end(renderer))

    def test_a_process_that_is_gone_holds_nothing(self):
        engine = self.start()
        engine.process.kill()
        engine.process.wait()
        self.assertEqual(engine.holders([engine.process.pid]), {})

    def test_only_a_running_process_has_to_be_readable(self):
        engine = self.start()
        pid = engine.process.pid

        def refuse(*ends):
            def readlink(link):
                for end in ends:
                    end()
                raise PermissionError
            return mock.patch.object(os, 'readlink', readlink)

        with refuse(), self.assertRaises(PermissionError):
            engine.holders([pid])
        with refuse(lambda: self.end(pid)):
            self.assertEqual(engine.holders([pid]), {})
        engine = self.start()
        pid = engine.process.pid
        with refuse(lambda: self.end(pid), engine.process.wait):
            self.assertEqual(engine.holders([pid]), {})

    def test_an_engine_that_exits_during_the_check_is_named(self):
        for order in (min, max):
            with self.subTest(order=order.__name__):
                engine = self.start()
                pid = engine.process.pid
                number = order(out_of_process_engine.open_descriptors(pid))
                with self.assertRaisesRegex(SystemExit, 'FAIL the engine is still running'):
                    self.check_while(engine, pid, number, lambda: self.end(pid))

    def test_a_channel_nobody_a_child_or_a_standard_stream_holds_fails(self):
        for fault, message in {'none': r'holds the channel \{\}', 'child': r'holds the channel \{\d+: .*, \d+: ',
                               '0': 'stdin is /dev/null', '1': r'holds the channel \{\d+: \[1, ',
                               '2': r'holds the channel \{\d+: \[2, '}.items():
            with self.subTest(fault=fault), self.assertRaisesRegex(SystemExit, message):
                self.check(self.start(fault))


if __name__ == '__main__':
    unittest.main()
