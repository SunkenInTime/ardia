from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]

FIXTURE = r"""
#include <cwchar>
#include <iostream>
#include <iterator>
namespace base { struct CommandLine { bool switches; }; }
unsigned long g_data_dir_length;
bool g_webui;
unsigned long GetEnvironmentVariableW(const wchar_t* name, wchar_t*, unsigned long) {
  return std::wcscmp(name, L"ARDIA_DATA_DIR") == 0 ? g_data_dir_length : 0;
}
bool ContainsNonFastStartFlag(const base::CommandLine& command_line) { return command_line.switches; }
bool IsWebUIShellSelectedForUserDataDirectory() { return g_webui; }
"""

MAIN = r"""
  return true;
}
int main() {
  for (unsigned long length : {0ul, 1ul, 24ul})
    for (bool webui : {false, true})
      for (bool switches : {false, true}) {
        g_data_dir_length = length;
        g_webui = webui;
        std::cout << AttemptFastNotify({switches});
      }
}
"""


def lines_before_the_search():
    text = (ROOT / 'patches/chromium-win-data-dir-picks-profile.patch').read_text()
    section = text.split('--- a/chrome/app/chrome_exe_main_win.cc\n', 1)[1].split('\n--- a/', 1)[0]
    lines = [line[1:] for line in section.splitlines() if line[:1] in (' ', '+') and not line.startswith('+++')]
    start = next(at for at, line in enumerate(lines) if line.startswith('bool AttemptFastNotify('))
    end = next(at for at, line in enumerate(lines) if 'user_data_dir;' in line)
    return '\n'.join(lines[start:end])


@unittest.skipUnless(shutil.which('c++'), 'needs a C++ compiler')
class DataDirStart(unittest.TestCase):
    def test_only_a_plain_start_without_its_own_data_folder_may_join_the_ardia_that_is_open(self):
        with tempfile.TemporaryDirectory() as folder:
            source, program = Path(folder) / 'start.cc', Path(folder) / 'start'
            source.write_text(FIXTURE + lines_before_the_search() + MAIN)
            built = subprocess.run(['c++', '-std=c++20', str(source), '-o', str(program)], capture_output=True, text=True)
            self.assertEqual(built.returncode, 0, built.stderr)
            answers = subprocess.run([str(program)], capture_output=True, text=True, check=True).stdout
        self.assertEqual(answers, '1000' + '0000' + '0000')


if __name__ == '__main__':
    unittest.main()
