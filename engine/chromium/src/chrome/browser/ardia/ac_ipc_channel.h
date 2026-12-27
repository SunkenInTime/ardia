// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_IPC_CHANNEL_H_
#define CHROME_BROWSER_ARDIA_AC_IPC_CHANNEL_H_

#include <fcntl.h>
#include <unistd.h>

#include "base/check.h"
#include "base/posix/eintr_wrapper.h"

namespace ardia::ipc {

inline int g_shell_socket = -1;

inline void HoldShellSocket() {
  g_shell_socket = HANDLE_EINTR(fcntl(STDIN_FILENO, F_DUPFD_CLOEXEC, 3));
  const int nothing = HANDLE_EINTR(open("/dev/null", O_RDWR));
  PCHECK(nothing >= 0 && HANDLE_EINTR(dup2(nothing, STDIN_FILENO)) == 0);
  if (nothing != STDIN_FILENO) {
    IGNORE_EINTR(close(nothing));
  }
}

}

#endif
