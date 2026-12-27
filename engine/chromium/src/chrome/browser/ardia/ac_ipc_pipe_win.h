// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_IPC_PIPE_WIN_H_
#define CHROME_BROWSER_ARDIA_AC_IPC_PIPE_WIN_H_

#include <windows.h>

#include <string>

#include "base/threading/platform_thread.h"
#include "base/time/time.h"

namespace ardia::ipc {

inline constexpr base::TimeDelta kBusyForAtMost = base::Seconds(2);
inline constexpr base::TimeDelta kBusyRetry = base::Milliseconds(5);

inline HANDLE OpenShellPipe(const std::wstring& name, bool output) {
  const std::wstring pipe = name + (output ? L"-events" : L"-commands");
  const base::TimeTicks began = base::TimeTicks::Now();
  while (true) {
    const HANDLE opened = ::CreateFileW(
        pipe.c_str(), output ? GENERIC_WRITE : GENERIC_READ,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
        OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
        nullptr);
    if (opened != INVALID_HANDLE_VALUE ||
        ::GetLastError() != ERROR_PIPE_BUSY ||
        base::TimeTicks::Now() - began >= kBusyForAtMost) {
      return opened;
    }
    base::PlatformThread::Sleep(kBusyRetry);
  }
}

}

#endif
