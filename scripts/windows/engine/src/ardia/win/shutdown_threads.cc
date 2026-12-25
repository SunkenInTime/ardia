#include "ardia/win/shutdown_threads.h"

#include <windows.h>

#include <tlhelp32.h>

namespace ardia_win {

namespace {

LONG NormalBasePriority() {
  switch (::GetPriorityClass(::GetCurrentProcess())) {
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

void RaiseToNormal(DWORD thread_id, DWORD own_process) {
  const HANDLE thread = ::OpenThread(
      THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION, FALSE,
      thread_id);
  if (!thread) {
    return;
  }
  if (::GetProcessIdOfThread(thread) == own_process) {
    ::SetThreadPriority(thread, THREAD_PRIORITY_NORMAL);
  }
  ::CloseHandle(thread);
}

}

void RaiseLowThreadsForShutdown() {
  const HANDLE snapshot = ::CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
  if (snapshot == INVALID_HANDLE_VALUE) {
    return;
  }
  const DWORD own_process = ::GetCurrentProcessId();
  const LONG normal = NormalBasePriority();
  THREADENTRY32 entry = {};
  entry.dwSize = sizeof(entry);
  for (BOOL more = ::Thread32First(snapshot, &entry); more;
       more = ::Thread32Next(snapshot, &entry)) {
    if (entry.th32OwnerProcessID == own_process &&
        entry.tpBasePri < normal) {
      RaiseToNormal(entry.th32ThreadID, own_process);
    }
  }
  ::CloseHandle(snapshot);
}

}
