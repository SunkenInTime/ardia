#ifndef ARDIA_LINUX_AC_LINUX_TAB_SLEEP_H_
#define ARDIA_LINUX_AC_LINUX_TAB_SLEEP_H_

#include <optional>
#include <vector>

#include "ardia/desktop/ac_desktop_sleep_core.h"
#include "base/values.h"

namespace content {
class WebContents;
}

namespace ardiacore {

inline constexpr int kLinuxSleepUnavailable = ardia::desktop::kDesktopSleepUnavailable;
inline constexpr int kLinuxKeptByPostedDocument = ardia::desktop::kDesktopKeptByPostedDocument;
inline constexpr int kLinuxKeptByBeforeUnload = ardia::desktop::kDesktopKeptByBeforeUnload;
inline constexpr int kLinuxKeptByDownload = ardia::desktop::kDesktopKeptByDownload;
inline constexpr int kLinuxKeptByCliHold = ardia::desktop::kDesktopKeptByCliHold;
inline constexpr int kLinuxKeptByLiveConnection = ardia::desktop::kDesktopKeptByLiveConnection;
inline constexpr int kLinuxKeptByWebLock = ardia::desktop::kDesktopKeptByWebLock;
inline constexpr int kLinuxKeptByIndexedDBLock = ardia::desktop::kDesktopKeptByIndexedDBLock;
inline constexpr int kLinuxSleptPastSoftKeeps = ardia::desktop::kDesktopSleptPastSoftKeeps;
inline constexpr double kLinuxSleepLongestHiddenSeconds = 7 * 24 * 60 * 60;

struct LinuxTabKeptAwake {
  bool posted_document = false;
  bool before_unload = false;
  bool download = false;
  bool cli_hold = false;
  bool live_connection = false;
  bool web_lock = false;
  bool indexed_db_lock = false;
};

std::vector<int> LinuxKeptAwakeCodes(const LinuxTabKeptAwake& kept_awake);
std::optional<double> ParseLinuxSleepSeconds(const base::ListValue& args);
base::ListValue SleepLinuxTabIfHidden(content::WebContents* contents, double seconds, const LinuxTabKeptAwake& kept_awake = {});
base::ListValue SleepLinuxTabIfUnused(content::WebContents* contents, double seconds, const LinuxTabKeptAwake& kept_awake);

}

#endif
