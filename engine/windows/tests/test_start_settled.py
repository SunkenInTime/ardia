from pathlib import Path
import re
import unittest

WIN = Path(__file__).resolve().parents[1] / 'src/ardia/win'
WAITS = 'MarkStartSettledBeforeQuit()'


def read(name):
    return (WIN / name).read_text()


def function(source, signature):
    start = source.index(signature)
    return source[start:source.index('\n}', start) + 2]


class StartSettledTests(unittest.TestCase):
    def test_only_a_quit_waits_for_the_file(self):
        callers = {str(path.relative_to(WIN)): path.read_text().count(WAITS + ';')
                   for path in WIN.rglob('*.cc') if WAITS in path.read_text() and path.name != 'launch_guard.cc'}
        self.assertEqual(callers, {'main.cc': 2, 'webui/webui_shell.cc': 2})
        main = read('main.cc')
        self.assertIn(WAITS, function(main, 'void QuitApp()'))
        self.assertIn(WAITS, function(main, 'void FailStart('))
        shell = read('webui/webui_shell.cc')
        for signature, leaves in (('void RefuseMissingBundle()', 'QuitApp()'),
                                  ('void RefuseIncompleteMigration(', 'QuitAppWithExitCode(')):
            refuse = function(shell, signature)
            self.assertLess(refuse.index(WAITS), refuse.index(leaves))

    def test_every_caller_says_whether_it_waits(self):
        names = {name for path in WIN.rglob('*') if path.suffix in ('.cc', '.h')
                 for name in re.findall(r'\bMarkStartSettled\w*', path.read_text())}
        self.assertEqual(names, {'MarkStartSettledBeforeQuit', 'MarkStartSettledOnWorker'})
        serve = function(read('main.cc'), '    if (ardia::StartIpcHost(').split('return;')[0]
        self.assertIn('MarkStartSettledOnWorker();', serve)

    def test_the_main_thread_has_to_live_for_15_seconds_and_a_worker_writes(self):
        self.assertRegex(read('main.cc'), re.compile(
            r'base::SequencedTaskRunner::GetCurrentDefault\(\)->PostDelayedTask\(\s*FROM_HERE, '
            r'base::BindOnce\(&MarkStartSettledOnWorker\),\s*base::Seconds\(kStartSettlesAfterSeconds\)\)'))
        self.assertIn('MarkStartSettledOnWorker();', read('webui/webui_host_calls.cc'))

    def test_the_worker_is_never_a_low_priority_one_and_ends_before_the_browser(self):
        worker = function(read('launch_guard.cc'), 'void MarkStartSettledOnWorker()')
        self.assertIn('base::ThreadPool::PostTask(', worker)
        self.assertIn('base::TaskPriority::USER_VISIBLE', worker)
        self.assertIn('base::TaskShutdownBehavior::BLOCK_SHUTDOWN', worker)
        self.assertNotIn('Write', worker)

    def test_every_later_write_goes_through_the_one_gate(self):
        guard = read('launch_guard.cc')
        self.assertEqual(len(re.findall(r'WriteUnfinishedStarts\([^;{]*;', guard)), 2)
        self.assertIn('start_settled.Finish(', function(guard, 'void SettleStart('))
        self.assertIn('WriteUnfinishedStarts(starts, next);', function(guard, 'void GuardBrowserLaunch('))


if __name__ == '__main__':
    unittest.main()
