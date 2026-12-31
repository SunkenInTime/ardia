import os
import pathlib
import re
import runpy
import shutil
import subprocess
import tempfile
import unittest
from support import SOURCE, DESKTOP_SOURCE, REPO, method


SHARED = SOURCE.parents[1] / 'core/src'
RUST_PARSERS = 'UseRustCborParser,UseRustCborWriter,HttpChunkedDecoderInRust'
VIZ_DISCARD = 'VizBufferQueueDiscardOnVisibilityChange'
MACOS_ONLY_LAUNCH_FEATURES = {
    'AsyncLiveResize': 'macOS NSWindow live resize only',
    'MacAppCodeSignClone': 'macOS code signature clone only',
    'MacOcclusionForceShutoff': 'macOS occlusion only',
    'TimerSlackMac': 'macOS timers only',
    'PersistFailedLaunchState': 'macOS sandboxes the network service by default (#15979)',
    'PwaNavigationCapturing': 'macOS opens links in installed apps itself (#10038)',
    'HoldCompositorWhileOccluded': 'patched only in the mac series',
    'SuppressFullscreenFromUnfocusedView': 'macOS key window full screen only',
    'DeferSpellcheckInitialization': 'BUILDFLAG(IS_MAC) only in Chromium 159 (chrome/common/chrome_features.cc:191)',
    'WebContentsDiscard': 'Linux enables it in chromium-linux-auto-pip.patch; the Windows WebUI shell has not',
    'BrowserInitiatedAutomaticPictureInPicture': 'Linux enables it in chromium-linux-auto-pip.patch; Windows does not',
    'InfiniteTabsFreezing': 'tab freezing ships only on macOS (#11703)',
    'CPUMeasurementInFreezingPolicy': 'tab freezing ships only on macOS (#11703)',
    'LazyKeyedServiceInstantiation': 'needs extension parameters only the macOS engine applies (#11704)',
    'OptimizationGuideModelDownloading': 'not confirmed in Chromium 159.0.8154.112 optimization_guide_features.cc',
    'OptimizationGuideOnDeviceModel': 'not confirmed in Chromium 159.0.8154.112 optimization_guide_features.cc',
    'HistoryEmbeddings': 'components/history_embeddings absent in Chromium 159.0.8154.112',
    'TabOrganization': 'chrome/browser/ui/tabs/organization absent in Chromium 159.0.8154.112',
    'InterestGroupStorage': 'not confirmed in Chromium 159.0.8154.112 blink/common/features.cc',
    'AttributionReportingCrossAppWeb': 'not confirmed in Chromium 159.0.8154.112 network or attribution_reporting features',
    'SettingsGlowupJourneys': 'the hosted Windows shell turns it off itself (#2326); no gain measured elsewhere (#11701)',
    **dict.fromkeys([
        'AlignWakeUps', 'AutofillAiWalletPrivatePasses', 'BrowsingTopics', 'Compose', 'ImprovedStartupBestEffortDelay',
        'LensOverlay', 'OptimizationHints', 'OptimizationTargetPrediction', 'ScalableFrameEviction',
        'SegmentationPlatform', 'ShoppingList', 'TabHoverCardImages',
    ], 'no idle or launch gain measured on Linux or Windows (#11701)'),
}
MACOS_ONLY_LAUNCH_SWITCHES = {
    '--user-data-dir': 'set outside the parts of startup compared here',
    '--profile-directory': 'set outside the parts of startup compared here',
    '--enable-smooth-scrolling': 'effect on Linux and Windows not measured (#11701)',
}

FIXTURE = r'''
#pragma once
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <new>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>
#define LOG(level) std::cerr
namespace base {
class FilePath {
 public:
  FilePath() = default;
  explicit FilePath(std::string path) : path_(std::move(path)) {}
  bool empty() const { return path_.empty(); }
  const std::string& value() const { return path_; }
  FilePath Append(std::string_view name) const { return FilePath(path_ + "/" + std::string(name)); }
  bool operator==(const FilePath&) const = default;
 private:
  std::string path_;
};
inline bool PathExists(const FilePath& path) {
  std::error_code error;
  return std::filesystem::exists(path.value(), error);
}
inline bool ReadFileToStringWithMaxSize(const FilePath& path, std::string* contents, size_t limit) {
  if (path.value() == "/sys/module/nvidia/version") {
    const char* version = std::getenv("FIXTURE_NVIDIA_VERSION");
    if (!version) return false;
    *contents = version;
    return contents->size() <= limit;
  }
  FILE* file = std::fopen(path.value().c_str(), "rb");
  if (!file) return false;
  contents->clear();
  char buffer[64];
  size_t count = 0;
  while ((count = std::fread(buffer, 1, sizeof(buffer), file)) > 0) contents->append(buffer, count);
  std::fclose(file);
  if (contents->size() > limit) {
    contents->resize(limit);
    return false;
  }
  return true;
}
inline std::string proc_cmdline;
inline bool ReadFileToString(const FilePath& path, std::string* contents) {
  if (path.value() != "/proc/self/cmdline" || proc_cmdline.empty()) return false;
  *contents = proc_cmdline;
  return true;
}
enum BasePathKey { DIR_EXE };
class PathService {
 public:
  static bool Get(int, FilePath* path) {
    const char* directory = std::getenv("FIXTURE_EXE_DIR");
    *path = FilePath(directory ? directory : "");
    return directory != nullptr;
  }
};
template <typename T>
class NoDestructor {
 public:
  NoDestructor() { new (storage_) T(); }
  T& operator*() { return *reinterpret_cast<T*>(storage_); }
  T* operator->() { return reinterpret_cast<T*>(storage_); }
 private:
  alignas(T) unsigned char storage_[sizeof(T)];
};
inline FilePath MakeAbsoluteFilePath(const FilePath& path) {
  std::error_code error;
  auto resolved = std::filesystem::canonical(path.value(), error);
  return error ? FilePath() : FilePath(resolved.string());
}
enum WhitespaceHandling { KEEP_WHITESPACE, TRIM_WHITESPACE };
enum SplitResult { SPLIT_WANT_ALL, SPLIT_WANT_NONEMPTY };
enum TrimPositions { TRIM_ALL };
inline std::string_view TrimWhitespaceASCII(std::string_view text, TrimPositions) {
  constexpr std::string_view whitespace = " \t\n\v\f\r";
  const auto first = text.find_first_not_of(whitespace);
  return first == std::string_view::npos ? std::string_view() :
      text.substr(first, text.find_last_not_of(whitespace) - first + 1);
}
inline bool IsStringASCII(std::string_view text) {
  for (unsigned char c : text) if (c > 127) return false;
  return true;
}
inline std::vector<std::string> SplitString(std::string_view text, std::string_view separator,
                                          WhitespaceHandling whitespace, SplitResult split) {
  std::vector<std::string> parts;
  if (text.empty()) return parts;
  for (;;) {
    const auto comma = text.find_first_of(separator);
    auto part = text.substr(0, comma);
    if (whitespace == TRIM_WHITESPACE) part = TrimWhitespaceASCII(part, TRIM_ALL);
    if (split == SPLIT_WANT_ALL || !part.empty()) parts.emplace_back(part);
    if (comma == std::string_view::npos) break;
    text.remove_prefix(comma + separator.size());
  }
  return parts;
}
inline std::string JoinString(const std::vector<std::string>& parts, std::string_view separator) {
  std::string joined;
  for (const std::string& part : parts) {
    if (!joined.empty()) joined += separator;
    joined += part;
  }
  return joined;
}
inline std::string NumberToString(size_t number) { return std::to_string(number); }
class CommandLine {
 public:
  CommandLine() = default;
  explicit CommandLine(const std::vector<std::string>& argv) : argv_{argv.front()} {
    bool switches = true;
    for (size_t i = 1; i < argv.size(); ++i) {
      const std::string& argument = argv[i];
      if (switches && argument == "--") {
        switches = false;
      } else if (switches && argument.starts_with("--")) {
        const auto equals = argument.find('=');
        if (equals == std::string::npos) AppendSwitch(argument.substr(2));
        else AppendSwitchNative(argument.substr(2, equals - 2), argument.substr(equals + 1));
      } else {
        AppendArgNative(argument);
      }
    }
  }
  static CommandLine* ForCurrentProcess() { static CommandLine command; return &command; }
  std::vector<std::string> Switches() const { return {argv_.begin() + 1, argv_.begin() + begin_args_}; }
  bool HasSwitch(std::string_view name) const { return switches_.contains(name); }
  std::string GetSwitchValueASCII(std::string_view name) const {
    auto found = switches_.find(name);
    return found == switches_.end() ? "" : found->second;
  }
  std::string GetSwitchValueNative(std::string_view name) const { return GetSwitchValueASCII(name); }
  FilePath GetSwitchValuePath(std::string_view name) const { return FilePath(GetSwitchValueASCII(name)); }
  void AppendSwitch(std::string_view name) { AppendSwitchNative(name, ""); }
  void AppendSwitchASCII(std::string_view name, const std::string& value) { AppendSwitchNative(name, value); }
  void AppendSwitchNative(std::string_view name, const std::string& value) {
    switches_[std::string(name)] = value;
    std::string argument = "--" + std::string(name);
    if (!value.empty()) argument += "=" + value;
    argv_.insert(argv_.begin() + begin_args_, std::move(argument));
    ++begin_args_;
  }
  void RemoveSwitch(std::string_view name) {
    switches_.erase(std::string(name));
    const std::string bare = "--" + std::string(name);
    for (size_t i = 1; i < begin_args_;) {
      if (argv_[i] == bare || argv_[i].starts_with(bare + "=")) {
        argv_.erase(argv_.begin() + i);
        --begin_args_;
      } else {
        ++i;
      }
    }
  }
  size_t SwitchCount(std::string_view name) const {
    const std::string bare = "--" + std::string(name);
    size_t count = 0;
    for (size_t i = 1; i < begin_args_; ++i) {
      count += argv_[i] == bare || argv_[i].starts_with(bare + "=");
    }
    return count;
  }
  void AppendArgNative(const std::string& argument) { argv_.push_back(argument); }
  std::vector<std::string> GetArgs() const { return {argv_.begin() + begin_args_, argv_.end()}; }
  const std::vector<std::string>& argv() const { return argv_; }
 private:
  std::map<std::string, std::string, std::less<>> switches_;
  std::vector<std::string> argv_ = {"ardia"};
  size_t begin_args_ = 1;
};
class Environment {
 public:
  static auto Create() { return std::make_unique<Environment>(); }
  std::optional<std::string> GetVar(const std::string& name) {
    const char* value = std::getenv(name.c_str());
    return value ? std::optional<std::string>(value) : std::nullopt;
  }
};
class DictValue;
class ListValue {};
class Value {
 public:
  Value() = default;
  explicit Value(bool value) : boolean(value), none(false) {}
  explicit Value(const std::string& value) : text(value), none(false) {}
  explicit Value(DictValue&& value);
  explicit Value(ListValue&&) : none(false) {}
  std::shared_ptr<DictValue> dict;
  std::string text;
  bool boolean = false;
  bool none = true;
};
class DictValue {
 public:
  template <typename T> void Set(std::string_view key, T&& value) {
    values.insert_or_assign(std::string(key), Value(std::forward<T>(value)));
  }
  const Value& At(std::string_view key) const { return values.at(std::string(key)); }
  std::map<std::string, Value> values;
};
inline Value::Value(DictValue&& value) : dict(std::make_shared<DictValue>(std::move(value))), none(false) {}
}
namespace switches {
inline constexpr char kUserDataDir[] = "user-data-dir";
inline constexpr char kNoStartupWindow[] = "no-startup-window";
inline constexpr char kProfileDirectory[] = "profile-directory";
inline constexpr char kNoFirstRun[] = "no-first-run";
inline constexpr char kNoDefaultBrowserCheck[] = "no-default-browser-check";
inline constexpr char kHideCrashRestoreBubble[] = "hide-crash-restore-bubble";
inline constexpr char kProcessType[] = "type";
inline constexpr char kEnableFeatures[] = "enable-features";
inline constexpr char kGpuProcess[] = "gpu-process";
inline constexpr char kDiskCacheSize[] = "disk-cache-size";
}
'''

