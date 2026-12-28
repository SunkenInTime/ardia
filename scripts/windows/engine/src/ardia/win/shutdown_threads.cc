#include "ardia/win/shutdown_threads.h"

#include <windows.h>

#include <tlhelp32.h>

#include <algorithm>
#include <string>
#include <vector>

namespace ardia_win {

namespace {

constexpr LONG kNormalBase = 8;
constexpr DWORD kRaiseEveryMs = 10;
constexpr DWORD kIoThreadEndsAloneMs = 250;
constexpr ULONGLONG kLongestQuitMs = 30'000;
constexpr ULONGLONG kLongestLastRaiseMs = 200;

struct Raised {
  DWORD process = 0;
  LONG normal = 0;
};

LONG NormalBasePriority(HANDLE process) {
  switch (::GetPriorityClass(process)) {
    case IDLE_PRIORITY_CLASS:
      return 4;
    case BELOW_NORMAL_PRIORITY_CLASS:
      return 6;
    case ABOVE_NORMAL_PRIORITY_CLASS:
      return 10;
    case HIGH_PRIORITY_CLASS:
      return 13;
    case REALTIME_PRIORITY_CLASS:
      return 24;
    default:
      return kNormalBase;
  }
}

Raised ThisProcess() {
  return {::GetCurrentProcessId(), NormalBasePriority(::GetCurrentProcess())};
}

bool RaiseToNormal(DWORD thread_id, DWORD process) {
  const HANDLE thread = ::OpenThread(
      THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION, FALSE,
      thread_id);
  if (!thread) {
    return false;
  }
  const bool raised = ::GetProcessIdOfThread(thread) == process &&
                      ::SetThreadPriority(thread, THREAD_PRIORITY_NORMAL);
  ::CloseHandle(thread);
  return raised;
}

bool RaiseLowThreads(const std::vector<Raised>& raised) {
  const HANDLE snapshot = ::CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
  if (snapshot == INVALID_HANDLE_VALUE) {
    return false;
  }
  bool any = false;
  THREADENTRY32 entry = {};
  entry.dwSize = sizeof(entry);
  for (BOOL more = ::Thread32First(snapshot, &entry); more;
       more = ::Thread32Next(snapshot, &entry)) {
    const auto owner =
        std::ranges::find(raised, entry.th32OwnerProcessID, &Raised::process);
    if (owner != raised.end() && entry.tpBasePri < owner->normal) {
      any |= RaiseToNormal(entry.th32ThreadID, owner->process);
    }
  }
  ::CloseHandle(snapshot);
  return any;
}

DWORD WINAPI KeepRaised(void* process) {
  const DWORD id = ::GetProcessId(process);
  const ULONGLONG started = ::GetTickCount64();
  while (id != 0 && ::GetTickCount64() - started < kLongestQuitMs) {
    RaiseLowThreads({{id, NormalBasePriority(process)}});
    if (::WaitForSingleObject(process, kRaiseEveryMs) != WAIT_TIMEOUT) {
      break;
    }
  }
  ::CloseHandle(process);
  return 0;
}

ULONGLONG StartedAt(HANDLE process) {
  FILETIME started = {}, ended = {}, kernel = {}, user = {};
  if (!::GetProcessTimes(process, &started, &ended, &kernel, &user)) {
    return 0;
  }
  return (static_cast<ULONGLONG>(started.dwHighDateTime) << 32) |
         started.dwLowDateTime;
}

std::vector<PROCESSENTRY32W> AllProcesses() {
  std::vector<PROCESSENTRY32W> all;
  const HANDLE snapshot = ::CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
  if (snapshot == INVALID_HANDLE_VALUE) {
    return all;
  }
  PROCESSENTRY32W entry = {};
  entry.dwSize = sizeof(entry);
  for (BOOL more = ::Process32FirstW(snapshot, &entry); more;
       more = ::Process32NextW(snapshot, &entry)) {
    all.push_back(entry);
  }
  ::CloseHandle(snapshot);
  return all;
}

std::vector<DWORD> OwnHelperIds() {
  std::vector<DWORD> ids;
  const std::vector<PROCESSENTRY32W> all = AllProcesses();
  const auto self = std::ranges::find(all, ::GetCurrentProcessId(),
                                      &PROCESSENTRY32W::th32ProcessID);
  if (self == all.end()) {
    return ids;
  }
  const std::wstring program = self->szExeFile;
  for (const PROCESSENTRY32W& entry : all) {
    if (entry.th32ParentProcessID == self->th32ProcessID &&
        program == entry.szExeFile) {
      ids.push_back(entry.th32ProcessID);
    }
  }
  return ids;
}

std::vector<HANDLE> OwnHelpers() {
  std::vector<HANDLE> opened;
  for (const DWORD id : OwnHelperIds()) {
    const HANDLE helper = ::OpenProcess(
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION, FALSE, id);
    if (helper) {
      opened.push_back(helper);
    }
  }
  const std::vector<DWORD> still_own = OwnHelperIds();
  const ULONGLONG started = StartedAt(::GetCurrentProcess());
  std::vector<HANDLE> helpers;
  for (const HANDLE helper : opened) {
    if (started != 0 && StartedAt(helper) >= started &&
        std::ranges::find(still_own, ::GetProcessId(helper)) !=
            still_own.end()) {
      helpers.push_back(helper);
    } else {
      ::CloseHandle(helper);
    }
  }
  return helpers;
}

DWORD WINAPI KeepHelpersRaised(void* ended) {
  if (::WaitForSingleObject(ended, kIoThreadEndsAloneMs) == WAIT_TIMEOUT) {
    const std::vector<HANDLE> helpers = OwnHelpers();
    const ULONGLONG started = ::GetTickCount64();
    DWORD wait_ms = 0;
    while (!helpers.empty() &&
           ::GetTickCount64() - started < kLongestQuitMs &&
           ::WaitForSingleObject(ended, wait_ms) == WAIT_TIMEOUT) {
      std::vector<Raised> raised;
      for (const HANDLE helper : helpers) {
        if (NormalBasePriority(helper) < kNormalBase) {
          ::SetPriorityClass(helper, NORMAL_PRIORITY_CLASS);
        }
        raised.push_back({::GetProcessId(helper), NormalBasePriority(helper)});
      }
      RaiseLowThreads(raised);
      wait_ms = kRaiseEveryMs;
    }
    for (const HANDLE helper : helpers) {
      ::CloseHandle(helper);
    }
  }
  ::CloseHandle(ended);
  return 0;
}

bool StartRaising(LPTHREAD_START_ROUTINE run, void* with) {
  const HANDLE thread = ::CreateThread(nullptr, 0, run, with, 0, nullptr);
  if (!thread) {
    return false;
  }
  ::SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST);
  ::CloseHandle(thread);
  return true;
}

}

