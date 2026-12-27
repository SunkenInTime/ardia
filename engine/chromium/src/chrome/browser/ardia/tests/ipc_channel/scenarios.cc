#include "chrome/browser/ardia/ac_ipc_channel.h"

#include <spawn.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/wait.h>

#include <cstdlib>
#include <iostream>
#include <string>

extern char** environ;

namespace {

#define EXPECT(condition)                                  \
  do {                                                     \
    if (!(condition)) {                                    \
      std::cerr << __LINE__ << ": " << #condition << "\n"; \
      std::exit(3);                                        \
    }                                                      \
  } while (false)

int SocketsHeld() {
  int sockets = 0;
  for (int fd = 0; fd < 256; ++fd) {
    struct stat status = {};
    sockets += fstat(fd, &status) == 0 && S_ISSOCK(status.st_mode);
  }
  return sockets;
}

int SocketsAChildHolds(const char* self) {
  std::string program = self;
  std::string flag = "--child";
  char* const arguments[] = {program.data(), flag.data(), nullptr};
  pid_t child = 0;
  EXPECT(posix_spawn(&child, self, nullptr, nullptr, arguments, environ) == 0);
  int status = 0;
  EXPECT(waitpid(child, &status, 0) == child && WIFEXITED(status));
  return WEXITSTATUS(status);
}

bool IsNull(int fd) {
  struct stat status = {};
  struct stat null = {};
  return fstat(fd, &status) == 0 && stat("/dev/null", &null) == 0 && S_ISCHR(status.st_mode) && status.st_rdev == null.st_rdev;
}

}

int main(int argc, char** argv) {
  if (argc == 2) return SocketsHeld();
  EXPECT(SocketsHeld() == 0);
  int ends[2] = {};
  EXPECT(socketpair(AF_UNIX, SOCK_STREAM, 0, ends) == 0);
  EXPECT(fcntl(ends[0], F_SETFD, FD_CLOEXEC) == 0);
  EXPECT(dup2(ends[1], STDIN_FILENO) == STDIN_FILENO && close(ends[1]) == 0);
  EXPECT(SocketsAChildHolds(argv[0]) == 1);

  ardia::ipc::HoldShellSocket();
  EXPECT(IsNull(STDIN_FILENO));
  EXPECT(ardia::ipc::g_shell_socket > STDERR_FILENO);
  EXPECT(fcntl(ardia::ipc::g_shell_socket, F_GETFD) & FD_CLOEXEC);
  EXPECT(SocketsAChildHolds(argv[0]) == 0);

  char byte = 0;
  EXPECT(write(ends[0], "x", 1) == 1);
  EXPECT(read(STDIN_FILENO, &byte, 1) == 0);
  EXPECT(read(ardia::ipc::g_shell_socket, &byte, 1) == 1 && byte == 'x');
  EXPECT(close(ardia::ipc::g_shell_socket) == 0);
  EXPECT(read(ends[0], &byte, 1) == 0);

  EXPECT(close(STDIN_FILENO) == 0);
  ardia::ipc::HoldShellSocket();
  EXPECT(ardia::ipc::g_shell_socket == -1 && IsNull(STDIN_FILENO));
  std::cout << "ipc channel scenarios passed\n";
  return 0;
}
