#ifndef ARDIA_LINUX_AC_LINUX_DESKTOP_CORE_H_
#define ARDIA_LINUX_AC_LINUX_DESKTOP_CORE_H_

#include <cstddef>
#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace ardia::linux_desktop {

inline constexpr char kDesktopId[] = "ardia.desktop";
inline constexpr size_t kEntryLimit = 64 * 1024;
inline constexpr size_t kExternalUrlLimit = 32 * 1024;
inline constexpr const char* kSystemCapabilities[] = {
    "ArdiaSystem.launchAtLoginStatus", "ArdiaSystem.setLaunchAtLogin", "ArdiaApp.openExternalURL"};

struct Install {
  Install();
  Install(const Install&);
  Install(Install&&);
  ~Install();
  std::string autostart_directory;
  std::vector<std::string> search_path;
  std::string launcher;
  std::string executable;
};

using Keys = std::map<std::string, std::string, std::less<>>;

std::optional<Keys> ParseEntry(std::string_view text);
std::optional<std::string> ExecProgram(std::string_view exec);
std::string QuoteExec(std::string_view path);
bool LaunchesThisInstall(std::string_view exec, const Install& install);
std::string FindTool(const Install& install, std::string_view name);

enum class LoginStatus { kEnabled, kNotRegistered, kNotFound };

struct LoginChange {
  bool ok = false;
  std::string code;
  std::string message;
};

std::string_view LoginStatusName(LoginStatus status);
std::string AutostartEntry(const Install& install);
LoginStatus LaunchAtLoginStatus(const Install& install);
LoginChange SetLaunchAtLogin(const Install& install, bool enabled);

bool ExternalSchemeAllowed(std::string_view scheme);

}

#endif
