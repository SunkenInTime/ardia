#include "ardia/win/native_hosts.h"

#include <cstdio>
#include <string>
#include <vector>

namespace {

using namespace ardia_win::native_hosts;

constexpr int kNoHelper = 100000;

int failures = 0;

void Expect(bool held, const char* what) {
  std::printf("%s %s\n", held ? "PASS" : "FAIL", what);
  std::fflush(stdout);
  failures += !held;
}

std::wstring Self() {
  std::wstring path(32768, L'\0');
  path.resize(::GetModuleFileNameW(nullptr, path.data(),
                                   static_cast<DWORD>(path.size())));
  return path;
}

std::wstring QuitEvent() {
  const std::wstring self = Self();
  return L"Local\\ArdiaHostsTestQuit." +
         self.substr(self.find_last_of(L'\\') + 1);
}

std::wstring Shell() {
  std::wstring path(32768, L'\0');
  path.resize(::GetEnvironmentVariableW(L"COMSPEC", path.data(),
                                        static_cast<DWORD>(path.size())));
  return path;
}

Handle Launch(std::wstring line, HANDLE job = nullptr) {
  STARTUPINFOW startup = {};
  startup.cb = sizeof(startup);
  PROCESS_INFORMATION process = {};
  if (!::CreateProcessW(nullptr, line.data(), nullptr, nullptr, FALSE,
                        CREATE_NO_WINDOW | (job ? CREATE_SUSPENDED : 0),
                        nullptr, nullptr, &startup, &process)) {
    return Handle();
  }
  if (job) {
    const bool inside = ::AssignProcessToJobObject(job, process.hProcess);
    Expect(inside, "the process starts in its job");
    if (!inside) {
      ::TerminateProcess(process.hProcess, 0);
    }
    ::ResumeThread(process.hThread);
  }
  ::CloseHandle(process.hThread);
  return Handle(process.hProcess);
}

std::wstring Role(const std::wstring& role) {
  return L"\"" + Self() + L"\" " + role;
}

std::wstring BehindShell(const std::wstring& role) {
  return Shell() + L" /d /s /c \"" + Role(role) + L"\"";
}

Handle OnlyChild(HANDLE shell) {
  for (int tries = 0; tries < 500; ++tries) {
    std::vector<Handle> children = ChildrenOf(shell);
    if (children.size() == 1) {
      return std::move(children[0]);
    }
    ::Sleep(20);
  }
  return Handle();
}

bool EndsWithin(HANDLE process, DWORD ms) {
  return ::WaitForSingleObject(process, ms) == WAIT_OBJECT_0;
}

bool StaysOpen(HANDLE process, DWORD ms) {
  return ::WaitForSingleObject(process, ms) == WAIT_TIMEOUT;
}

Handle JobWith(DWORD flags) {
  Handle job(::CreateJobObjectW(nullptr, nullptr));
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = {};
  limits.BasicLimitInformation.LimitFlags = flags;
  Expect(job && ::SetInformationJobObject(
                    job.get(), JobObjectExtendedLimitInformation, &limits,
                    sizeof(limits)),
         "the job has its limits");
  return job;
}

DWORD ExitCode(HANDLE process) {
  DWORD code = STILL_ACTIVE;
  ::GetExitCodeProcess(process, &code);
  return code;
}

int Browser(const std::wstring& names) {
  Started started;
  size_t from = 0;
  for (size_t to; (to = names.find(L',', from)) != std::wstring::npos;
       from = to + 1) {
    const Handle host(::OpenProcess(
        PROCESS_ALL_ACCESS, FALSE,
        std::stoul(names.substr(from, to - from))));
    started.Add(host.get());
  }
  const ULONGLONG before = ::GetTickCount64();
  const bool helper = StartHelper(Self(), started.InheritableRunning());
  const ULONGLONG took = ::GetTickCount64() - before;
  ::Sleep(3000);
  return helper ? static_cast<int>(took) : kNoHelper;
}

std::wstring IdOf(const Handle& process) {
  return std::to_wstring(::GetProcessId(process.get())) + L",";
}

void EndsAShellAndItsHost() {
  const Handle shell = Launch(BehindShell(L"stay"));
  const Handle host = OnlyChild(shell.get());
  Expect(IsShell(shell.get()) && !IsShell(host.get()), "a shell is recognised");
  End(shell.get());
  Expect(EndsWithin(shell.get(), 2000) && EndsWithin(host.get(), 2000),
         "a host behind a shell ends with it");

  const Handle direct = Launch(Role(L"stay-with-child"));
  const Handle player = OnlyChild(direct.get());
  End(direct.get());
  Expect(EndsWithin(direct.get(), 2000), "a host started directly ends");
  Expect(StaysOpen(player.get(), 500), "a program it started stays open");
  ::TerminateProcess(player.get(), 0);

  const Handle second_shell = Launch(BehindShell(L"stay-with-child"));
  const Handle second_host = OnlyChild(second_shell.get());
  const Handle second_player = OnlyChild(second_host.get());
  End(second_shell.get());
  Expect(EndsWithin(second_host.get(), 2000) &&
             StaysOpen(second_player.get(), 500),
         "a program started by a host behind a shell stays open");
  ::TerminateProcess(second_player.get(), 0);
}

void EndsTheHostBeforeItsShell() {
  const Handle shell = Launch(BehindShell(L"stay"));
  const Handle host = OnlyChild(shell.get());
  const Handle no_ending =
      Duplicate(shell.get(), SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                false);
  Expect(IsRunning(host.get()) && !::TerminateProcess(no_ending.get(), 0),
         "a shell that can't be ended from here");
  End(no_ending.get());
  Expect(!IsRunning(shell.get()) && EndsWithin(host.get(), 0),
         "a host ends first, so its shell ends by itself");
  ::TerminateProcess(shell.get(), 0);
  ::TerminateProcess(host.get(), 0);
}

void TakesNoReusedNumberForAChild() {
  const Handle shell = Launch(BehindShell(L"stay"));
  const Handle host = OnlyChild(shell.get());
  const Handle other = Launch(Role(L"stay"));
  const DWORD host_id = ::GetProcessId(host.get());
  const DWORD other_id = ::GetProcessId(other.get());
  Expect(host_id && other_id && StartOf(other.get()) >= StartOf(shell.get()),
         "the other process is younger than the shell");
  const std::vector<Handle> children =
      OpenChildren(shell.get(), {other_id, host_id});
  Expect(children.size() == 1 && ::GetProcessId(children[0].get()) == host_id,
         "a listed number that now belongs to another process is left alone");
  End(shell.get());
  Expect(EndsWithin(host.get(), 2000) && StaysOpen(other.get(), 0),
         "only the shell's own host ends");
  ::TerminateProcess(other.get(), 0);
}

void ForgetsHostsThatEnded() {
  Started started;
  const Handle ended = Launch(Role(L"exit"));
  EndsWithin(ended.get(), 10000);
  started.Add(ended.get());
  Expect(started.InheritableRunning().empty(), "an ended host needs no helper");
  Expect(!StartHelper(Self(), started.InheritableRunning()),
         "without a running host no helper starts");
  const Handle running = Launch(Role(L"stay"));
  started.Add(running.get());
  Expect(started.followed() == 1, "an ended host is forgotten");
  ::TerminateProcess(running.get(), 0);
}

void ReadsOnlyHandles() {
  Expect(HandlesFrom(L"8,12").size() == 2 && HandlesFrom(L"").empty() &&
             HandlesFrom(L"8,").empty() && HandlesFrom(L"8,x").empty() &&
             HandlesFrom(L"0").empty(),
         "only a list of handles is accepted");
  Expect(Run(L"", L"8") == 1 && Run(L"8,12", L"8") == 1 && Run(L"8", L"") == 1,
         "the helper refuses anything else");
}

void AfterAQuit(const char* name, DWORD job_flags, bool survives_job) {
  std::printf("%s\n", name);
  const Handle stubborn = Launch(BehindShell(L"stay"));
  const Handle stubborn_host = OnlyChild(stubborn.get());
  const Handle direct = Launch(Role(L"stay"));
  const Handle saver = Launch(Role(L"save"));
  const Handle other = Launch(Role(L"stay"));
  Handle job;
  if (job_flags) {
    job = JobWith(job_flags);
  }
  const Handle browser = Launch(
      Role(L"browser ") + IdOf(stubborn) + IdOf(direct) + IdOf(saver),
      job.get());
  Expect(StaysOpen(stubborn_host.get(), 2500),
         "no host ends while the browser runs");
  Expect(EndsWithin(browser.get(), 5000) && ExitCode(browser.get()) < 1000,
         "the helper started and the browser didn't wait for it");
  std::printf("     its start took %lu ms\n", ExitCode(browser.get()));
  const ULONGLONG quit = ::GetTickCount64();
  ::SetEvent(
      Handle(::OpenEventW(EVENT_MODIFY_STATE, FALSE, QuitEvent().c_str()))
          .get());
  job = Handle();
  Expect(StaysOpen(stubborn_host.get(), 1500), "a host has time to finish");
  Expect(EndsWithin(saver.get(), 2000) && ExitCode(saver.get()) == 7,
         "a host that is still saving finishes");
  const bool ended = EndsWithin(stubborn_host.get(), 3000) &&
                     EndsWithin(stubborn.get(), 1000) &&
                     EndsWithin(direct.get(), 1000);
  std::printf("     hosts %s %llu ms after the quit\n",
              ended ? "ended" : "still ran", ::GetTickCount64() - quit);
  Expect(ended == survives_job, survives_job
                                    ? "hosts that stay are ended"
                                    : "a job without a way out ends the helper");
  Expect(StaysOpen(other.get(), 0), "no other process is touched");
  for (const Handle* process : {&stubborn_host, &stubborn, &direct, &other}) {
    ::TerminateProcess(process->get(), 0);
  }
}

}

