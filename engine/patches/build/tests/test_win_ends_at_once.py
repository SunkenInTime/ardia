from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
WINDOWS = REPO / 'scripts/windows/engine'
APP = WINDOWS / 'src/ardia/win'
NAME = 'chromium-win-ends-at-once.patch'
COMPILER = shutil.which('clang++') or shutil.which('g++')

WINDOWS_H = r'''
#pragma once
#include <cstdint>
#include <map>
#include <vector>
using BOOL = int;
using DWORD = std::uint32_t;
using LONG = std::int32_t;
using HANDLE = void*;
constexpr BOOL FALSE = 0;
constexpr DWORD THREAD_SET_LIMITED_INFORMATION = 0x0400;
constexpr DWORD THREAD_QUERY_LIMITED_INFORMATION = 0x0800;
constexpr DWORD IDLE_PRIORITY_CLASS = 0x40;
constexpr DWORD BELOW_NORMAL_PRIORITY_CLASS = 0x4000;
constexpr DWORD NORMAL_PRIORITY_CLASS = 0x20;
constexpr DWORD ABOVE_NORMAL_PRIORITY_CLASS = 0x8000;
constexpr DWORD HIGH_PRIORITY_CLASS = 0x80;
constexpr DWORD REALTIME_PRIORITY_CLASS = 0x100;
constexpr int THREAD_PRIORITY_NORMAL = 0;
inline const HANDLE INVALID_HANDLE_VALUE = reinterpret_cast<HANDLE>(-1);
struct Thread {
  DWORD id;
  DWORD process;
  LONG base;
  bool refuses = false;
  DWORD opened_process = 0;
};
inline std::vector<Thread> threads;
inline std::map<DWORD, int> raised;
inline int open_handles = 0;
inline bool no_snapshot = false;
inline std::size_t next_thread = 0;
inline DWORD priority_class = NORMAL_PRIORITY_CLASS;
inline DWORD GetCurrentProcessId() { return 7; }
inline HANDLE GetCurrentProcess() { return INVALID_HANDLE_VALUE; }
inline DWORD GetPriorityClass(HANDLE) { return priority_class; }
inline HANDLE OpenThread(DWORD access, BOOL, DWORD id) {
  if (access != (THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION)) return nullptr;
  for (const Thread& thread : threads) {
    if (thread.id == id && !thread.refuses) {
      ++open_handles;
      return reinterpret_cast<HANDLE>(static_cast<std::uintptr_t>(id));
    }
  }
  return nullptr;
}
inline DWORD GetProcessIdOfThread(HANDLE handle) {
  for (const Thread& thread : threads) {
    if (thread.id == static_cast<DWORD>(reinterpret_cast<std::uintptr_t>(handle))) {
      return thread.opened_process ? thread.opened_process : thread.process;
    }
  }
  return 0;
}
inline BOOL SetThreadPriority(HANDLE thread, int priority) {
  raised[static_cast<DWORD>(reinterpret_cast<std::uintptr_t>(thread))] = priority;
  return 1;
}
inline BOOL CloseHandle(HANDLE) {
  --open_handles;
  return 1;
}
'''

TLHELP32_H = r'''
#pragma once
#include <windows.h>
constexpr DWORD TH32CS_SNAPTHREAD = 4;
struct THREADENTRY32 {
  DWORD dwSize;
  DWORD th32ThreadID;
  DWORD th32OwnerProcessID;
  LONG tpBasePri;
};
inline HANDLE CreateToolhelp32Snapshot(DWORD what, DWORD) {
  if (no_snapshot || what != TH32CS_SNAPTHREAD) return INVALID_HANDLE_VALUE;
  ++open_handles;
  return reinterpret_cast<HANDLE>(0x1000);
}
inline BOOL Thread32Next(HANDLE, THREADENTRY32* entry) {
  if (entry->dwSize != sizeof(THREADENTRY32) || next_thread >= threads.size()) return 0;
  const Thread& thread = threads[next_thread++];
  entry->th32ThreadID = thread.id;
  entry->th32OwnerProcessID = thread.process;
  entry->tpBasePri = thread.base;
  return 1;
}
inline BOOL Thread32First(HANDLE snapshot, THREADENTRY32* entry) {
  next_thread = 0;
  return Thread32Next(snapshot, entry);
}
'''

