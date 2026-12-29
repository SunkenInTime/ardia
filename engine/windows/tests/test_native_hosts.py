from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[1]
HEADER = (ROOT / 'src/ardia/win/native_hosts.h').read_text()
PATCH = (ROOT / 'patches/chromium-win-native-hosts-end.patch').read_text()


def added(path):
    part = PATCH[PATCH.index(f'+++ b/{path}\n'):].split('\n--- a/', 1)[0]
    return '\n'.join(line[1:] for line in part.splitlines() if line.startswith('+') and not line.startswith('+++'))


class NativeHostsTests(unittest.TestCase):
    def test_the_early_start_knows_the_helper_by_the_same_name(self):
        name = re.search(r'kProcessType\[\] = "([^"]+)"', HEADER)[1]
        self.assertIn(f'kNativeHostsEnd[] = L"{name}"', added('chrome/install_static/install_util.cc'))

    def test_the_installer_takes_the_helper_for_no_running_ardia(self):
        command = HEADER[HEADER.index('const std::wstring command ='):]
        self.assertTrue(command[:command.index('kProcessType')].endswith('L"\\" --type=" + Wide('))

    def test_a_running_browser_and_a_quit_both_end_hosts(self):
        host = added('chrome/browser/extensions/api/messaging/native_message_process_host.cc')
        self.assertIn('native_hosts::End(process.Handle())', host)
        self.assertIn('StartedHosts().Add(process_.Handle())', host)
        self.assertIn('NativeMessageProcessHost::EndHostsAfterQuit()', added('chrome/browser/chrome_content_browser_client.cc'))


if __name__ == '__main__':
    unittest.main()
