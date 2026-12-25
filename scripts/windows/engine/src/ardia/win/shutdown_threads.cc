#include "ardia/win/shutdown_threads.h"

#include <windows.h>

#include <tlhelp32.h>

namespace ardia_win {

namespace {

constexpr LONG kNormalBasePriority = 8;

void RaiseToNormal(DWORD thread_id) {
  const HANDLE thread =
      ::OpenThread(THREAD_SET_LIMITED_INFORMATION, FALSE, thread_id);
  if (!thread) {
    return;
  }
  ::SetThreadPriority(thread, THREAD_PRIORITY_NORMAL);
  ::CloseHandle(thread);
}

}

void RaiseLowThreadsForShutdown() {
  const HANDLE snapshot = ::CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
  if (snapshot == INVALID_HANDLE_VALUE) {
    return;
  }
  const DWORD own_process = ::GetCurrentProcessId();
  THREADENTRY32 entry = {};
  entry.dwSize = sizeof(entry);
  for (BOOL more = ::Thread32First(snapshot, &entry); more;
       more = ::Thread32Next(snapshot, &entry)) {
    if (entry.th32OwnerProcessID == own_process &&
        entry.tpBasePri < kNormalBasePriority) {
      RaiseToNormal(entry.th32ThreadID);
    }
  }
  ::CloseHandle(snapshot);
}

}