void RaiseLowThreadsForShutdown() {
  RaiseLowThreads({ThisProcess()});
  static bool keeps_raised = false;
  if (!keeps_raised) {
    keeps_raised = true;
    KeepThreadsRaisedWhileQuitting(::GetCurrentProcess());
  }
}

void RaiseLowThreadsUntilNoneIsLeft() {
  ::SetPriorityClass(::GetCurrentProcess(), HIGH_PRIORITY_CLASS);
  const Raised own = ThisProcess();
  const ULONGLONG started = ::GetTickCount64();
  while (RaiseLowThreads({own}) &&
         ::GetTickCount64() - started < kLongestLastRaiseMs) {
    ::Sleep(1);
  }
}

void KeepThreadsRaisedWhileQuitting(void* process) {
  HANDLE kept = nullptr;
  if (!::DuplicateHandle(::GetCurrentProcess(), process, ::GetCurrentProcess(),
                         &kept, 0, FALSE, DUPLICATE_SAME_ACCESS)) {
    return;
  }
  if (!StartRaising(&KeepRaised, kept)) {
    ::CloseHandle(kept);
  }
}

void RaiseHelpersIfTheIoThreadIsStuck(bool waiting) {
  static HANDLE ended = nullptr;
  if (waiting) {
    ended = ::CreateEventW(nullptr, TRUE, FALSE, nullptr);
    HANDLE kept = nullptr;
    if (ended &&
        ::DuplicateHandle(::GetCurrentProcess(), ended, ::GetCurrentProcess(),
                          &kept, 0, FALSE, DUPLICATE_SAME_ACCESS) &&
        !StartRaising(&KeepHelpersRaised, kept)) {
      ::CloseHandle(kept);
    }
  } else if (ended) {
    ::SetEvent(ended);
    ::CloseHandle(ended);
    ended = nullptr;
  }
}

}
