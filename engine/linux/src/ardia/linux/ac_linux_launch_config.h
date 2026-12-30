#ifndef ARDIA_LINUX_AC_LINUX_LAUNCH_CONFIG_H_
#define ARDIA_LINUX_AC_LINUX_LAUNCH_CONFIG_H_

#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "base/files/file_path.h"
#include "base/values.h"

namespace base {
class CommandLine;
}

namespace ardiacore {

inline constexpr char kPrivateClipboardSwitch[] = "ardia-private-clipboard";
inline constexpr char kWaylandFellBackSwitch[] = "ardia-wayland-fell-back";

struct LinuxPackageInfo {
  LinuxPackageInfo();
  LinuxPackageInfo(const LinuxPackageInfo&);
  ~LinuxPackageInfo();
  base::FilePath directory;
  std::optional<std::string> version;
};

struct LinuxCliEnvironment {
  LinuxCliEnvironment();
  LinuxCliEnvironment(const LinuxCliEnvironment&);
  ~LinuxCliEnvironment();
  std::optional<std::string> home;
  std::optional<std::string> bin_dir;
  std::optional<std::string> url;
  std::optional<std::string> default_home;
  bool isolated = false;
};

struct LinuxDesktopEnvironment {
  LinuxDesktopEnvironment();
  LinuxDesktopEnvironment(const LinuxDesktopEnvironment&);
  ~LinuxDesktopEnvironment();
  std::optional<std::string> autostart_directory;
  std::vector<std::string> search_path;
};

void CaptureLinuxLaunchArgs();
void InitializeLinuxLaunchConfig();
void CarryLinuxLaunchAcrossRestart(base::CommandLine* command_line);
void StartLinuxAppInItsOwnProfile();

void MergeLinuxFeatures(base::CommandLine* command_line,
                        std::string_view list,
                        std::string_view features);

std::optional<std::string> WellFormedLinuxVersion(std::string_view text);

const LinuxPackageInfo& LinuxPackage();

const LinuxCliEnvironment& LinuxCli();

const LinuxDesktopEnvironment& LinuxDesktop();

bool LinuxAppLibraryMode();

bool LinuxPrivateClipboard();

const std::vector<std::string>& LinuxLaunchArgs();

base::FilePath LinuxAppLibraryPath();

base::FilePath LinuxConfigFolder(const base::FilePath& user_data_directory);

base::DictValue LinuxLaunchConfig(const base::FilePath& data_directory,
                                 const base::FilePath& user_data_directory);

}

#endif