HARNESS = r'''
#include <algorithm>
#include <cassert>
#include "ardia/core/ac_launch_switches.h"
#include "ardia/desktop/ac_desktop_launch_policy.h"
#include "ardia/desktop/ac_desktop_memory_policy.h"
#include "ardia/linux/ac_linux_hand_off_launch.h"
#include "ardia/linux/ac_linux_launch_config.h"
#include "base/command_line.h"
#include "chrome/browser/ardia/ac_ipc_channel.h"
namespace ardiacore {
int hand_off_launches = 0;
std::string hand_off_data_dir;
std::vector<std::string> hand_off_argv;
void SetLinuxHandOffLaunch(std::string data_dir, std::vector<std::string> launch_argv) {
  ++hand_off_launches;
  hand_off_data_dir = std::move(data_dir);
  hand_off_argv = std::move(launch_argv);
}
}
int main(int argc, char** argv) {
  assert(argc >= 4);
  const std::string scenario = argv[1];
  const std::string_view example_experiment = "example";
  auto* command = base::CommandLine::ForCurrentProcess();
  const bool raw_mode = scenario == "app-library-data-dir" || scenario == "out-of-process-profile" ||
                        scenario.starts_with("launch-args") ||
                        scenario == "disk-cache-size-raw" || scenario == "memory";
  if (raw_mode) {
    if (scenario == "launch-args-emulated") base::proc_cmdline.append("/media/rosetta/rosetta", 23);
    if (scenario == "launch-args-foreign") base::proc_cmdline.append("other", 6);
    else base::proc_cmdline.append("ardia", 6);
    for (int i = 4; i < argc; ++i) {
      base::proc_cmdline.append(argv[i]);
      base::proc_cmdline.push_back('\0');
    }
  }
  ardiacore::CaptureLinuxLaunchArgs();
  bool parse_switches = true;
  for (int i = 4; i < argc; ++i) {
    const std::string argument = argv[i];
    if (raw_mode) {
      parse_switches &= base::TrimWhitespaceASCII(argument, base::TRIM_ALL) != "--";
      if (parse_switches && argument.starts_with("--") && argument.size() > 2) {
        const std::string body = argument.substr(2);
        const auto equals = body.find('=');
        if (equals == std::string::npos) command->AppendSwitch(body);
        else command->AppendSwitchNative(body.substr(0, equals), body.substr(equals + 1));
      } else {
        command->AppendArgNative(argument);
      }
      continue;
    }
    const auto equals = argument.find('=');
    if (equals == std::string::npos) command->AppendSwitch(argument);
    else command->AppendSwitchNative(argument.substr(0, equals), argument.substr(equals + 1));
  }
  ardiacore::InitializeLinuxLaunchConfig();
  ardiacore::InitializeLinuxLaunchConfig();
  if (scenario == "memory") {
    for (const auto& arg : command->argv()) std::cout << arg << '\n';
    return 0;
  }
  assert(ardia::ipc::holds == (command->HasSwitch("ardia-out-of-process-engine") && !command->HasSwitch("type") ? 1 : 0));
  assert(ardiacore::hand_off_launches == (ardiacore::LinuxAppLibraryMode() ? 1 : 0));
  const bool own_no_startup_window = std::getenv("FIXTURE_OWN_NO_STARTUP_WINDOW") != nullptr;
  const bool own_profile = scenario == "out-of-process-profile";
  assert(std::ranges::none_of(ardiacore::hand_off_argv, [own_no_startup_window, own_profile](const std::string& arg) {
    return (arg == "--no-startup-window" && !own_no_startup_window) || arg == "--background" ||
           (arg.starts_with("--user-data-dir") && !own_profile);
  }));
  ardiacore::DecideTestGateAtStartup();
  assert(ardiacore::SignedForDistribution());
  assert(!ardiacore::TestInstance());
  assert(!ardiacore::TestFlag("reauth"));
  assert(!ardiacore::TestValue("reauth"));
  assert(!ardiacore::Traced("profileGate"));
  assert(!ardiacore::SwitchOn("newTabPrewarm"));
  const std::string_view unregistered_switch = "unknownDefaultOn";
  const std::string_view unregistered_experiment = "unknownDefaultOff";
  assert(ardiacore::SwitchOn(unregistered_switch));
  assert(!ardiacore::SwitchOverride(unregistered_experiment).value_or(false));
  auto config = ardiacore::LinuxLaunchConfig(base::FilePath(argv[2]), base::FilePath(argv[3]));
  assert(config.values.size() == 9);
  assert(config.At("dataDirectory").text == argv[2]);
  assert(config.At("configDirectory").text == std::string(argv[3]) + "/config");
  assert(!config.At("testInstance").boolean);
  assert(config.At("test").dict->values.empty());
  assert(!config.At("switches").dict->At("newTabPrewarm").boolean);
  const std::string desktop_defaults = "," + std::string(ardia::desktop_launch::kDisabledFeatures) +
                                       "," + std::string(ardia::desktop_memory::kDisabledFeatures);
  if (scenario == "defaults") {
    assert(!ardiacore::TestFlag("mediaRouteProvider"));
    assert(command->GetSwitchValueASCII("disable-features") ==
           "DevToolsAcceptDebuggingConnections,MemoryMeasurementInFreezingPolicy" + desktop_defaults);
    assert(command->SwitchCount("disable-features") == 1);
    assert(command->GetSwitchValueASCII("disk-cache-size") == "536870912");
    assert(command->SwitchCount("disk-cache-size") == 1);
    assert(!ardiacore::BackgroundInstance());
    assert(!config.At("isolated").boolean);
    assert(config.At("instance").dict->values.empty());
  } else if (scenario == "frozen-memory-poll") {
    const char* expected_disabled = std::getenv("FIXTURE_DISABLED_FEATURES");
    const char* expected_enabled = std::getenv("FIXTURE_ENABLED_FEATURES");
    assert(expected_disabled != nullptr);
    assert(expected_enabled != nullptr);
    assert(command->GetSwitchValueASCII("disable-features") == std::string(expected_disabled) + desktop_defaults);
    assert(command->SwitchCount("disable-features") == 1);
    assert(command->GetSwitchValueASCII("enable-features") == std::string(expected_enabled));
    assert(command->SwitchCount("enable-features") == 1);
  } else if (scenario == "test-cast-sink") {
    assert(ardiacore::TestFlag("mediaRouteProvider"));
    assert(!ardiacore::TestFlag("reauth"));
    assert(!ardiacore::TestInstance());
  } else if (scenario == "no-test-cast-sink") {
    assert(!ardiacore::TestFlag("mediaRouteProvider"));
  } else if (scenario == "test-authority") {
    assert(ardiacore::BackgroundInstance());
    assert(!config.At("isolated").boolean);
  } else if (scenario == "background") {
    assert(ardiacore::BackgroundInstance());
    assert(ardiacore::LinuxPrivateClipboard());
  } else if (scenario == "private-clipboard-only") {
    assert(!ardiacore::BackgroundInstance());
    assert(ardiacore::LinuxPrivateClipboard());
  } else if (scenario == "foreground") {
    assert(!ardiacore::BackgroundInstance());
    assert(!ardiacore::LinuxPrivateClipboard());
  } else if (scenario == "environment") {
    assert(ardiacore::BackgroundInstance());
    assert(config.At("background").boolean);
    assert(config.At("instance").dict->At("downloadsDir").text == "/tmp/downloads");
    assert(config.At("instance").dict->values.size() == 1);
    assert(ardiacore::SwitchOverride(example_experiment).value_or(false));
    assert(config.At("isolated").boolean);
  } else if (scenario == "hyprland") {
    assert(ardiacore::InstanceValue("hyprland-runtime-dir") == "/run/user/1000");
    assert(ardiacore::InstanceValue("hyprland-instance") == "abc_123");
    assert(config.At("instance").dict->values.empty());
  } else if (scenario == "hyprland-cli") {
    assert(ardiacore::InstanceValue("hyprland-runtime-dir") == "/tmp/cli-runtime");
    assert(ardiacore::InstanceValue("hyprland-instance") == "cli_instance");
  } else if (scenario == "no-hyprland") {
    assert(!ardiacore::InstanceValue("hyprland-runtime-dir"));
    assert(!ardiacore::InstanceValue("hyprland-instance"));
  } else if (scenario == "precedence") {
    assert(!ardiacore::SwitchOverride(example_experiment).value_or(false));
    assert(!ardiacore::SwitchOverride("malformed"));
    assert(ardiacore::InstanceValue("downloads-dir") == "/tmp/cli");
    assert(config.At("instance").dict->At("downloadsDir").text == "/tmp/cli");
    assert(!config.At("isolated").boolean);
  } else if (scenario == "approval") {
    assert(command->GetSwitchValueASCII("disable-features") ==
           "DevToolsAcceptDebuggingConnections:x,DevToolsAcceptDebuggingConnections,"
           "MemoryMeasurementInFreezingPolicy" + desktop_defaults);
    assert(command->SwitchCount("disable-features") == 1);
    assert(command->GetSwitchValueASCII("enable-features") ==
           "V8ConcurrentSparkplug,V8ConcurrentSparkplugHighPriorityThreads,"
           "V8ConcurrentMaglevHighPriorityThreads,V8ConcurrentMarkingHighPriorityThreads,"
           "Canvas2dDeferredFlush,VizBufferQueueDiscardOnVisibilityChange,"
           "UseRustCborParser,UseRustCborWriter,HttpChunkedDecoderInRust");
    assert(command->SwitchCount("enable-features") == 1);
  } else if (scenario == "qualified-features") {
    assert(command->GetSwitchValueASCII("enable-features") ==
           "V8ConcurrentSparkplug.A:V8ConcurrentSparkplugMaxThreads/2,"
           "*V8ConcurrentMaglevHighPriorityThreads,"
           "V8ConcurrentSparkplugHighPriorityThreads,V8ConcurrentMarkingHighPriorityThreads,"
           "Canvas2dDeferredFlush,VizBufferQueueDiscardOnVisibilityChange,"
           "UseRustCborParser,UseRustCborWriter,HttpChunkedDecoderInRust");
    assert(command->SwitchCount("enable-features") == 1);
  } else if (scenario == "user-features") {
    assert(command->GetSwitchValueASCII("disable-features") ==
           "HardwareMediaKeyHandling,DevToolsAcceptDebuggingConnections,"
           "MemoryMeasurementInFreezingPolicy" + desktop_defaults);
    assert(command->SwitchCount("disable-features") == 1);
    ardiacore::MergeLinuxFeatures(command, "enable-features",
                                  "BrowserInitiatedAutomaticPictureInPicture,WebContentsDiscard");
    ardiacore::MergeLinuxFeatures(command, "enable-features", "WebContentsDiscard, WebUICodeCache");
    assert(command->GetSwitchValueASCII("enable-features") ==
           "Example,V8ConcurrentSparkplug<Trial,V8ConcurrentSparkplugHighPriorityThreads,"
           "V8ConcurrentMaglevHighPriorityThreads,V8ConcurrentMarkingHighPriorityThreads,"
           "Canvas2dDeferredFlush,VizBufferQueueDiscardOnVisibilityChange,"
           "UseRustCborParser,UseRustCborWriter,HttpChunkedDecoderInRust,"
           "BrowserInitiatedAutomaticPictureInPicture,WebContentsDiscard,"
           "WebUICodeCache");
    assert(command->SwitchCount("enable-features") == 1);
    ardiacore::MergeLinuxFeatures(command, "disable-features", "HardwareMediaKeyHandling");
    assert(command->GetSwitchValueASCII("disable-features") ==
           "HardwareMediaKeyHandling,DevToolsAcceptDebuggingConnections,"
           "MemoryMeasurementInFreezingPolicy" + desktop_defaults);
    assert(command->SwitchCount("disable-features") == 1);
    ardiacore::MergeLinuxFeatures(command, "force-fieldtrials", "");
    assert(!command->HasSwitch("force-fieldtrials") && command->SwitchCount("force-fieldtrials") == 0);
  } else if (scenario == "child") {
    assert(!command->HasSwitch("process-per-site"));
    assert(!command->HasSwitch("js-flags"));
    assert(!command->HasSwitch("disable-features"));
    assert(!command->HasSwitch("enable-features"));
    assert(!command->HasSwitch("disk-cache-size"));
    assert(!ardiacore::BackgroundInstance());
    assert(!ardiacore::SwitchOverride(example_experiment).value_or(false));
    assert(config.At("instance").dict->values.empty());
  } else if (scenario == "empty-cli") {
    assert(!ardiacore::SwitchOverride(example_experiment).value_or(false));
    assert(config.At("instance").dict->values.empty());
  } else if (scenario == "commas") {
    assert(ardiacore::InstanceValue("downloads-dir") == "/tmp/N05 downloads,review,part=two,, last");
    assert(config.At("instance").dict->At("downloadsDir").text == "/tmp/N05 downloads,review,part=two,, last");
    assert(config.At("instance").dict->values.size() == 1);
  } else if (scenario == "package") {
    const char* expected = std::getenv("FIXTURE_VERSION");
    const char* directory = std::getenv("FIXTURE_PACKAGE_DIR");
    assert(ardiacore::LinuxPackage().directory.value() == (directory ? directory : ""));
    if (expected) assert(ardiacore::LinuxPackage().version == std::string(expected));
    else assert(!ardiacore::LinuxPackage().version);
  } else if (scenario == "cli") {
    const auto& cli = ardiacore::LinuxCli();
    const auto expect = [](const std::optional<std::string>& value, const char* name) {
      const char* wanted = std::getenv(name);
      if (wanted) assert(value == std::string(wanted));
      else assert(!value);
    };
    expect(cli.home, "FIXTURE_CLI_HOME");
    expect(cli.bin_dir, "FIXTURE_CLI_BIN_DIR");
    expect(cli.url, "FIXTURE_CLI_URL");
    expect(cli.default_home, "FIXTURE_CLI_DEFAULT_HOME");
    assert(cli.isolated == (std::getenv("FIXTURE_ISOLATED") != nullptr));
  } else if (scenario == "desktop") {
    const auto& desktop = ardiacore::LinuxDesktop();
    const auto joined = [](const std::vector<std::string>& entries) {
      std::string text;
      for (const std::string& entry : entries) text += entry + "|";
      return text;
    };
    const char* autostart = std::getenv("FIXTURE_AUTOSTART");
    if (autostart) assert(desktop.autostart_directory == std::string(autostart));
    else assert(!desktop.autostart_directory);
    const char* search = std::getenv("FIXTURE_SEARCH_PATH");
    assert(joined(desktop.search_path) == (search ? search : ""));
  } else if (scenario == "versions") {
    assert(ardiacore::WellFormedLinuxVersion("0.2.44\n") == std::string("0.2.44"));
    assert(ardiacore::WellFormedLinuxVersion(" 0.2.44-nightly.3 \n\n") == std::string("0.2.44-nightly.3"));
    assert(!ardiacore::WellFormedLinuxVersion(""));
    assert(!ardiacore::WellFormedLinuxVersion("\n"));
    assert(!ardiacore::WellFormedLinuxVersion("v0.2.44\n"));
    assert(!ardiacore::WellFormedLinuxVersion("0.2.44\n0.2.45\n"));
    assert(!ardiacore::WellFormedLinuxVersion("0.2.44 beta\n"));
    assert(!ardiacore::WellFormedLinuxVersion("0.2/44\n"));
    assert(!ardiacore::WellFormedLinuxVersion(std::string(65, '1')));
  } else if (scenario == "null-directory") {
    assert(config.At("dataDirectory").none);
    assert(!config.At("isolated").boolean);
  } else if (scenario == "app-library-data-dir") {
    assert(ardiacore::LinuxAppLibraryMode());
    assert(command->HasSwitch("no-startup-window"));
    assert(command->HasSwitch("ardia-added-no-startup-window") == !own_no_startup_window);
    const char* own_directory = std::getenv("FIXTURE_OWN_PROFILE_DIRECTORY");
    assert(command->HasSwitch("profile-directory") == (own_directory != nullptr));
    ardiacore::StartLinuxAppInItsOwnProfile();
    assert(command->GetSwitchValueASCII("profile-directory") == std::string(own_directory ? own_directory : "Default"));
    assert(command->SwitchCount("profile-directory") == 1);
    const char* expected = std::getenv("FIXTURE_EXPECTED_DATA_DIR");
    assert(expected != nullptr);
    assert(command->GetSwitchValueNative("ardia-data-dir") == std::string(expected));
    assert(command->GetSwitchValueNative("user-data-dir") == std::string(expected) + "/Chromium");
    assert(command->GetSwitchValueASCII("disk-cache-size") == "536870912");
    assert(command->SwitchCount("disk-cache-size") == 1);
    assert(ardiacore::hand_off_data_dir == std::string(expected));
    assert(!ardiacore::hand_off_argv.empty());
    assert(ardiacore::hand_off_argv.front() == "ardia");
    if (const char* passed = std::getenv("FIXTURE_LAUNCH_ARG")) {
      assert(std::ranges::find(ardiacore::hand_off_argv, std::string(passed)) != ardiacore::hand_off_argv.end());
    }
  } else if (scenario == "out-of-process-profile") {
    assert(ardiacore::hand_off_data_dir == "/tmp/engine-profile");
    assert(command->GetSwitchValueNative("ardia-data-dir") == "/tmp/engine-profile");
    assert(command->GetSwitchValueNative("user-data-dir") == "/tmp/engine-profile");
  } else if (scenario.starts_with("launch-args")) {
    std::string joined;
    for (const std::string& argument : ardiacore::LinuxLaunchArgs()) joined += argument + "|";
    const char* expected = std::getenv("FIXTURE_LAUNCH_ARGS");
    assert(expected != nullptr);
    assert(joined == expected);
  } else if (scenario == "disk-cache-size" || scenario == "disk-cache-size-raw") {
    const char* expected = std::getenv("FIXTURE_DISK_CACHE_SIZE");
    assert(expected != nullptr);
    assert(command->HasSwitch("disk-cache-size"));
    assert(command->GetSwitchValueASCII("disk-cache-size") == std::string(expected));
    assert(command->SwitchCount("disk-cache-size") == 1);
  } else if (scenario == "app-library-inactive") {
    assert(!ardiacore::LinuxAppLibraryMode());
    ardiacore::StartLinuxAppInItsOwnProfile();
    assert(!command->HasSwitch("profile-directory"));
  } else {
    assert(false);
  }
}
'''

