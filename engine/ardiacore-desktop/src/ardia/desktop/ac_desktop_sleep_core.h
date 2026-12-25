#ifndef ARDIA_DESKTOP_AC_DESKTOP_SLEEP_CORE_H_
#define ARDIA_DESKTOP_AC_DESKTOP_SLEEP_CORE_H_

#include <vector>

#include "base/values.h"

namespace content {
class WebContents;
}

namespace ardia::desktop {

inline constexpr int kDesktopSleepUnavailable = -1;
inline constexpr int kDesktopKeptByPostedDocument = 100;
inline constexpr int kDesktopKeptByBeforeUnload = 101;
inline constexpr int kDesktopKeptByDownload = 102;
inline constexpr int kDesktopKeptByCliHold = 103;
inline constexpr int kDesktopKeptByLiveWebRTC = 104;
inline constexpr int kDesktopKeptByDevToolsClient = 105;
inline constexpr int kDesktopKeptByLiveConnection = 106;
inline constexpr int kDesktopKeptByWebLock = 107;
inline constexpr int kDesktopKeptByIndexedDBLock = 108;
inline constexpr int kDesktopKeptByOpenedPage = 109;
inline constexpr int kDesktopSleptPastSoftKeeps = 200;

std::vector<int> KeptAwakeCodes(const std::vector<int>& platform_codes,
                                const std::vector<int>& browser_codes);
base::ListValue SleepDesktopTabIfHidden(content::WebContents* contents,
                                        double seconds,
                                        const std::vector<int>& kept_awake);
base::ListValue SleepDesktopTabIfUnused(content::WebContents* contents,
                                        double seconds,
                                        const std::vector<int>& kept_awake);

}

#endif
