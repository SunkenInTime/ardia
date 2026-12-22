#ifndef ARDIA_DESKTOP_AC_DESKTOP_LAUNCH_POLICY_H_
#define ARDIA_DESKTOP_AC_DESKTOP_LAUNCH_POLICY_H_

#include <string_view>

namespace ardia::desktop_launch {

inline constexpr std::string_view kDisabledFeatures =
    "EnableHangWatcher,EnableHangWatcherOnGpuProcess,"
    "DevToolsAcceptDebuggingConnections,"
    "AutofillAiWalletPrivatePasses,SettingsGlowupJourneys,"
    "OptimizationHints,OptimizationTargetPrediction,"
    "SegmentationPlatform,LensOverlay,Compose,ShoppingList,BrowsingTopics,"
    "ScalableFrameEviction,TabHoverCardImages";
inline constexpr std::string_view kEnabledFeatures =
    "AlignWakeUps,"
    "ImprovedStartupBestEffortDelay:StartupDelayStopOnLoadingTimedOut/true";
inline constexpr char kDisableStackProfiler[] = "disable-stack-profiler";

template <typename CommandLine, typename DisableDefaults,
          typename EnableDefaults>
void Apply(CommandLine* command,
           DisableDefaults disable_defaults,
           EnableDefaults enable_defaults) {
  disable_defaults(command, kDisabledFeatures);
  enable_defaults(command, kEnabledFeatures);
  if (!command->HasSwitch(kDisableStackProfiler)) {
    command->AppendSwitch(kDisableStackProfiler);
  }
}

}

#endif
