from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

WIN = Path(__file__).resolve().parents[1] / 'src/ardia/win'
CALL_PATHS = ('api.cc', 'host.cc', 'page_links.cc', 'page_links_peek.cc', 'page_links_session.cc', 'tab_calls.cc')
FILE_CALL = re.compile(
    r'\b(?:_?w?f?s?open(?:_s)?|_wfsopen|_wfopen_s|fopen(?:_s)?|WriteLaunchLog|AppendToLaunchLog|'
    r'(?:Create|Move|Copy|Delete|Replace|Flush|Read|Write|Find(?:First|Next)|Get|Set)(?:File|Directory)\w*|RemoveDirectory\w*|'
    r'(?:Path|Directory)Exists|PathIs(?:Writable|Readable)|DeletePathRecursively|AppendToFile|WriteFileAtomically|'
    r'CreateTemporaryFile\w*|CreateNewTempDirectory|SHFileOperation\w*)\s*\(|'
    r'\bstd::w?[io]?fstream\b|\bbase::File(?:Enumerator)?\s+\w+\s*[({]|\bstd::filesystem::')
NAMED = ('::CreateDirectoryW(a, b)', 'base::CreateDirectory(a)', '::CreateFileW(a)', 'CreateFileA(a)', '::GetFileAttributesW(a)',
         '::CopyFileW(a, b, c)', '::MoveFileExW(a, b, c)', '::DeleteFileW(a)', '::ReadFile(a)', '::WriteFile(a)',
         '::FlushFileBuffers(a)', '::FindFirstFileW(a, b)', '::RemoveDirectoryW(a)', 'base::PathExists(a)',
         'base::DirectoryExists(a)', 'base::AppendToFile(a, b)', 'base::ReadFileToStringWithMaxSize(a, b, c)',
         'base::ImportantFileWriter::WriteFileAtomically(a, b)', 'base::DeletePathRecursively(a)', '_wfsopen(a, b, c)',
         '_wfopen_s(a, b, c)', 'fopen(a, b)', 'std::ofstream f(a)', 'std::wifstream f(a)', 'base::File f(a, b)',
         'std::filesystem::exists(a)', 'WriteLaunchLog(a)')

FIXTURE = r"""
#include <cassert>
#include <functional>
#include <iostream>
#include <string>
#include <tuple>
#include <utility>
#include <vector>

#define FROM_HERE 0

bool g_test_instance = true;
bool g_pool = true;
int g_runners = 0;
std::vector<std::function<void()>> g_posted;
std::vector<std::pair<std::wstring, std::string>> g_written;
std::wstring g_asked = L"asked.log";

namespace ardiacore {
bool TestInstance() { return g_test_instance; }
}

template <typename T>
using scoped_refptr = T*;

namespace base {
struct MayBlock {};
enum class TaskPriority { USER_VISIBLE };
enum class TaskShutdownBehavior { BLOCK_SHUTDOWN };
struct SequencedTaskRunner {
  void PostTask(int, std::function<void()> task) { g_posted.push_back(std::move(task)); }
};
struct ThreadPoolInstance {
  static ThreadPoolInstance* Get() {
    static ThreadPoolInstance pool;
    return g_pool ? &pool : nullptr;
  }
};
struct ThreadPool {
  static SequencedTaskRunner* CreateSequencedTaskRunner(std::tuple<MayBlock, TaskPriority, TaskShutdownBehavior>) {
    static SequencedTaskRunner runner;
    ++g_runners;
    return &runner;
  }
};
template <typename T>
struct NoDestructor {
  explicit NoDestructor(T made) : value(made) {}
  T& operator*() { return value; }
  T value;
};
template <typename F, typename... A>
std::function<void()> BindOnce(F function, A... args) {
  return [=] { function(args...); };
}
}

void AppendToLaunchLog(std::wstring path, const std::string& line) { g_written.emplace_back(path, line); }
std::wstring AskedLogFile() { return g_asked; }
void WriteLaunchLog(const std::string& line) { AppendToLaunchLog(AskedLogFile(), line); }
"""

MAIN = r"""
int main() {
  g_pool = false;
  NoteForTest("before the pool");
  assert(g_written.size() == 1 && g_posted.empty());
  g_pool = true;
  NoteForTest("host call");
  g_asked = L"later.log";
  NoteForTest("host answered");
  assert(g_written.size() == 1 && "a call waits for no file");
  assert(g_posted.size() == 2 && g_runners == 1);
  for (auto& task : g_posted) task();
  assert(g_written.size() == 3);
  assert(g_written[1] == std::make_pair(std::wstring(L"asked.log"), std::string("host call")));
  assert(g_written[2] == std::make_pair(std::wstring(L"later.log"), std::string("host answered")));
  g_test_instance = false;
  NoteForTest("not a test");
  assert(g_written.size() == 3 && g_posted.size() == 2);
  std::cout << "ok\n";
}
"""


class TestLogTests(unittest.TestCase):
    def test_a_note_never_makes_its_caller_wait_for_a_file(self):
        source = (WIN / 'main.cc').read_text()
        start = source.index('void NoteForTest(')
        note = source[start:source.index('\n}\n', start) + 3]
        compiler = shutil.which('c++')
        self.assertTrue(compiler, 'a C++ compiler is needed')
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'note.cc'
            path.write_text(FIXTURE + note + MAIN)
            binary = Path(folder) / 'note'
            built = subprocess.run([compiler, '-std=c++20', str(path), '-o', str(binary)], capture_output=True, text=True)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True)
            self.assertEqual((ran.returncode, ran.stdout), (0, 'ok\n'), ran.stderr)

    def test_the_files_that_answer_the_app_make_no_file_calls(self):
        found = [f'{name}: {match[0]}' for name in CALL_PATHS for match in FILE_CALL.finditer((WIN / name).read_text())]
        self.assertEqual(found, [])
        self.assertEqual([call for call in NAMED if not FILE_CALL.search(call)], [])


if __name__ == '__main__':
    unittest.main()
