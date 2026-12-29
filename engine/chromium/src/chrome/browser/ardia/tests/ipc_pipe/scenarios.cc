#include "chrome/browser/ardia/ac_ipc_pipe_win.h"

#include <cstdlib>
#include <iostream>
#include <string>

namespace {

#define EXPECT(condition)                                  \
  do {                                                     \
    if (!(condition)) {                                    \
      std::cerr << __LINE__ << ": " << #condition << "\n"; \
      std::exit(1);                                        \
    }                                                      \
  } while (false)

const HANDLE kPipe = reinterpret_cast<HANDLE>(64);

int64_t busy_until = 0;
DWORD then_error = 0;
int opens = 0;
std::wstring opened;
DWORD asked = 0;

HANDLE Open(bool output, int64_t busy_for, DWORD error) {
  base::TimeTicks::now = 1000;
  busy_until = 1000 + busy_for;
  then_error = error;
  opens = 0;
  return ardia::ipc::OpenShellPipe(L"\\\\.\\pipe\\ardia-engine-x", output);
}

int64_t Waited() {
  return base::TimeTicks::now - 1000;
}

}

HANDLE CreateFileW(const wchar_t* name, DWORD access, DWORD share, void* security, DWORD disposition, DWORD flags, HANDLE templated) {
  ++opens;
  opened = name;
  asked = access;
  EXPECT(share == 7 && disposition == OPEN_EXISTING && !templated);
  EXPECT(security == nullptr);
  EXPECT(flags == (SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION));
  return GetLastError() == 0 ? kPipe : INVALID_HANDLE_VALUE;
}

DWORD GetLastError() {
  return base::TimeTicks::now < busy_until ? ERROR_PIPE_BUSY : then_error;
}

int main() {
  EXPECT(Open(false, 0, 0) == kPipe && opens == 1 && Waited() == 0);
  EXPECT(opened == L"\\\\.\\pipe\\ardia-engine-x-commands" && asked == GENERIC_READ);
  EXPECT(Open(true, 0, 0) == kPipe && opens == 1);
  EXPECT(opened == L"\\\\.\\pipe\\ardia-engine-x-events" && asked == GENERIC_WRITE);
  EXPECT(Open(false, 1, 0) == kPipe && opens == 2 && Waited() == 5);
  EXPECT(Open(false, 1999, 0) == kPipe && Waited() == 2000);
  EXPECT(Open(false, 60000, 0) == INVALID_HANDLE_VALUE && Waited() == 2000 && opens == 401);
  EXPECT(Open(true, 0, ERROR_FILE_NOT_FOUND) == INVALID_HANDLE_VALUE && opens == 1 && Waited() == 0);
  EXPECT(Open(true, 20, ERROR_FILE_NOT_FOUND) == INVALID_HANDLE_VALUE && opens == 5 && Waited() == 20);
  std::cout << "ipc pipe scenarios passed\n";
  return 0;
}