STARTUP_HARNESS = r'''
#include <cassert>
#include "fixture.h"
void BasicStartupComplete() {
STARTUP_FEATURES
}
int main() {
  auto* command = base::CommandLine::ForCurrentProcess();
  command->AppendSwitchNative("enable-features", "Stale");
  command->AppendSwitchNative("enable-features", "WebContentsDiscardV2,Example,WebContentsDiscard");
  const std::string expected =
      "WebContentsDiscardV2,Example,WebContentsDiscard,BrowserInitiatedAutomaticPictureInPicture,WebUICodeCache";
  BasicStartupComplete();
  assert(command->GetSwitchValueASCII("enable-features") == expected);
  assert(command->SwitchCount("enable-features") == 1);
  BasicStartupComplete();
  BasicStartupComplete();
  assert(command->GetSwitchValueASCII("enable-features") == expected);
  assert(command->SwitchCount("enable-features") == 1);
}
'''


RESTART_HARNESS = r'''
#include <cassert>
#include "ardia/core/ac_launch_switches.h"
#include "ardia/linux/ac_linux_hand_off_launch.h"
#include "ardia/linux/ac_linux_launch_config.h"
#include "base/command_line.h"
#include "base/environment.h"
namespace ardiacore {
void SetLinuxHandOffLaunch(std::string, std::vector<std::string>) {}
bool IsRunningOnWayland() {
  return base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("ozone-platform") != "x11";
}
WAYLAND_SWITCHES
PREPARE_X11_RELAUNCH
}
int main(int argc, char** argv) {
  std::vector<std::string> typed = {"ardia"};
  typed.insert(typed.end(), argv + 1, argv + argc);
  for (const std::string& argument : typed) base::proc_cmdline.append(argument.c_str(), argument.size() + 1);
  auto* command = base::CommandLine::ForCurrentProcess();
  *command = base::CommandLine(typed);
  if (!std::getenv("FIXTURE_NO_PROC")) ardiacore::CaptureLinuxLaunchArgs();
  ardiacore::InitializeLinuxLaunchConfig();
  if (std::getenv("FIXTURE_FAILED_WAYLAND_START")) assert(ardiacore::PrepareX11Relaunch());
  for (const auto& value : command->Switches()) std::cout << "switch " << value << '\n';
  for (const auto& value : command->GetArgs()) {
    if (value != "--") std::cout << "arg " << value << '\n';
  }
  for (const auto& value : ardiacore::LinuxLaunchArgs()) std::cout << "app " << value << '\n';
}
'''

