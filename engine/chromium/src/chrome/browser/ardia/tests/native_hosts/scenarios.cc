#include <fcntl.h>
#include <spawn.h>
#include <time.h>
#include <unistd.h>

#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>

#include "chrome/browser/ardia/ac_native_hosts.h"

extern char** environ;

namespace {

int failures = 0;

void Expect(bool ok, const char* what) {
  if (!ok) {
    std::printf("FAIL %s\n", what);
    ++failures;
  }
}

double Now() {
  timespec now;
  clock_gettime(CLOCK_MONOTONIC, &now);
  return now.tv_sec + now.tv_nsec / 1e9;
}

void SleepUntil(double time) {
  while (Now() < time) {
    usleep(5000);
  }
}

pid_t Spawn(const std::vector<std::string>& command) {
  std::vector<char*> argv;
  for (const std::string& part : command) {
    argv.push_back(const_cast<char*>(part.c_str()));
  }
  argv.push_back(nullptr);
  pid_t pid = 0;
  if (posix_spawn(&pid, argv[0], nullptr, nullptr, argv.data(), environ) != 0 ||
      pid <= 0) {
    std::puts("FAIL a process starts");
    std::exit(1);
  }
  return pid;
}

pid_t Shell(const std::string& script) {
  return Spawn({"/bin/sh", "-c", script});
}

int Reap(pid_t pid) {
  int status = 0;
  waitpid(pid, &status, 0);
  return status;
}

}

int main() {
  ardia::NativeHosts hosts;
  Expect(hosts.CommandToEndThemAfterQuit().empty(), "no hosts, no helper");

  const pid_t exited = Shell("exit 0");
  hosts.Started({exited, ardia::BirthOf(exited)});
  while (ardia::IsRunningChild(exited)) {
    usleep(1000);
  }
  Expect(hosts.CommandToEndThemAfterQuit().empty(),
         "a host that has exited needs no helper");
  Reap(exited);
  Expect(hosts.CommandToEndThemAfterQuit().empty(),
         "nor does one that was reaped");
  const pid_t stubborn = Shell("trap '' HUP INT TERM; exec sleep 30");
  const pid_t saving = Shell("sleep 4; exit 7");
  const pid_t other = Shell("exec sleep 30");
  Expect(ardia::BirthOf(other) != 0, "a process has a time of birth");
  hosts.Started({other, ardia::BirthOf(other) - 1});
  Expect(hosts.CommandToEndThemAfterQuit().empty(),
         "a later process with a host's number isn't named");
  for (pid_t host : {stubborn, saving}) {
    hosts.Started({host, ardia::BirthOf(host)});
  }
  Expect(hosts.followed() == 2, "a host that has ended is forgotten");

  std::vector<std::string> command = hosts.CommandToEndThemAfterQuit();
  Expect(command.size() == 6, "only the two running hosts are named");
  command.push_back(std::to_string(other) + ":1");

  int output[2];
  int running[2];
  Expect(pipe(output) == 0 && pipe(running) == 0, "pipes open");
  for (int end : {output[0], output[1], running[0], running[1]}) {
    fcntl(end, F_SETFD, FD_CLOEXEC);
  }
  const int stdin_before = dup(STDIN_FILENO);
  const int stdout_before = dup(STDOUT_FILENO);
  dup2(running[0], STDIN_FILENO);
  dup2(output[1], STDOUT_FILENO);
  const double start = Now();
  const pid_t helper = Spawn(command);
  dup2(stdin_before, STDIN_FILENO);
  dup2(stdout_before, STDOUT_FILENO);
  for (int end : {stdin_before, stdout_before, running[0], output[1]}) {
    close(end);
  }
  Expect(Reap(helper) == 0, "the helper starts");
  char byte;
  Expect(read(output[0], &byte, 1) == 0, "the helper says nothing");
  close(output[0]);
  Expect(Now() - start < 1, "nothing waits for the helper or its output");

  SleepUntil(start + 3);
  Expect(ardia::IsRunningChild(stubborn) && ardia::IsRunningChild(saving),
         "no host is ended while the browser runs");

  const double quit = Now();
  close(running[1]);
  SleepUntil(quit + 1.5);
  Expect(ardia::IsRunningChild(stubborn), "a host has time to finish");
  const int saved = Reap(saving);
  Expect(WIFEXITED(saved) && WEXITSTATUS(saved) == 7,
         "a host that is still saving finishes");

  SleepUntil(quit + 4);
  Expect(!ardia::IsRunningChild(stubborn), "a host that stays is ended");
  Expect(ardia::IsRunningChild(other), "a process with a host's number but another birth stays");
  for (pid_t pid : {stubborn, other}) {
    kill(pid, SIGKILL);
    Reap(pid);
  }
  if (!failures) {
    std::puts("native host scenarios passed");
  }
  return failures != 0;
}
