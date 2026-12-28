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
using ULONGLONG = std::uint64_t;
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
constexpr DWORD WAIT_OBJECT_0 = 0;
constexpr DWORD WAIT_TIMEOUT = 258;
inline const HANDLE INVALID_HANDLE_VALUE = reinterpret_cast<HANDLE>(-1);
struct Thread {
  DWORD id;
  DWORD process;
  LONG base;
  bool refuses = false;
  DWORD opened_process = 0;
  int lowers_again = 0;
};
inline std::vector<Thread> threads;
inline std::map<DWORD, int> raised;
inline int open_handles = 0;
inline bool no_snapshot = false;
inline std::size_t next_thread = 0;
inline DWORD priority_class = NORMAL_PRIORITY_CLASS;
inline DWORD GetCurrentProcessId() { return 7; }
inline HANDLE GetCurrentProcess() { return INVALID_HANDLE_VALUE; }
inline DWORD other_class = NORMAL_PRIORITY_CLASS;
inline const HANDLE other_process = reinterpret_cast<HANDLE>(0x2000);
inline ULONGLONG now = 0;
inline ULONGLONG first_raise = ~0ull;
inline ULONGLONG exits_at = ~0ull;
inline ULONGLONG exited = ~0ull;
inline bool no_duplicate = false;
inline bool no_thread = false;
inline int keepers = 0;
inline int thread_priority = 0;
constexpr DWORD DUPLICATE_SAME_ACCESS = 2;
constexpr int THREAD_PRIORITY_HIGHEST = 2;
#define WINAPI
inline BOOL DuplicateHandle(HANDLE, HANDLE from, HANDLE, HANDLE* to, DWORD, BOOL, DWORD how) {
  if (no_duplicate || how != DUPLICATE_SAME_ACCESS) return 0;
  ++open_handles;
  *to = from;
  return 1;
}
using LPTHREAD_START_ROUTINE = DWORD (*)(void*);
inline LPTHREAD_START_ROUTINE later = nullptr;
inline void* later_with = nullptr;
inline bool runs_later = false;
inline HANDLE CreateThread(void*, std::size_t, LPTHREAD_START_ROUTINE run, void* with, DWORD, DWORD*) {
  if (no_thread) return nullptr;
  ++open_handles;
  ++keepers;
  if (runs_later) {
    later = run;
    later_with = with;
  } else {
    run(with);
  }
  return reinterpret_cast<HANDLE>(0x3000);
}
struct Process {
  DWORD id;
  DWORD parent;
  const wchar_t* program;
  DWORD of_class;
  ULONGLONG started;
  bool refuses = false;
  bool keeps_class = false;
};
inline std::vector<Process> processes;
inline Process* Find(HANDLE handle) {
  for (Process& process : processes) {
    if (handle == reinterpret_cast<HANDLE>(static_cast<std::uintptr_t>(0x4000 + process.id))) return &process;
  }
  return nullptr;
}
inline DWORD ClassOf(DWORD id) {
  for (const Process& process : processes) {
    if (process.id == id && id != 7) return process.of_class;
  }
  return id == 9 ? other_class : priority_class;
}
constexpr DWORD PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;
constexpr DWORD PROCESS_SET_INFORMATION = 0x0200;
struct FILETIME {
  DWORD dwLowDateTime;
  DWORD dwHighDateTime;
};
inline bool no_times = false;
inline DWORD replaced_when_opened = 0;
inline void (*when_opened)() = nullptr;
inline BOOL GetProcessTimes(HANDLE process, FILETIME* started, FILETIME*, FILETIME*, FILETIME*) {
  if (no_times) return 0;
  const Process* found = Find(process);
  const ULONGLONG at = found ? found->started : 0x1'0000'0005;
  *started = {static_cast<DWORD>(at), static_cast<DWORD>(at >> 32)};
  return 1;
}
inline HANDLE OpenProcess(DWORD access, BOOL, DWORD id) {
  if (access != (PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION)) return nullptr;
  for (Process& process : processes) {
    if (process.id == id && !process.refuses) {
      if (when_opened) when_opened();
      if (id == replaced_when_opened) process = {id, 1, L"notepad.exe", process.of_class, process.started + 1};
      ++open_handles;
      return reinterpret_cast<HANDLE>(static_cast<std::uintptr_t>(0x4000 + id));
    }
  }
  return nullptr;
}
inline DWORD GetPriorityClass(HANDLE process) {
  const Process* found = Find(process);
  return found ? found->of_class : process == other_process ? other_class : priority_class;
}
inline DWORD GetProcessId(HANDLE process) { return Find(process) ? Find(process)->id : process == other_process ? 9 : process == GetCurrentProcess() ? 7 : 0; }
inline LONG Normal(DWORD process) {
  switch (ClassOf(process)) {
    case IDLE_PRIORITY_CLASS: return 4;
    case BELOW_NORMAL_PRIORITY_CLASS: return 6;
    case ABOVE_NORMAL_PRIORITY_CLASS: return 10;
    case HIGH_PRIORITY_CLASS: return 13;
    case REALTIME_PRIORITY_CLASS: return 24;
    default: return 8;
  }
}
inline bool no_class = false;
inline BOOL SetPriorityClass(HANDLE process, DWORD to) {
  Process* found = Find(process);
  if (no_class || (found ? found->keeps_class : process != GetCurrentProcess())) return 0;
  const DWORD id = found ? found->id : 7;
  if (first_raise == ~0ull) first_raise = now;
  const LONG before = Normal(id);
  (found ? found->of_class : priority_class) = to;
  for (Thread& thread : threads) {
    if (thread.process == id) thread.base += Normal(id) - before;
  }
  return 1;
}
inline ULONGLONG GetTickCount64() { return now; }
inline bool AnyLow(DWORD process) {
  for (const Thread& thread : threads) {
    if (thread.process == process && thread.base < Normal(process) && !thread.refuses) return true;
  }
  return false;
}
inline void Turn(ULONGLONG ms) {
  now += ms;
  for (Thread& thread : threads) {
    if (thread.lowers_again > 0 && thread.base >= Normal(thread.process)) {
      --thread.lowers_again;
      thread.base = Normal(thread.process) - 2;
    }
  }
}
inline void Sleep(DWORD ms) { Turn(ms); }
constexpr BOOL TRUE = 1;
inline const HANDLE an_event = reinterpret_cast<HANDLE>(0x5000);
inline bool no_event = false;
inline bool event_set = false;
inline void (*ends)() = nullptr;
inline ULONGLONG set_at = ~0ull;
inline HANDLE CreateEventW(void*, BOOL by_hand, BOOL already, const wchar_t*) {
  if (no_event || !by_hand || already) return nullptr;
  event_set = false;
  ++open_handles;
  return an_event;
}
inline BOOL SetEvent(HANDLE event) {
  if (event == an_event) event_set = true;
  return 1;
}
inline DWORD WaitForSingleObject(HANDLE process, DWORD ms) {
  if (process == GetCurrentProcess()) {
    Turn(ms);
    return WAIT_TIMEOUT;
  }
  if (process == an_event) {
    if (!event_set && now + ms >= set_at) {
      now = now > set_at ? now : set_at;
      set_at = ~0ull;
      ends();
    }
    if (event_set) return WAIT_OBJECT_0;
    Turn(ms);
    return WAIT_TIMEOUT;
  }
  if (process != other_process) return ~0u;
  if (now + ms >= exits_at && !AnyLow(9)) {
    now = now > exits_at ? now : exits_at;
    exited = now;
    std::erase_if(threads, [](const Thread& thread) { return thread.process == 9; });
    threads.push_back({50, 9, 4});
    return WAIT_OBJECT_0;
  }
  Turn(ms);
  return WAIT_TIMEOUT;
}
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
  const DWORD id = static_cast<DWORD>(reinterpret_cast<std::uintptr_t>(thread));
  if (id == 0x3000) {
    thread_priority = priority;
    return 1;
  }
  raised[id] = priority;
  if (first_raise == ~0ull) first_raise = now;
  for (Thread& one : threads) {
    if (one.id == id) one.base = Normal(one.process) + priority;
  }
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
#include <cwchar>
constexpr DWORD TH32CS_SNAPTHREAD = 4;
constexpr DWORD TH32CS_SNAPPROCESS = 2;
struct THREADENTRY32 {
  DWORD dwSize;
  DWORD th32ThreadID;
  DWORD th32OwnerProcessID;
  LONG tpBasePri;
};
inline HANDLE CreateToolhelp32Snapshot(DWORD what, DWORD) {
  if (no_snapshot || (what != TH32CS_SNAPTHREAD && what != TH32CS_SNAPPROCESS)) return INVALID_HANDLE_VALUE;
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
struct PROCESSENTRY32W {
  DWORD dwSize;
  DWORD th32ProcessID;
  DWORD th32ParentProcessID;
  wchar_t szExeFile[260];
};
inline std::size_t next_process = 0;
inline BOOL Process32NextW(HANDLE, PROCESSENTRY32W* entry) {
  if (entry->dwSize != sizeof(PROCESSENTRY32W) || next_process >= processes.size()) return 0;
  const Process& process = processes[next_process++];
  entry->th32ProcessID = process.id;
  entry->th32ParentProcessID = process.parent;
  std::wcscpy(entry->szExeFile, process.program);
  return 1;
}
inline BOOL Process32FirstW(HANDLE snapshot, PROCESSENTRY32W* entry) {
  next_process = 0;
  return Process32NextW(snapshot, entry);
}
'''

CHECKS = r'''
#include <windows.h>
#undef NDEBUG
#include <cassert>
#include "ardia/win/shutdown_threads.h"
int main() {
  const std::map<DWORD, int> none;
  threads = {{1, 7, 8}, {2, 7, 7, false, 0, 3}, {3, 9, 4}};
  ardia_win::RaiseLowThreadsForShutdown();
  assert(keepers == 1 && now >= 30'000 && !AnyLow(7) && AnyLow(9) && threads[1].lowers_again == 0 && open_handles == 0);
  now = 0;
  raised.clear();
  threads.clear();
  ardia_win::RaiseLowThreadsForShutdown();
  assert(raised == none && open_handles == 0 && now == 0 && keepers == 1 && "a second call raises, but starts no second thread");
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
  ardia_win::RaiseLowThreadsUntilNoneIsLeft();
  assert(raised == none && open_handles == 0 && now == 0);
  no_snapshot = false;

  for (int first = 0; first <= 3; ++first) {
    for (int second = 0; second <= 3; ++second) {
      for (LONG base : {4, 6, 8}) {
        for (bool class_fails : {false, true}) {
          now = 0;
          no_class = class_fails;
          priority_class = NORMAL_PRIORITY_CLASS;
          threads = {{1, 7, base, false, 0, first}, {2, 7, 4, false, 0, second}, {3, 7, 4, true}, {4, 9, 4}};
          ardia_win::RaiseLowThreadsUntilNoneIsLeft();
          assert(!AnyLow(7) && AnyLow(9) && now <= 10 && open_handles == 0);
          if (class_fails) continue;
          threads[0].lowers_again = threads[1].lowers_again = 1;
          Turn(0);
          assert(AnyLow(7) && threads[0].base > 8 && threads[1].base > 8 && "a thread that lowers itself after the last look still gets its turn");
        }
      }
    }
  }
  no_class = false;
  now = 0;
  priority_class = NORMAL_PRIORITY_CLASS;
  threads = {{1, 7, 4, false, 0, 1 << 30}};
  ardia_win::RaiseLowThreadsUntilNoneIsLeft();
  assert(now == 200 && "a thread that keeps lowering itself can't hold up the end");

  priority_class = NORMAL_PRIORITY_CLASS;
  for (ULONGLONG exits_after : {0ull, 5ull, 95ull, 9'999ull, 60'000ull}) {
    for (int own = 0; own <= 3; ++own) {
      for (int other = 0; other <= 3; ++other) {
        for (bool duplicate_fails : {false, true}) {
          now = 5'000;
          exits_at = now + exits_after;
          exited = ~0ull;
          no_duplicate = duplicate_fails;
          threads = {{1, 7, 4, false, 0, own}, {2, 9, 4, false, 0, other}, {3, 9, 7}, {4, 5, 4}};
          ardia_win::KeepThreadsRaisedWhileQuitting(other_process);
          for (const Thread& thread : threads) assert(thread.process != 5 || thread.base == 4);
          assert(threads[0].base == 4 && open_handles == 0 && "Ardia's own threads have their own thread");
          if (duplicate_fails) {
            assert(AnyLow(9) && exited == ~0ull && now == 5'000);
            continue;
          }
          assert(thread_priority == THREAD_PRIORITY_HIGHEST && now <= 35'010 && "it doesn't go on for ever");
          if (exits_after < 30'000) {
            assert(now == exited && "it ends with the network process");
            assert(threads.back().id == 50 && threads.back().base == 4 && "a later process with the same number is left alone");
            assert(exited <= 5'000 + exits_after + 10ull * (other + 1) && "the network process never waits for more than its own turns");
          }
        }
      }
    }
  }
  no_duplicate = false;
  for (int first = 0; first <= 3; ++first) {
    for (int second = 0; second <= 3; ++second) {
      now = 0;
      threads = {{1, 7, 4, false, 0, first}, {2, 7, 7, false, 0, second}, {3, 9, 4}};
      ardia_win::KeepThreadsRaisedWhileQuitting(GetCurrentProcess());
      assert(!AnyLow(7) && AnyLow(9) && now >= 30'000 && now <= 30'010 && open_handles == 0);
    }
  }
  no_thread = true;
  now = 0;
  ardia_win::KeepThreadsRaisedWhileQuitting(other_process);
  assert(now == 0 && open_handles == 0 && "without a thread the quit goes on as Chromium's does");
  no_thread = false;
  exits_at = 20;
  threads = {{1, 9, 3}, {2, 9, 4}, {3, 0, 1}};
  other_class = IDLE_PRIORITY_CLASS;
  raised.clear();
  ardia_win::KeepThreadsRaisedWhileQuitting(other_process);
  assert((raised == std::map<DWORD, int>{{1, 0}}) && "each process has its own normal, and the idle process isn't touched");

  constexpr ULONGLONG kArdia = 0x1'0000'0005;
  const auto base_of = [](DWORD id) {
    for (const Thread& thread : threads) {
      if (thread.id == id) return thread.base;
    }
    return LONG{-1};
  };
  for (DWORD page_class : {IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS}) {
    for (int first = 0; first <= 3; ++first) {
      for (int second = 0; second <= 3; ++second) {
        for (bool keeps_class : {false, true}) {
          now = 0;
          priority_class = NORMAL_PRIORITY_CLASS;
          raised.clear();
          first_raise = ~0ull;
          processes = {{7, 1, L"Ardia.exe", NORMAL_PRIORITY_CLASS, kArdia},
                       {20, 7, L"Ardia.exe", page_class, kArdia + 1, false, keeps_class},
                       {21, 7, L"Ardia.exe", IDLE_PRIORITY_CLASS, kArdia},
                       {22, 7, L"notepad.exe", IDLE_PRIORITY_CLASS, kArdia + 1},
                       {23, 7, L"Ardia.exe", IDLE_PRIORITY_CLASS, kArdia - 1},
                       {24, 1, L"Ardia.exe", IDLE_PRIORITY_CLASS, kArdia + 1},
                       {25, 7, L"Ardia.exe", IDLE_PRIORITY_CLASS, kArdia + 1, true}};
          threads = {{1, 20, 1, false, 0, first}, {2, 21, 4, false, 0, second}, {3, 22, 4}, {4, 23, 4}, {5, 24, 4}, {6, 25, 4}, {7, 7, 4}};
          set_at = ~0ull;
          ardia_win::RaiseHelpersIfTheIoThreadIsStuck(true);
          assert(!AnyLow(20) && !AnyLow(21) && base_of(2) >= 8 && open_handles == 1);
          assert((keeps_class || base_of(1) >= 8) && "a page process in the background gets its turn, too");
          for (DWORD id : {3u, 4u, 5u, 6u, 7u}) assert(base_of(id) == 4 && !raised.contains(id) && "only Ardia's own helpers are raised");
          assert(ClassOf(20) == (keeps_class || page_class == ABOVE_NORMAL_PRIORITY_CLASS ? page_class : NORMAL_PRIORITY_CLASS));
          assert(ClassOf(22) == IDLE_PRIORITY_CLASS && ClassOf(23) == IDLE_PRIORITY_CLASS && ClassOf(24) == IDLE_PRIORITY_CLASS);
          assert(first_raise == 250 && now >= 30'250 && now <= 30'260 && thread_priority == THREAD_PRIORITY_HIGHEST);
          ardia_win::RaiseHelpersIfTheIoThreadIsStuck(false);
          assert(event_set && open_handles == 0);
        }
      }
    }
  }
  ends = [] { ardia_win::RaiseHelpersIfTheIoThreadIsStuck(false); };
  for (ULONGLONG ends_after : {0ull, 1ull, 249ull, 250ull, 251ull, 255ull, 300ull, 7'000ull}) {
    now = 0;
    set_at = ends_after;
    first_raise = ~0ull;
    threads = {{1, 21, 4, false, 0, 1 << 30}};
    processes[2].of_class = IDLE_PRIORITY_CLASS;
    ardia_win::RaiseHelpersIfTheIoThreadIsStuck(true);
    assert(event_set && now == ends_after && open_handles == 0 && "it stops as soon as the wait is over");
    assert((ends_after <= 250) == (first_raise == ~0ull) && "a quit that isn't stuck raises nothing");
    assert((ends_after <= 250) == (ClassOf(21) == IDLE_PRIORITY_CLASS));
    ardia_win::RaiseHelpersIfTheIoThreadIsStuck(false);
    assert(open_handles == 0);
  }
  set_at = ~0ull;
  now = 0;
  runs_later = true;
  first_raise = ~0ull;
  processes[2].of_class = IDLE_PRIORITY_CLASS;
  ardia_win::RaiseHelpersIfTheIoThreadIsStuck(true);
  ardia_win::RaiseHelpersIfTheIoThreadIsStuck(false);
  assert(open_handles == 1 && "the worker has its own handle");
  later(later_with);
  runs_later = false;
  assert(now == 0 && first_raise == ~0ull && open_handles == 0 && "a worker that starts after the wait raises nothing");
  now = 0;
  when_opened = ends;
  ardia_win::RaiseHelpersIfTheIoThreadIsStuck(true);
  when_opened = nullptr;
  assert(now == 250 && first_raise == ~0ull && open_handles == 0 && "nothing is raised when the wait ends during the lookup");
  for (bool own : {true, false}) {
    now = 0;
    threads = {{1, 21, 4}, {2, 20, 4}};
    processes[1].of_class = processes[2].of_class = IDLE_PRIORITY_CLASS;
    processes[1].keeps_class = false;
    replaced_when_opened = own ? 0 : 21;
    ardia_win::RaiseHelpersIfTheIoThreadIsStuck(true);
    ardia_win::RaiseHelpersIfTheIoThreadIsStuck(false);
    assert((base_of(1) == (own ? 8 : 4)) && base_of(2) == 8 && open_handles == 0 && "a program that got a helper's number is left alone");
  }
  replaced_when_opened = 0;
  processes[2] = {21, 7, L"Ardia.exe", IDLE_PRIORITY_CLASS, kArdia};
  for (bool* refused : {&no_times, &no_snapshot, &no_thread, &no_event, &no_duplicate}) {
    now = 0;
    *refused = true;
    threads = {{1, 21, 4}};
    processes[2].of_class = IDLE_PRIORITY_CLASS;
    ardia_win::RaiseHelpersIfTheIoThreadIsStuck(true);
    const bool started = refused == &no_times || refused == &no_snapshot;
    assert(now == (started ? 250 : 0) && base_of(1) == 4 && open_handles == (refused != &no_event) && "without an answer nothing is touched");
    ardia_win::RaiseHelpersIfTheIoThreadIsStuck(false);
    assert(open_handles == 0);
    *refused = false;
  }
  processes.clear();
  now = 0;
  ardia_win::RaiseHelpersIfTheIoThreadIsStuck(true);
  assert(now == 250 && open_handles == 1);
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
        self.assertRegex(quit_end, r'\n  RaiseLowThreadsUntilNoneIsLeft\(\);\n  base::Process::TerminateCurrentProcessImmediately\(')

    def test_a_quit_keeps_the_network_process_s_threads_raised_while_it_waits(self):
        main = live((APP / 'main.cc').read_text())
        install = body(main, 'void InstallWinAgentHooks() {')
        self.assertTrue(always_reached(install, 'g_ardia_win_keep_threads_raised = &KeepThreadsRaisedWhileQuitting;'))
        wait = live(new_text('content/browser/browser_process_io_thread.cc'))
        call = 'g_ardia_win_keep_threads_raised(process.Handle());'
        self.assertEqual(wait.count(call), 1)
        self.assertLess(wait.index('if (!process.IsValid())'), wait.index(call))
        self.assertLess(wait.index(call), wait.index('process.WaitForExitWithTimeout('))
        self.assertRegex(' '.join(wait.split()), r'#if BUILDFLAG\(IS_WIN\) if \(g_ardia_win_keep_threads_raised\) \{ ' + re.escape(call) + r' \} #endif')
        removed = [line for line in (WINDOWS / 'patches' / NAME).read_text().splitlines() if line.startswith('-') and not line.startswith('---')]
        self.assertEqual(removed, [], "Chromium's own wait and its limit stay")

    def test_the_helpers_are_raised_only_while_the_quit_waits_for_the_io_thread(self):
        install = body(live((APP / 'main.cc').read_text()), 'void InstallWinAgentHooks() {')
        self.assertTrue(always_reached(install, 'g_ardia_win_io_thread_ends = &RaiseHelpersIfTheIoThreadIsStuck;'))
        loop = ' '.join(live(new_text('content/browser/browser_main_loop.cc')).split())
        tells = r'#if BUILDFLAG\(IS_WIN\) if \(g_ardia_win_io_thread_ends\) \{ g_ardia_win_io_thread_ends\(%s\); \} #endif '
        self.assertRegex(loop, tells % 'true' + r'ResetThread_IO\(std::move\(io_thread_\)\); ' + tells % 'false')
        self.assertEqual(loop.count('g_ardia_win_io_thread_ends('), 2)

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
