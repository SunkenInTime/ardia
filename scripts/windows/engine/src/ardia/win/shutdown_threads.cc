#include "ardia/win/shutdown_threads.h"

#include <windows.h>

#include <tlhelp32.h>

namespace ardia_win {

namespace {

constexpr DWORD kRaiseEveryMs = 10;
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
      return 8;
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

bool RaiseLowThreads(const Raised& raised) {
  const HANDLE snapshot = ::CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
  if (snapshot == INVALID_HANDLE_VALUE) {
    return false;
  }
  bool any = false;
  THREADENTRY32 entry = {};
  entry.dwSize = sizeof(entry);
  for (BOOL more = ::Thread32First(snapshot, &entry); more;
       more = ::Thread32Next(snapshot, &entry)) {
    if (entry.th32OwnerProcessID == raised.process &&
        entry.tpBasePri < raised.normal) {
      any |= RaiseToNormal(entry.th32ThreadID, raised.process);
    }
  }
  ::CloseHandle(snapshot);
  return any;
}

DWORD WINAPI KeepRaised(void* process) {
  const DWORD id = ::GetProcessId(process);
  const ULONGLONG started = ::GetTickCount64();
  while (id != 0 && ::GetTickCount64() - started < kLongestQuitMs) {
    RaiseLowThreads({id, NormalBasePriority(process)});
    if (::WaitForSingleObject(process, kRaiseEveryMs) != WAIT_TIMEOUT) {
      break;
    }
  }
  ::CloseHandle(process);
  return 0;
}

}

void RaiseLowThreadsForShutdown() {
  RaiseLowThreads(ThisProcess());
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
  while (RaiseLowThreads(own) &&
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
  const HANDLE thread =
      ::CreateThread(nullptr, 0, &KeepRaised, kept, 0, nullptr);
  if (!thread) {
    ::CloseHandle(kept);
    return;
  }
  ::SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST);
  ::CloseHandle(thread);
}

}