int wmain(int argc, wchar_t** argv) {
  const std::wstring role = argc > 1 ? argv[1] : L"";
  if (role == L"--type=" + Wide(kProcessType) && argc > 3) {
    const std::wstring browser(argv[2]), hosts(argv[3]);
    return Run(browser.substr(browser.find(L'=') + 1),
               hosts.substr(hosts.find(L'=') + 1));
  }
  if (role == L"exit") {
    return 0;
  }
  if (role == L"stay" || role == L"stay-with-child") {
    const Handle child =
        role == L"stay" ? Handle() : Launch(Role(L"stay"));
    ::Sleep(60000);
    return 0;
  }
  if (role == L"save") {
    const Handle quit(
        ::OpenEventW(SYNCHRONIZE, FALSE, QuitEvent().c_str()));
    ::WaitForSingleObject(quit.get(), 60000);
    ::Sleep(1000);
    return 7;
  }
  if (role == L"browser" && argc > 2) {
    return Browser(argv[2]);
  }

  const Handle quit(
      ::CreateEventW(nullptr, FALSE, FALSE, QuitEvent().c_str()));
  ReadsOnlyHandles();
  ForgetsHostsThatEnded();
  EndsAShellAndItsHost();
  EndsTheHostBeforeItsShell();
  TakesNoReusedNumberForAChild();
  AfterAQuit("a plain quit", 0, true);
  AfterAQuit("a quit in a job that ends its processes",
             JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK,
             true);
  AfterAQuit("a quit in such a job that lets nothing out",
             JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, false);
  std::printf("%d failures\n", failures);
  return failures != 0;
}