CHECKS = r'''
#include <windows.h>
#undef NDEBUG
#include <cassert>
#include "ardia/win/shutdown_threads.h"
int main() {
  const std::map<DWORD, int> none;
  ardia_win::RaiseLowThreadsForShutdown();
  assert(raised == none && open_handles == 0);
  threads = {{1, 7, 8}, {2, 7, 4}, {3, 9, 4}, {4, 7, 7, true}, {5, 7, 7}, {6, 7, 15}, {8, 7, 1}};
  ardia_win::RaiseLowThreadsForShutdown();
  assert((raised == std::map<DWORD, int>{{2, 0}, {5, 0}, {8, 0}}) && open_handles == 0);
  raised.clear();
  threads = {{1, 7, 4, false, 9}, {2, 7, 4}};
  ardia_win::RaiseLowThreadsForShutdown();
  assert((raised == std::map<DWORD, int>{{2, 0}}) && open_handles == 0);
  const std::map<DWORD, LONG> normal = {{IDLE_PRIORITY_CLASS, 4},         {BELOW_NORMAL_PRIORITY_CLASS, 6},
                                        {NORMAL_PRIORITY_CLASS, 8},       {ABOVE_NORMAL_PRIORITY_CLASS, 10},
                                        {HIGH_PRIORITY_CLASS, 13},        {REALTIME_PRIORITY_CLASS, 24},
                                        {0, 8}};
  for (const auto& [priority, base] : normal) {
    raised.clear();
    priority_class = priority;
    threads = {{1, 7, base - 1}, {2, 7, base}, {3, 7, base + 1}, {4, 7, 1}};
    ardia_win::RaiseLowThreadsForShutdown();
    assert((raised == std::map<DWORD, int>{{1, 0}, {4, 0}}) && open_handles == 0);
  }
  priority_class = NORMAL_PRIORITY_CLASS;
  raised.clear();
  no_snapshot = true;
  ardia_win::RaiseLowThreadsForShutdown();
  assert(raised == none && open_handles == 0);
}
'''


def live(text):
    code = re.sub(r'"(?:\\.|[^"\\\n])*"|//[^\n]*|/\*.*?\*/',
                  lambda found: '""' if found[0].startswith('"') else '', text, flags=re.S)
    kept, off = [], 0
    for line in code.splitlines(keepends=True):
        opens = re.match(r'\s*#\s*if', line)
        if off:
            off += 1 if opens else -1 if re.match(r'\s*#\s*endif\b', line) else 0
            if off == 1 and re.match(r'\s*#\s*(else|elif)\b', line):
                off = 0
        elif re.match(r'\s*#\s*if\s+0\b', line):
            off = 1
        else:
            kept.append(line)
    return ''.join(kept)


def before(function, call):
    code = ' '.join(function.split())
    found = re.search(rf'(?<=[;{{}}] ){re.escape(call)}', code)
    return code[:found.start()] if found else None


def always_reached(function, call):
    ahead = before(function, call)
    return ahead is not None and ahead.count('{') - ahead.count('}') == 1


def ways_out(function, call):
    ahead = before(function, call)
    guarded = re.findall(r'if \(((?:(?!if \()[^{}])*)\) \{(?: [^{};]+;)* return; \}', ahead)
    return guarded, len(re.findall(r'\breturn\b', ahead))


def body(text, start):
    text = text[text.index(start):]
    return text[:text.index('\n}\n')]


def new_text(path):
    text = (WINDOWS / 'patches' / NAME).read_text()
    part = text[text.index(f'+++ b/{path}\n'):].split('\n--- a/', 1)[0]
    return '\n'.join(line[1:] for line in part.splitlines()[1:] if line.startswith((' ', '+')))


