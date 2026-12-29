#ifndef ARDIA_DESKTOP_AC_DESKTOP_LAUNCH_POLICY_H_
#define ARDIA_DESKTOP_AC_DESKTOP_LAUNCH_POLICY_H_

#include <string_view>

namespace ardia::desktop_launch {

inline constexpr std::string_view kDisabledFeatures =
    "EnableHangWatcher,EnableHangWatcherOnGpuProcess";
inline constexpr char kDisableStackProfiler[] = "disable-stack-profiler";

template <typename CommandLine, typename DisableDefaults>
void Apply(CommandLine* command, DisableDefaults disable_defaults) {
  disable_defaults(command, kDisabledFeatures);
  if (!command->HasSwitch(kDisableStackProfiler)) {
    command->AppendSwitch(kDisableStackProfiler);
  }
}

}

#endif