SWITCHES_A_CHROMIUM_RESTART_DROPS = {'app', 'app-id', 'force-first-run', 'guest', 'incognito', 'make-default-browser',
                                     'no-startup-window', 'restore-last-session'}


def chromium_restart(launched):
    kept = [switch for switch in launched['switch']
            if switch[2:].split('=', 1)[0] not in SWITCHES_A_CHROMIUM_RESTART_DROPS]
    return [*kept, '--restart']


class LaunchSwitchTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp = tempfile.TemporaryDirectory(prefix='ardia-launch-test-')
        cls.root = pathlib.Path(cls.temp.name)
        for header in ('base/base_paths.h', 'base/no_destructor.h', 'base/path_service.h', 'base/command_line.h', 'base/environment.h', 'base/files/file_path.h', 'base/files/file_util.h', 'base/logging.h', 'base/strings/string_number_conversions.h', 'base/strings/string_split.h', 'base/strings/string_util.h', 'base/values.h', 'chrome/common/chrome_switches.h', 'content/public/common/content_switches.h'):
            path = cls.root / header
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('#include "fixture.h"\n')
        (cls.root / 'fixture.h').write_text(FIXTURE)
        channel = cls.root / 'chrome/browser/ardia/ac_ipc_channel.h'
        channel.parent.mkdir(parents=True, exist_ok=True)
        channel.write_text('#pragma once\nnamespace ardia::ipc {\ninline int holds = 0;\ninline void HoldShellSocket() { ++holds; }\n}\n')
        harness = cls.root / 'harness.cc'
        harness.write_text(HARNESS)
        cls.binary = cls.root / 'launch-test'
        result = subprocess.run([shutil.which('clang++') or 'c++', '-std=c++20', '-Wall', '-Wextra', '-Werror', '-I', str(cls.root), '-I', str(SOURCE), '-I', str(DESKTOP_SOURCE), '-I', str(SHARED), str(SOURCE / 'ardia/core/ac_launch_switches_linux.cc'), str(harness), '-o', str(cls.binary)], capture_output=True, text=True, timeout=30)
        if result.returncode:
            cls.temp.cleanup()
            raise AssertionError(result.stdout + result.stderr)
        cls.user = cls.root / 'userdata'
        cls.user.mkdir()
        cls.alias = cls.root / 'alias'
        cls.alias.symlink_to(cls.user, target_is_directory=True)

    @classmethod
    def tearDownClass(cls):
        cls.temp.cleanup()

    def run_case(self, scenario, *args, environment=None, directory=None):
        env = {key: value for key, value in os.environ.items() if not key.startswith('ARDIA_') and key != 'HYPRLAND_INSTANCE_SIGNATURE'}
        env.update(environment or {})
        result = subprocess.run([str(self.binary), scenario, str(self.root) if directory is None else directory, str(self.user), *args], env=env, capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        return result

    def test_production_defaults_and_disabled_prewarm(self):
        self.run_case('defaults')

    @classmethod
    def other_launchers(cls):
        if not hasattr(cls, 'launchers'):
            for source in (REPO / 'crates/engine/src/launch.rs', REPO / 'crates/engine/src/launch'):
                (cls.root / source.name).symlink_to(source)
            rust = cls.root / 'mac'
            subprocess.run(['rustc', '--edition=2024', '-Adead_code', '-Ccodegen-units=1', '-', '-o', rust],
                           cwd=cls.root, check=True, text=True, input="""
#[path = "."]
mod platform {
    #[path = "launch/macos.rs"]
    pub(crate) mod launch;
}
mod launch;
fn main() {
    let mut options = launch::LaunchOptions::new("/tmp/Chromium");
    options.extra_switches = std::env::args().skip(1).collect();
    for arg in options.to_args() { println!("{arg}"); }
}
""")
            win = runpy.run_path(str(REPO / 'engine/windows/tests/test_launch_switches.py'))
            cls.launchers = rust, win['build_memory_fixture'](cls.root)
        return cls.launchers

    def launcher_outputs(self, *args):
        rust, windows = self.other_launchers()
        outputs = {'macOS': subprocess.check_output([rust, *args], text=True),
                   'Linux': self.run_case('memory', *args).stdout}
        for mode in ('Hosted', 'WebUI'):
            outputs['Windows ' + mode] = subprocess.check_output([windows, mode, *args], text=True)
        return {platform: output.splitlines() for platform, output in outputs.items()}

    def test_every_macos_launch_default_reaches_linux_and_windows(self):
        def names(switches, list_name):
            prefix = f'--{list_name}='
            return {re.split(r'[<:.]', entry.lstrip('*'), maxsplit=1)[0] for switch in switches
                    if switch.startswith(prefix) for entry in switch[len(prefix):].split(',')}

        outputs = self.launcher_outputs()
        mac = outputs.pop('macOS')
        macos_only = set(MACOS_ONLY_LAUNCH_FEATURES)
        for list_name in ('disable-features', 'enable-features'):
            expected = names(mac, list_name)
            for platform, switches in outputs.items():
                with self.subTest(platform=platform, list=list_name):
                    self.assertEqual(expected - names(switches, list_name) - macos_only, set())
            shared = set.intersection(expected, *(names(switches, list_name) for switches in outputs.values()))
            self.assertEqual(shared & macos_only, set())
            macos_only -= expected
        self.assertEqual(macos_only, set())
        expected = {switch for switch in mac if switch.startswith('--')
                    and not switch.startswith(('--disable-features=', '--enable-features='))}
        for platform, switches in outputs.items():
            with self.subTest(platform=platform):
                missing = {switch.split('=', 1)[0] for switch in expected - set(switches)}
                self.assertEqual(missing, set(MACOS_ONLY_LAUNCH_SWITCHES))
                self.assertEqual(switches.count('--disable-stack-profiler'), 1)

    def test_launch_defaults_yield_to_an_explicit_opposite_switch(self):
        watchers = ['EnableHangWatcher:p/1', 'EnableHangWatcherOnGpuProcess<Trial']
        outputs = self.launcher_outputs('--enable-features=' + ','.join(watchers), '--disable-stack-profiler')
        for platform, switches in outputs.items():
            with self.subTest(platform=platform):
                lists = {name: [f for s in switches if s.startswith(f'--{name}-features=')
                                for f in s.split('=', 1)[1].split(',') if f.startswith('EnableHangWatcher')]
                         for name in ('enable', 'disable')}
                self.assertEqual(lists, {'enable': watchers, 'disable': []})
                if platform != 'macOS':
                    self.assertEqual(switches.count('--disable-stack-profiler'), 1)

    def test_desktop_memory_policy_matches_across_browser_launchers(self):
        caches = ['PartitionAllocLargeEmptySlotSpanRing', 'PartitionAllocLargeThreadCacheSize',
                  'PartitionAllocAdjustSizeWhenInForeground']
        reducer = '--no-memory-reducer-limit-based --gc-memory-reducer-start-delay-ms=4000 --memory-reducer-delay-ms=4000'
        for args, per_site, disabled, js in [
            ([], False, caches, reducer),
            (['--process-per-tab', '--js-flags=--nomemory_reducer_limit_based'],
             False, caches, '--nomemory_reducer_limit_based'),
            (['--js-flags=--trace-gc', '--js-flags=--expose-gc'], False, caches, reducer + ' --trace-gc --expose-gc'),
            (['--renderer-process-limit=12', '--enable-features=' + ','.join(caches),
              '--js-flags=--trace-gc,--memory_reducer_delay_ms=9000', '--js-flags=--expose-gc'],
             False, [], '--trace-gc,--memory_reducer_delay_ms=9000 --expose-gc'),
            (['--enable-features=DisableProcessReuse<Trial', '--enable-features=' + caches[0] + '.Group',
              '--js-flags=--no-memory-reducer'], False, caches[1:], '--no-memory-reducer'),
            (['--disable-features=Other,ProcessPerSiteUpToMainFrameThreshold'], False, caches, reducer),
            (['--process-per-site'], True, caches, reducer),
        ]:
            for platform, switches in self.launcher_outputs(*args).items():
                with self.subTest(platform=platform, args=args):
                    self.assertEqual(switches.count('--process-per-site'), int(per_site))
                    self.assertEqual([s for s in switches if s.startswith('--renderer-process-limit')],
                                     [a for a in args if a.startswith('--renderer-process-limit')])
                    self.assertNotIn('--disable-site-isolation-trials', switches)
                    self.assertNotIn('--single-process', switches)
                    self.assertEqual([s for s in switches if s.startswith('--js-flags=')], ['--js-flags=' + js])
                    enabled = [f for s in switches if s.startswith('--enable-features=') for f in s.split('=', 1)[1].split(',')]
                    self.assertEqual(enabled.count('Canvas2dDeferredFlush'), 1)
                    self.assertNotIn('ProcessPerSiteUpToMainFrameThreshold',
                                     [re.split(r'[<:.]', f.lstrip('*'), maxsplit=1)[0] for f in enabled])
                    lists = [s.split('=', 1)[1] for s in switches if s.startswith('--disable-features=')]
                    self.assertEqual(len(lists), 1)
                    self.assertCountEqual([f for f in lists[0].split(',') if f.startswith('PartitionAlloc')], disabled)

    def test_positional_paths_cannot_supply_v8_flags(self):
        args = self.run_case('memory', '--js-flags=--trace-gc', '/js-flags=--no-memory-reducer',
                             '--', '--js-flags=--memory-reducer-delay-ms=1').stdout.splitlines()
        flags, = [arg for arg in args[:args.index('--')] if arg.startswith('--js-flags=')]
        self.assertTrue(flags.endswith('--memory-reducer-delay-ms=4000 --trace-gc'))

    def test_disk_cache_size_defaults_to_512_mb_and_preserves_explicit_override(self):
        self.run_case('disk-cache-size', environment={'FIXTURE_DISK_CACHE_SIZE': '536870912'})
        self.run_case('disk-cache-size', 'disk-cache-size=1048576', environment={'FIXTURE_DISK_CACHE_SIZE': '1048576'})
        self.run_case('disk-cache-size', 'disk-cache-size=0', environment={'FIXTURE_DISK_CACHE_SIZE': '0'})
        self.run_case('disk-cache-size', 'disk-cache-size', environment={'FIXTURE_DISK_CACHE_SIZE': ''})
        self.run_case('disk-cache-size-raw', '--', '--disk-cache-size=1048576', environment={'FIXTURE_DISK_CACHE_SIZE': '536870912'})

    def test_environment_allowlist_and_real_root_isolation(self):
        self.run_case('environment', f'user-data-dir={self.alias}', environment={'ARDIA_BACKGROUND': '1', 'ARDIA_SWITCHES': 'example=on,newTabPrewarm=on', 'ARDIA_INSTANCE': 'unknown=secret,reauth=grant,downloadsDir=/tmp/downloads,updateFeed=secret'})

    def test_every_launch_the_app_hides_keeps_its_clipboard_private_and_nothing_else_changes(self):
        self.run_case('background', environment={'ARDIA_BACKGROUND': '1'})
        self.run_case('background', 'ardia-background')
        for value in ('true', 'yes', ' 1 '):
            self.run_case('private-clipboard-only', environment={'ARDIA_BACKGROUND': value})
        self.run_case('private-clipboard-only', 'background')
        for value in ('0', '', 'no', '11'):
            self.run_case('foreground', environment={'ARDIA_BACKGROUND': value})
        self.run_case('foreground', 'open-in-background')

    def test_hyprland_socket_values_come_from_the_launch_environment(self):
        self.run_case('hyprland', environment={'XDG_RUNTIME_DIR': '/run/user/1000', 'HYPRLAND_INSTANCE_SIGNATURE': 'abc_123'})

    def test_hyprland_socket_cli_values_win_over_the_environment(self):
        self.run_case('hyprland-cli', 'ardia-hyprland-runtime-dir=/tmp/cli-runtime', 'ardia-hyprland-instance=cli_instance', environment={'XDG_RUNTIME_DIR': '/run/user/1000', 'HYPRLAND_INSTANCE_SIGNATURE': 'abc_123'})

    def test_hyprland_socket_values_need_a_hyprland_session(self):
        self.run_case('no-hyprland', environment={'XDG_RUNTIME_DIR': '/run/user/1000', 'HYPRLAND_INSTANCE_SIGNATURE': ''})

    def test_renderer_never_imports_hyprland_environment(self):
        self.run_case('no-hyprland', 'type=renderer', environment={'XDG_RUNTIME_DIR': '/run/user/1000', 'HYPRLAND_INSTANCE_SIGNATURE': 'abc_123'})

    def test_downloads_directory_preserves_shared_comma_grammar(self):
        self.run_case('commas', environment={'ARDIA_INSTANCE': 'unknown=secret,downloadsDir=/tmp/N05 downloads,review,part=two,, last,updateFeed=secret'})

    def test_downloads_cli_precedence_preserves_commas(self):
        self.run_case('commas', 'ardia-downloads-dir=/tmp/N05 downloads,review,part=two,, last', environment={'ARDIA_INSTANCE': 'downloadsDir=/tmp/env,ignored'})

    def test_cli_precedence_duplicate_switches_and_gpu_scope(self):
        self.run_case('precedence', 'ardia-switches= example=on,example=off,malformed=bad,example=invalid,newTabPrewarm=on', 'ardia-downloads-dir=/tmp/cli', 'user-data-dir=/missing', environment={'ARDIA_SWITCHES': 'example=on', 'ARDIA_INSTANCE': 'downloadsDir=/tmp/env'})

    def test_empty_cli_overrides_environment(self):
        self.run_case('empty-cli', 'ardia-switches=', 'ardia-downloads-dir=', environment={'ARDIA_SWITCHES': 'example=on', 'ARDIA_INSTANCE': 'downloadsDir=/tmp/env'})

    def test_renderer_never_imports_browser_environment(self):
        self.run_case('child', 'type=renderer', environment={'ARDIA_BACKGROUND': '1', 'ARDIA_SWITCHES': 'example=on', 'ARDIA_INSTANCE': 'downloadsDir=/tmp/env'})

    def test_scratch_background_and_mock_keychain_never_grant_test_authority(self):
        result = self.run_case('test-authority', 'ardia-background', f'ardia-data-dir={self.root}', 'use-mock-keychain', 'headless', 'ardia-test=reauth=grant', 'ardia-trace=profileGate')
        self.assertIn('secure test mode is unavailable on Linux', result.stderr)

    def test_the_test_cast_sink_needs_its_switch_an_own_user_data_dir_and_the_browser_process(self):
        self.run_case('test-cast-sink', 'ardia-test-cast-sink', f'user-data-dir={self.user}')
        self.run_case('no-test-cast-sink', 'ardia-test-cast-sink')
        self.run_case('no-test-cast-sink', f'user-data-dir={self.user}')
        self.run_case('no-test-cast-sink', 'ardia-test-cast-sink', f'user-data-dir={self.user}', 'type=renderer')
        self.run_case('no-test-cast-sink', 'ardia-test=mediaRouteProvider', f'user-data-dir={self.user}')

    def test_data_directory_environment_does_not_claim_native_isolation(self):
        self.run_case('defaults', environment={'ARDIA_DATA_DIR': '/unselected/scratch', 'ARDIA_TEST': 'reauth=grant', 'ARDIA_TRACE': 'profileGate'})

    def package_root(self, name, version_text):
        package = self.root / name
        package.mkdir(exist_ok=True)
        if version_text is not None:
            (package / 'VERSION').write_text(version_text)
        return package

    def test_the_version_file_beside_chrome_is_the_app_version(self):
        package = self.package_root('beside', '0.2.44-nightly.3\n')
        self.run_case('package', environment={'FIXTURE_EXE_DIR': str(package), 'FIXTURE_PACKAGE_DIR': str(package), 'FIXTURE_VERSION': '0.2.44-nightly.3'})

    def test_a_missing_or_malformed_version_file_keeps_the_engine_version(self):
        missing = self.package_root('missing', None)
        self.run_case('package', environment={'FIXTURE_EXE_DIR': str(missing), 'FIXTURE_PACKAGE_DIR': str(missing)})
        malformed = self.package_root('malformed', '<html>\n')
        self.run_case('package', environment={'FIXTURE_EXE_DIR': str(malformed), 'FIXTURE_PACKAGE_DIR': str(malformed)})

    def test_the_package_directory_moves_only_for_an_instance_with_its_own_user_data(self):
        real = self.package_root('real', '1.0.0\n')
        scratch = self.package_root('scratch', '0.0.1\n')
        self.run_case('package', environment={'FIXTURE_EXE_DIR': str(real), 'ARDIA_PACKAGE_DIR': str(scratch), 'FIXTURE_PACKAGE_DIR': str(real), 'FIXTURE_VERSION': '1.0.0'})
        self.run_case('package', f'user-data-dir={self.user}', environment={'FIXTURE_EXE_DIR': str(real), 'ARDIA_PACKAGE_DIR': str(scratch), 'FIXTURE_PACKAGE_DIR': str(scratch), 'FIXTURE_VERSION': '0.0.1'})
        self.run_case('package', f'user-data-dir={self.user}', environment={'FIXTURE_EXE_DIR': str(real), 'ARDIA_PACKAGE_DIR': 'relative/dir', 'FIXTURE_PACKAGE_DIR': str(real), 'FIXTURE_VERSION': '1.0.0'})

    def test_linux_discards_hidden_viz_buffers_unless_overridden(self):
        for args, enabled, disabled in [
            ([], [VIZ_DISCARD], []),
            ([f'--enable-features={VIZ_DISCARD}<Trial'], [f'{VIZ_DISCARD}<Trial'], []),
            ([f'--disable-features={VIZ_DISCARD}', '--disable-features=Other'], [], [VIZ_DISCARD]),
        ]:
            with self.subTest(args=args):
                switches = self.run_case('memory', *args).stdout.splitlines()
                for name, expected in [('enable', enabled), ('disable', disabled)]:
                    values, = [s.split('=', 1)[1] for s in switches if s.startswith(f'--{name}-features=')]
                    self.assertEqual([f for f in values.split(',') if f.startswith(VIZ_DISCARD)], expected)

    def test_wayland_probes_nvidia_vaapi_only_with_a_recent_direct_driver(self):
        feature = 'VaapiOnNvidiaGPUs'
        wayland = '--ozone-platform=wayland'
        for version, backend, args, expected in [
            ('620.85.02\n', '', [wayland], [feature]),
            ('565.57.01', 'direct', [wayland], [feature]),
            ('565.57.00', 'direct', [wayland], []),
            ('535.183.01', '', [wayland], []),
            ('620.bad.01', '', [wayland], []),
            ('620.85.02invalid', '', [wayland], []),
            ('580.142', '', [wayland], [feature]),
            ('565.77', 'direct', [wayland], [feature]),
            ('565.57', '', [wayland], []),
            ('565.', '', [wayland], []),
            ('620', '', [wayland], []),
            ('620.85.02.01', '', [wayland], []),
            ('620.85.02' + ' ' * 64, '', [wayland], []),
            ('', '', [wayland], []),
            ('620.85.02', 'egl', [wayland], []),
            ('535.183.01', '', [wayland, f'--enable-features={feature}'], [feature]),
            ('620.85.02', '', ['--ozone-platform=x11'], []),
            ('620.85.02', '', [wayland, '--headless'], []),
            ('620.85.02', '', [wayland, '--disable-gpu'], []),
            ('620.85.02', '', [wayland, '--disable-accelerated-video-decode'], []),
            ('620.85.02', '', [wayland, '--type=gpu-process'], []),
            ('620.85.02', '', [wayland, f'--disable-features={feature}', '--disable-features=Other'], []),
            ('620.85.02', '', [wayland, f'--enable-features={feature}<Trial'], [feature + '<Trial']),
        ]:
            with self.subTest(version=version, backend=backend, args=args):
                env = {'FIXTURE_NVIDIA_VERSION': version, 'NVD_BACKEND': backend}
                switches = self.run_case('memory', *args, environment=env).stdout.splitlines()
                enabled = [entry for arg in switches if arg.startswith('--enable-features=')
                           for entry in arg.split('=', 1)[1].split(',')]
                self.assertEqual([entry for entry in enabled if entry.startswith(feature)], expected)
                self.assertNotIn('VaapiIgnoreDriverChecks', enabled)
                self.assertNotIn('--ignore-gpu-blocklist', switches)
                if f'--disable-features={feature}' in args:
                    self.assertTrue(any(feature in arg.split('=', 1)[1].split(',') for arg in switches
                                        if arg.startswith('--disable-features=')))

    def test_canvas_deferred_flush_is_on_unless_explicitly_disabled(self):
        v8 = (
            'V8ConcurrentSparkplug,V8ConcurrentSparkplugHighPriorityThreads,'
            'V8ConcurrentMaglevHighPriorityThreads,V8ConcurrentMarkingHighPriorityThreads'
        )
        self.run_case(
            'frozen-memory-poll',
            'disable-features=Canvas2dDeferredFlush',
            environment={
                'FIXTURE_DISABLED_FEATURES': (
                    'Canvas2dDeferredFlush,DevToolsAcceptDebuggingConnections,'
                    'MemoryMeasurementInFreezingPolicy'
                ),
                'FIXTURE_ENABLED_FEATURES': f'{v8},{VIZ_DISCARD},{RUST_PARSERS}',
            },
        )
        self.run_case(
            'frozen-memory-poll',
            'enable-features=Example',
            environment={
                'FIXTURE_DISABLED_FEATURES': 'DevToolsAcceptDebuggingConnections,MemoryMeasurementInFreezingPolicy',
                'FIXTURE_ENABLED_FEATURES': f'Example,{v8},Canvas2dDeferredFlush,{VIZ_DISCARD},{RUST_PARSERS}',
            },
        )

    def test_each_rust_parser_is_on_unless_explicitly_disabled(self):
        others = ('V8ConcurrentSparkplug,V8ConcurrentSparkplugHighPriorityThreads,'
                  'V8ConcurrentMaglevHighPriorityThreads,V8ConcurrentMarkingHighPriorityThreads,'
                  f'Canvas2dDeferredFlush,{VIZ_DISCARD}').split(',')
        parsers = RUST_PARSERS.split(',')
        for off in parsers:
            with self.subTest(off=off):
                self.run_case(
                    'frozen-memory-poll',
                    f'disable-features={off}',
                    environment={
                        'FIXTURE_DISABLED_FEATURES': f'{off},DevToolsAcceptDebuggingConnections,MemoryMeasurementInFreezingPolicy',
                        'FIXTURE_ENABLED_FEATURES': ','.join([*others, *(p for p in parsers if p != off)]),
                    },
                )

    def test_chrome_inspect_approval_mode_never_replaces_the_control_server(self):
        self.run_case('approval', 'disable-features=DevToolsAcceptDebuggingConnections:x')

    def test_frozen_tab_memory_poll_stays_disabled_unless_explicitly_enabled(self):
        v8 = (
            'V8ConcurrentSparkplug,V8ConcurrentSparkplugHighPriorityThreads,'
            'V8ConcurrentMaglevHighPriorityThreads,V8ConcurrentMarkingHighPriorityThreads,'
            f'Canvas2dDeferredFlush,{VIZ_DISCARD},{RUST_PARSERS}'
        )
        for enable_entry in (
            'MemoryMeasurementInFreezingPolicy',
            'MemoryMeasurementInFreezingPolicy:p/1',
            'MemoryMeasurementInFreezingPolicy<Trial',
            'MemoryMeasurementInFreezingPolicy <Trial',
            'MemoryMeasurementInFreezingPolicy.Group:p/1',
            '*MemoryMeasurementInFreezingPolicy',
        ):
            self.run_case(
                'frozen-memory-poll',
                f'enable-features=Example,{enable_entry}',
                'disable-features=HardwareMediaKeyHandling',
                environment={
                    'FIXTURE_DISABLED_FEATURES': 'HardwareMediaKeyHandling,DevToolsAcceptDebuggingConnections',
                    'FIXTURE_ENABLED_FEATURES': f'Example,{enable_entry},{v8}',
                },
            )
        self.run_case(
            'frozen-memory-poll',
            'enable-features=MemoryMeasurementInFreezingPolicy',
            'enable-features=Example',
            environment={
                'FIXTURE_DISABLED_FEATURES': 'DevToolsAcceptDebuggingConnections',
                'FIXTURE_ENABLED_FEATURES': f'MemoryMeasurementInFreezingPolicy,Example,{v8}',
            },
        )
        self.run_case(
            'frozen-memory-poll',
            'disable-features=* DevToolsAcceptDebuggingConnections',
            'enable-features=* MemoryMeasurementInFreezingPolicy',
            environment={
                'FIXTURE_DISABLED_FEATURES': (
                    '* DevToolsAcceptDebuggingConnections,'
                    'DevToolsAcceptDebuggingConnections,'
                    'MemoryMeasurementInFreezingPolicy'
                ),
                'FIXTURE_ENABLED_FEATURES': f'* MemoryMeasurementInFreezingPolicy,{v8}',
            },
        )
        self.run_case(
            'frozen-memory-poll',
            'disable-features=MemoryMeasurementInFreezingPolicy <Trial,DevToolsAcceptDebuggingConnections <Trial',
            environment={
                'FIXTURE_DISABLED_FEATURES': (
                    'MemoryMeasurementInFreezingPolicy <Trial,'
                    'DevToolsAcceptDebuggingConnections <Trial,'
                    'DevToolsAcceptDebuggingConnections,'
                    'MemoryMeasurementInFreezingPolicy'
                ),
                'FIXTURE_ENABLED_FEATURES': v8,
            },
        )
        self.run_case(
            'frozen-memory-poll',
            'disable-features=\u00c9xample',
            'ENABLE-FEATURES=MemoryMeasurementInFreezingPolicy',
            environment={
                'FIXTURE_DISABLED_FEATURES': (
                    'DevToolsAcceptDebuggingConnections,'
                    'MemoryMeasurementInFreezingPolicy'
                ),
                'FIXTURE_ENABLED_FEATURES': v8,
            },
        )
        self.run_case(
            'frozen-memory-poll',
            'enable-features=MemoryMeasurementInFreezingPolicyExtra',
            environment={
                'FIXTURE_DISABLED_FEATURES': 'DevToolsAcceptDebuggingConnections,MemoryMeasurementInFreezingPolicy',
                'FIXTURE_ENABLED_FEATURES': f'MemoryMeasurementInFreezingPolicyExtra,{v8}',
            },
        )
        self.run_case(
            'frozen-memory-poll',
            'disable-features=MemoryMeasurementInFreezingPolicy<Trial',
            environment={
                'FIXTURE_DISABLED_FEATURES': 'MemoryMeasurementInFreezingPolicy<Trial,DevToolsAcceptDebuggingConnections',
                'FIXTURE_ENABLED_FEATURES': v8,
            },
        )
        self.run_case(
            'frozen-memory-poll',
            'disable-features=MemoryMeasurementInFreezingPolicy:x',
            environment={
                'FIXTURE_DISABLED_FEATURES': (
                    'MemoryMeasurementInFreezingPolicy:x,'
                    'DevToolsAcceptDebuggingConnections,MemoryMeasurementInFreezingPolicy'
                ),
                'FIXTURE_ENABLED_FEATURES': v8,
            },
        )
        self.run_case(
            'frozen-memory-poll',
            'enable-features=DevToolsAcceptDebuggingConnections',
            environment={
                'FIXTURE_DISABLED_FEATURES': 'DevToolsAcceptDebuggingConnections,MemoryMeasurementInFreezingPolicy',
                'FIXTURE_ENABLED_FEATURES': f'DevToolsAcceptDebuggingConnections,{v8}',
            },
        )

    def test_grouped_and_use_default_features_keep_their_single_override(self):
        self.run_case('qualified-features', 'enable-features=V8ConcurrentSparkplug.A:V8ConcurrentSparkplugMaxThreads/2,'
                      '*V8ConcurrentMaglevHighPriorityThreads')

    def test_a_user_disabled_feature_survives_ardias_feature_switches_in_one_switch_each(self):
        self.run_case('user-features', 'disable-features=HardwareMediaKeyHandling', 'enable-features=Example,V8ConcurrentSparkplug<Trial',
                      'disable-features=HardwareMediaKeyHandling,DevToolsAcceptDebuggingConnections')

    def test_chromes_startup_features_stay_one_switch_without_repeats_across_relaunches(self):
        patch = (SOURCE.parents[1] / 'patches/chromium-linux-auto-pip.patch').read_text()
        hunk = patch[patch.index(' std::optional<int> ChromeMainDelegate::BasicStartupComplete() {'):]
        block = hunk[hunk.index('+#if BUILDFLAG(IS_LINUX)\n') + len('+#if BUILDFLAG(IS_LINUX)\n'):hunk.index('+#endif')]
        startup = ''.join(line[1:] + '\n' for line in block.splitlines())
        harness = self.root / 'startup_features.cc'
        harness.write_text(STARTUP_HARNESS.replace('STARTUP_FEATURES', startup))
        binary = self.root / 'startup-features'
        built = subprocess.run([shutil.which('clang++') or 'c++', '-std=c++20', '-Wall', '-Wextra', '-Werror', '-I', str(self.root),
                                str(harness), '-o', str(binary)], capture_output=True, text=True, timeout=30)
        self.assertEqual(built.returncode, 0, built.stdout + built.stderr)
        ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=10)
        self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)

    def test_well_formed_versions(self):
        self.run_case('versions')

    def test_cli_home_follows_xdg_data_home_then_home(self):
        self.run_case('cli', environment={'HOME': '/home/someone', 'XDG_DATA_HOME': '/data', 'FIXTURE_CLI_DEFAULT_HOME': '/data/ardia/cli'})
        self.run_case('cli', environment={'HOME': '/home/someone', 'XDG_DATA_HOME': 'relative', 'FIXTURE_CLI_DEFAULT_HOME': '/home/someone/.local/share/ardia/cli'})
        self.run_case('cli', environment={'HOME': '/home/someone', 'XDG_DATA_HOME': '', 'FIXTURE_CLI_DEFAULT_HOME': '/home/someone/.local/share/ardia/cli'})

    def test_cli_variables_pass_through_and_mark_isolated_instances(self):
        self.run_case('cli', f'user-data-dir={self.user}', environment={
            'HOME': '/home/someone', 'XDG_DATA_HOME': '', 'ARDIA_CLI_HOME': '/tmp/cli-home', 'ARDIA_CLI_BIN_DIR': '/tmp/cli-bin', 'ARDIA_CLI_URL': 'file:///tmp/a.tar.gz',
            'FIXTURE_CLI_HOME': '/tmp/cli-home', 'FIXTURE_CLI_BIN_DIR': '/tmp/cli-bin', 'FIXTURE_CLI_URL': 'file:///tmp/a.tar.gz',
            'FIXTURE_CLI_DEFAULT_HOME': '/home/someone/.local/share/ardia/cli', 'FIXTURE_ISOLATED': '1'})
        self.run_case('cli', environment={'HOME': '/home/someone', 'XDG_DATA_HOME': '', 'ARDIA_CLI_HOME': 'relative', 'ARDIA_CLI_BIN_DIR': '', 'FIXTURE_CLI_DEFAULT_HOME': '/home/someone/.local/share/ardia/cli'})

    def test_desktop_folders_follow_the_xdg_variables_then_home(self):
        self.run_case('desktop', environment={
            'HOME': '/home/someone/', 'XDG_CONFIG_HOME': '/cfg//', 'PATH': '/usr/local/bin:bin::/usr/bin/:/', 'FIXTURE_AUTOSTART': '/cfg/autostart',
            'FIXTURE_SEARCH_PATH': '/usr/local/bin|/usr/bin|/|'})
        self.run_case('desktop', environment={
            'HOME': '/home/someone', 'XDG_CONFIG_HOME': 'relative', 'PATH': '', 'FIXTURE_AUTOSTART': '/home/someone/.config/autostart'})
        self.run_case('desktop', environment={'HOME': '', 'XDG_CONFIG_HOME': '', 'PATH': '/bin', 'FIXTURE_SEARCH_PATH': '/bin|'})

    def test_children_read_no_package_or_cli_environment(self):
        self.run_case('desktop', 'type=renderer', environment={'HOME': '/home/someone', 'PATH': '/usr/bin'})
        package = self.package_root('child-package', '1.0.0\n')
        self.run_case('package', 'type=renderer', environment={'FIXTURE_EXE_DIR': str(package)})
        self.run_case('cli', 'type=renderer', environment={'HOME': '/home/someone', 'ARDIA_CLI_HOME': '/tmp/cli-home'})

    def test_missing_document_root_is_null(self):
        self.run_case('null-directory', directory='')

    def test_app_library_marks_only_the_no_startup_window_it_adds(self):
        bundle = self.root / 'app-shortcut'
        bundle.mkdir()
        (bundle / 'libardia_app.so').write_text('stub')
        env = {'FIXTURE_EXE_DIR': str(bundle), 'ARDIA_DATA_DIR': '/tmp/ardia-app',
               'FIXTURE_EXPECTED_DATA_DIR': '/tmp/ardia-app'}
        self.run_case('app-library-data-dir', '--app-id=mldnpnnoiloahfhddhobgjeophloidmo', environment=env)
        self.run_case('app-library-data-dir', '--no-startup-window',
                      environment={**env, 'FIXTURE_OWN_NO_STARTUP_WINDOW': '1'})

    def test_the_app_starts_in_its_own_profile_once_it_is_the_browser(self):
        bundle = self.root / 'own-profile'
        bundle.mkdir()
        (bundle / 'libardia_app.so').write_text('stub')
        env = {'FIXTURE_EXE_DIR': str(bundle), 'ARDIA_DATA_DIR': '/tmp/ardia-app',
               'FIXTURE_EXPECTED_DATA_DIR': '/tmp/ardia-app'}
        self.run_case('app-library-data-dir', environment=env)
        self.run_case('app-library-data-dir', '--app-id=mldnpnnoiloahfhddhobgjeophloidmo', '--profile-directory=Profile 1',
                      environment={**env, 'FIXTURE_OWN_PROFILE_DIRECTORY': 'Profile 1'})
        patch = (REPO / 'engine/patches/chromium-linux-launch-config.patch').read_text()
        added = patch[patch.index('--- a/chrome/app/chrome_main_delegate.cc'):]
        self.assertEqual(added.count('StartLinuxAppInItsOwnProfile();'), 1)
        self.assertLess(added.index('ardiacore::HandOffAfterSingleton('), added.index('ardiacore::StartLinuxAppInItsOwnProfile();'))

    def test_an_out_of_process_engine_starts_like_the_app_without_its_library(self):
        bundle = self.root / 'no-library-bundle'
        bundle.mkdir()
        self.run_case('app-library-data-dir', '--ardia-out-of-process-engine',
                      environment={'FIXTURE_EXE_DIR': str(bundle), 'ARDIA_DATA_DIR': '/tmp/ardia-oop',
                                   'FIXTURE_EXPECTED_DATA_DIR': '/tmp/ardia-oop'})

    def test_an_out_of_process_engine_keeps_its_locks_in_the_profile_it_was_given(self):
        bundle = self.root / 'engine-profile-bundle'
        bundle.mkdir()
        self.run_case('out-of-process-profile', '--ardia-out-of-process-engine', '--user-data-dir=/tmp/engine-profile',
                      environment={'FIXTURE_EXE_DIR': str(bundle), 'ARDIA_DATA_DIR': '/tmp/the-app', 'HOME': '/home/someone'})

    def test_app_library_mode_supports_equals_and_space_separated_data_dir(self):
        bundle = self.root / 'app-library-bundle'
        bundle.mkdir(exist_ok=True)
        (bundle / 'libardia_app.so').write_text('stub')
        self.run_case(
            'app-library-data-dir',
            '--data-dir=/tmp/ardia-eq',
            environment={
                'FIXTURE_EXE_DIR': str(bundle),
                'ARDIA_DATA_DIR': '/tmp/ardia-env',
                'FIXTURE_EXPECTED_DATA_DIR': '/tmp/ardia-eq',
            },
        )
        self.run_case(
            'app-library-data-dir',
            '--data-dir',
            '/custom/path',
            '--lang=en',
            environment={
                'FIXTURE_EXE_DIR': str(bundle),
                'ARDIA_BACKGROUND': '1',
                'ARDIA_DATA_DIR': '/tmp/ardia-env',
                'FIXTURE_EXPECTED_DATA_DIR': '/custom/path',
                'FIXTURE_LAUNCH_ARG': '/custom/path',
            },
        )
        for args in (
            ('--', '--data-dir', '/tmp/ardia-ignored'),
            (' -- ', '--data-dir', '/tmp/ardia-ignored'),
            ('\t--\n', '--data-dir=/tmp/ardia-ignored'),
            ('--data-dir', '\v--\f\r', '--data-dir=/tmp/ardia-ignored'),
        ):
            with self.subTest(args=args):
                self.run_case(
                    'app-library-data-dir',
                    *args,
                    environment={
                        'FIXTURE_EXE_DIR': str(bundle),
                        'ARDIA_DATA_DIR': '/tmp/ardia-env',
                        'FIXTURE_EXPECTED_DATA_DIR': '/tmp/ardia-env',
                    },
                )
        self.run_case(
            'app-library-data-dir',
            environment={
                'FIXTURE_EXE_DIR': str(bundle),
                'XDG_DATA_HOME': 'cache',
                'HOME': '/home/lee',
                'FIXTURE_EXPECTED_DATA_DIR': 'cache/ardia-gpui',
            },
        )

    def test_the_app_reads_the_launch_arguments_as_typed_before_chromium_retitles_the_process(self):
        typed = ('--ozone-platform=x11', '--user-data-dir=/home/lee/.config/ardia', '--enable-logging', 'https://example.com/a b')
        expected = 'ardia|' + ''.join(argument + '|' for argument in typed)
        self.run_case('launch-args', *typed, environment={'FIXTURE_LAUNCH_ARGS': expected})
        self.run_case('launch-args-emulated', *typed, environment={'FIXTURE_LAUNCH_ARGS': expected})
        self.run_case('launch-args', environment={'FIXTURE_LAUNCH_ARGS': 'ardia|'})
        self.run_case('launch-args-foreign', *typed, environment={'FIXTURE_LAUNCH_ARGS': ''})

    def test_the_x11_restart_after_a_failed_wayland_start_opens_what_was_asked_for_once(self):
        app_host = (SOURCE / 'ardia/linux/ac_linux_app_host.cc').read_text()
        source = self.root / 'restart.cc'
        source.write_text(RESTART_HARNESS
                          .replace('WAYLAND_SWITCHES', '\n'.join(re.findall(r'^constexpr char k\w*Wayland\w*Switch\[\] = .*$', app_host, re.MULTILINE)))
                          .replace('PREPARE_X11_RELAUNCH', method(app_host, '  static bool PrepareX11Relaunch() {')))
        binary = self.root / 'restart-test'
        compiled = subprocess.run([shutil.which('clang++') or 'c++', '-std=c++20', '-Wall', '-Wextra', '-Werror', '-I', str(self.root), '-I', str(SOURCE), '-I', str(DESKTOP_SOURCE), '-I', str(SHARED), str(SOURCE / 'ardia/core/ac_launch_switches_linux.cc'), str(source), '-o', str(binary)], capture_output=True, text=True, timeout=120)
        self.assertEqual(compiled.returncode, 0, compiled.stderr)
        bundle = self.root / 'restart-bundle'
        bundle.mkdir()
        (bundle / 'libardia_app.so').write_text('stub')

        def start(argv, **extra):
            env = {key: value for key, value in os.environ.items() if not key.startswith('ARDIA_') and key != 'HYPRLAND_INSTANCE_SIGNATURE'}
            env.update({'FIXTURE_EXE_DIR': str(bundle), 'ARDIA_DATA_DIR': '/tmp/ardia-restart', 'DISPLAY': ':0', **extra})
            result = subprocess.run([str(binary), *argv], env=env, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            return {kind: [line.removeprefix(kind + ' ') for line in result.stdout.splitlines() if line.startswith(kind + ' ')]
                    for kind in ('switch', 'arg', 'app')}

        app_id = '--app-id=mldnpnnoiloahfhddhobgjeophloidmo'
        app_url = '--app=https://example.com/app'
        profile = '--user-data-dir=/tmp/ardia-restart/Chromium'
        carrier = '--ardia-restart-launch-argument-'
        with self.subTest('ordinary launch'):
            self.assertNotIn(app_id, start([carrier + '1=' + app_id])['switch'])
        with self.subTest('no original process arguments'):
            failed = start([app_id], FIXTURE_FAILED_WAYLAND_START='1', FIXTURE_NO_PROC='1')
            self.assertIn(app_id, start(chromium_restart(failed))['switch'])
        for requested in (app_id, app_url, '--guest', '--incognito'):
            with self.subTest(requested=requested):
                failed = start([profile, requested, '--', '--app-id=literal'], FIXTURE_FAILED_WAYLAND_START='1')
                restarted = start(chromium_restart(failed))
                self.assertIn(requested, restarted['switch'])
                self.assertFalse(any(s.startswith(carrier) for s in restarted['switch']))
                self.assertNotIn('--app-id=literal', restarted['switch'])
                self.assertEqual(restarted['arg'], ['--app-id=literal'])
                self.assertEqual(restarted['app'], ['ardia', profile, requested, '--', '--app-id=literal'])
                later = start(chromium_restart(restarted))
                self.assertNotIn(requested, later['switch'])
                self.assertEqual(later['arg'], [])

        typed = ['--ardia-shared-wayland-display', '--ozone-platform=wayland', app_id,
                 app_url, '--incognito', '--guest', '--data-dir', '/tmp/ardia-restart',
                 '--open-url', 'https://example.com/opened', 'https://example.com/a b?c=d']
        asked = typed[2:6]
        restarted = start(chromium_restart(start(typed, FIXTURE_FAILED_WAYLAND_START='1')))
        for switch in [*asked, '--ozone-platform=x11', '--ardia-wayland-fell-back']:
            self.assertIn(switch, restarted['switch'])
        self.assertNotIn('--ardia-shared-wayland-display', restarted['switch'])
        self.assertEqual(restarted['arg'], ['/tmp/ardia-restart', 'https://example.com/opened', 'https://example.com/a b?c=d'])
        self.assertEqual(restarted['app'], ['ardia', '--user-data-dir=/tmp/ardia-restart/Chromium', *typed])
        self.assertEqual([switch for switch in restarted['switch'] if 'example.com' in switch], ['--app=https://example.com/app'])

        later = start(chromium_restart(restarted))
        self.assertEqual(later['arg'], [])
        self.assertEqual([value for values in later.values() for value in values if value in asked or 'example.com' in value], [])

        feature = 'VaapiOnNvidiaGPUs'
        wayland = '--ozone-platform=wayland'
        driver = {'FIXTURE_NVIDIA_VERSION': '580.142', 'NVD_BACKEND': 'direct'}
        for asked, kept in [([], False), ([f'--enable-features=Other,{feature}'], True), ([f'--disable-features={feature}'], False)]:
            with self.subTest(asked=asked):
                self.assertEqual(any(s.startswith('--enable-features=') and feature in s for s in start([wayland, *asked], **driver)['switch']),
                                 not any(a.startswith('--disable') for a in asked))
                failed = start([wayland, *asked], **driver, FIXTURE_FAILED_WAYLAND_START='1')
                restarted = start(chromium_restart(failed), **driver)
                enabled, = [s.split('=', 1)[1].split(',') for s in restarted['switch'] if s.startswith('--enable-features=')]
                self.assertEqual(feature in enabled, kept)
                self.assertEqual('Other' in enabled, kept)
                self.assertIn('V8ConcurrentSparkplug', enabled)

    def test_app_library_mode_requires_a_regular_file_or_symlink_to_one(self):
        dir_bundle = self.root / 'app-library-dir-entry'
        dir_bundle.mkdir(exist_ok=True)
        (dir_bundle / 'libardia_app.so').mkdir(exist_ok=True)
        self.run_case('app-library-inactive', environment={'FIXTURE_EXE_DIR': str(dir_bundle)})

        symlink_dir_bundle = self.root / 'app-library-symlink-dir'
        symlink_dir_bundle.mkdir(exist_ok=True)
        target_dir = self.root / 'app-library-target-dir'
        target_dir.mkdir(exist_ok=True)
        (symlink_dir_bundle / 'libardia_app.so').symlink_to(target_dir, target_is_directory=True)
        self.run_case('app-library-inactive', environment={'FIXTURE_EXE_DIR': str(symlink_dir_bundle)})

        symlink_file_bundle = self.root / 'app-library-symlink-file'
        symlink_file_bundle.mkdir(exist_ok=True)
        target_file = self.root / 'app-library-real.so'
        target_file.write_text('stub')
        (symlink_file_bundle / 'libardia_app.so').symlink_to(target_file)
        self.run_case(
            'app-library-data-dir',
            environment={
                'FIXTURE_EXE_DIR': str(symlink_file_bundle),
                'ARDIA_DATA_DIR': '/tmp/ardia-symlink',
                'FIXTURE_EXPECTED_DATA_DIR': '/tmp/ardia-symlink',
            },
        )