class EndsAtOnceTests(unittest.TestCase):
    def test_the_windows_build_applies_it(self):
        self.assertIn(f'chromium {NAME}', (WINDOWS / 'series-win').read_text().splitlines())
        self.assertIn(NAME, (WINDOWS / 'accepted-patches.txt').read_text().splitlines())
        self.assertIn('"shutdown_threads.cc"', (APP / 'BUILD.gn').read_text())

    def test_every_hosted_shell_registers_it(self):
        main = live((APP / 'main.cc').read_text())
        register = 'g_ardia_win_raise_low_threads = &RaiseLowThreadsForShutdown;'
        install = 'InstallWinAgentHooks();'
        self.assertEqual(main.count('g_ardia_win_raise_low_threads ='), 1)
        for start, call, allowed in (
            ('void InstallWinAgentHooks() {', register, []),
            ('void BeforeWebUIChromeMain(base::CommandLine* command_line) {', install, []),
            ('void BeforeChromeMain() {', 'BeforeWebUIChromeMain(command_line);', ['!BrowserProcess(*command_line)']),
            ('void BeforeChromeMain() {', install, [
                '!BrowserProcess(*command_line)', 'webui',
                'command_line->HasSwitch(kHeadlessSwitch) || '
                '(!ardiacore::OutOfProcessEngine() && !install_static::ReactNativeAppLibraryBesideExe())']),
        ):
            with self.subTest(start=start, call=call):
                function = body(main, start)
                self.assertEqual(always_reached(function, call), not call.startswith('BeforeWebUI'))
                self.assertEqual(ways_out(function, call), (allowed, len(allowed)))

    def test_only_live_code_counts(self):
        call = 'Install();'
        for reached, code in (
            (True, 'void F() {\n  A("http://a");\n  Install();\n}'),
            (False, 'void F() {\n  // Install();\n}'),
            (False, 'void F() {\n  /* Install();\n  */ A();\n}'),
            (False, 'void F() {\n#if 0\n  Install();\n#endif\n}'),
            (False, 'void F() {\n#if 0\n#if A\n  B();\n#endif\n  Install();\n#endif\n}'),
            (True, 'void F() {\n#if 0\n#ifdef A\n  B();\n#endif\n#endif\n  Install();\n}'),
            (True, 'void F() {\n#if 0\n  A();\n#else\n  Install();\n#endif\n}'),
            (True, 'void F() {\n  A("}");\n  Install();\n}'),
            (False, 'void F() {\n  if (a) {\n    A("}");\n    Install();\n  }\n}'),
            (False, 'void F() {\n  A("; Install();");\n}'),
            (False, 'void F() {\n  if (a) {\n    Install();\n  }\n}'),
            (False, 'void F() {\n  NotInstall();\n}'),
        ):
            with self.subTest(code):
                self.assertEqual(always_reached(live(code), call), reached)
        early = 'void F() {\n  if (a) {\n    B();\n    return;\n  }\n  return;\n  Install();\n}'
        self.assertEqual(ways_out(early, call), (['a'], 2))
        quoted = 'void F() {\n  A("return");\n  Install();\n}'
        self.assertEqual(ways_out(live(quoted), call), ([], 0))

    def test_every_way_out_raises_the_threads_first(self):
        call = 'g_ardia_win_raise_low_threads();'
        for path in ('application_lifetime_desktop.cc', 'browser_shutdown.cc'):
            self.assertEqual(live(new_text(f'chrome/browser/lifetime/{path}')).count(call), 1)
        sign_out = new_text('chrome/browser/lifetime/application_lifetime_desktop.cc')
        self.assertLess(sign_out.index('SetShouldCrashOnProcessDetach(false);'), sign_out.index(call))
        self.assertLess(sign_out.index(call), sign_out.index('On Windows 7 and later'))
        start = new_text('chrome/browser/lifetime/browser_shutdown.cc')
        self.assertLess(start.index('g_shutdown_started = new'), start.index(call))
        self.assertLess(start.index(call), start.index('Start flushing cookies'))
        main = live((APP / 'main.cc').read_text())
        quit_end = body(main, 'void AfterChromeMain(')
        self.assertLess(quit_end.index('RaiseLowThreadsForShutdown();'), quit_end.index('TerminateCurrentProcessImmediately('))

    @unittest.skipUnless(COMPILER, 'needs a C++ compiler')
    def test_only_the_process_s_own_low_threads_are_raised(self):
        with tempfile.TemporaryDirectory(prefix='ardia-ends-at-once-') as folder:
            root = Path(folder)
            (root / 'windows.h').write_text(WINDOWS_H)
            (root / 'tlhelp32.h').write_text(TLHELP32_H)
            (root / 'checks.cc').write_text(CHECKS)
            binary = root / 'checks'
            subprocess.run([COMPILER, '-std=c++20', '-Wall', '-Werror', '-I', str(root), '-I', str(WINDOWS / 'src'),
                            str(root / 'checks.cc'), str(APP / 'shutdown_threads.cc'), '-o', str(binary)], check=True)
            subprocess.run([str(binary)], check=True, timeout=10)


if __name__ == '__main__':
    unittest.main()
