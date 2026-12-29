// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_NATIVE_HOSTS_H_
#define CHROME_BROWSER_ARDIA_AC_NATIVE_HOSTS_H_

#include <errno.h>
#include <signal.h>
#include <sys/types.h>
#include <sys/wait.h>

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

#if defined(__APPLE__)
#include <libproc.h>
#else
#include <fstream>
#include <iterator>
#include <sstream>
#endif

namespace ardia {

inline constexpr char kEndHostsAfterQuit[] = R"sh(
exec 3<&0 </dev/null >/dev/null 2>&1
PATH=/usr/bin:/bin
cd /
export LC_ALL=C TZ=UTC0
birth() {
  if [ -r "/proc/$1/stat" ]; then
    stat=$(cat "/proc/$1/stat")
    set -- ${stat##*) }
    echo "${20}"
  else
    set -- $(ps -o lstart= -p "$1")
    date -ju -f "%a %b %d %T %Y" "$*" +%s
  fi
}
for host; do
  (
    read -r _ <&3
    sleep 2
    pid=${host%%:*}
    [ "$(birth "$pid")" = "${host#*:}" ] && kill -9 "$pid"
  ) &
done
)sh";

inline bool IsRunningChild(pid_t pid) {
  siginfo_t ended = {};
  int result;
  do {
    result = waitid(P_PID, static_cast<id_t>(pid), &ended,
                    WEXITED | WNOHANG | WNOWAIT);
  } while (result == -1 && errno == EINTR);
  return result == 0 && ended.si_pid == 0;
}

inline uint64_t BirthOf(pid_t pid) {
#if defined(__APPLE__)
  proc_bsdinfo info = {};
  if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof(info)) !=
      sizeof(info)) {
    return 0;
  }
  return info.pbi_start_tvsec * 1000000 + info.pbi_start_tvusec;
#else
  std::ifstream file("/proc/" + std::to_string(pid) + "/stat");
  const std::string stat{std::istreambuf_iterator<char>(file), {}};
  const size_t name_end = stat.rfind(')');
  if (name_end == std::string::npos) {
    return 0;
  }
  std::istringstream fields(stat.substr(name_end + 1));
  std::string skipped;
  for (int field = 3; field < 22; ++field) {
    fields >> skipped;
  }
  uint64_t born = 0;
  fields >> born;
  return born;
#endif
}

struct NativeHost {
  pid_t pid;
  uint64_t born;

  bool IsRunning() const {
    return born && IsRunningChild(pid) && BirthOf(pid) == born;
  }

  std::string NameForScript() const {
#if defined(__APPLE__)
    const uint64_t birth = born / 1000000;
#else
    const uint64_t birth = born;
#endif
    return std::to_string(pid) + ":" + std::to_string(birth);
  }
};

class NativeHosts {
 public:
  void Started(NativeHost started) {
    std::erase_if(hosts_,
                  [](const NativeHost& host) { return !host.IsRunning(); });
    hosts_.push_back(started);
  }

  size_t followed() const { return hosts_.size(); }

  std::vector<std::string> CommandToEndThemAfterQuit() const {
    std::vector<std::string> command = {"/bin/sh", "-c", kEndHostsAfterQuit,
                                        "sh"};
    for (const NativeHost& host : hosts_) {
      if (host.IsRunning()) {
        command.push_back(host.NameForScript());
      }
    }
    if (command.size() == 4) {
      command.clear();
    }
    return command;
  }

 private:
  std::vector<NativeHost> hosts_;
};

}

#endif
