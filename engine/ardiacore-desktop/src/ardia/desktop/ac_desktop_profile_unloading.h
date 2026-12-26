#ifndef ARDIA_DESKTOP_AC_DESKTOP_PROFILE_UNLOADING_H_
#define ARDIA_DESKTOP_AC_DESKTOP_PROFILE_UNLOADING_H_

#include <optional>
#include <string>
#include <vector>

#include "ardia/desktop/ac_desktop_profile_ops.h"
#include "base/functional/callback.h"
#include "base/values.h"

class Browser;
class Profile;

namespace content {
class WebContents;
}

namespace ardia::desktop {

struct DesktopIdleProfileHooks {
  base::RepeatingCallback<content::WebContents*(const std::string&)> find_tab;
  base::RepeatingCallback<bool(Browser*)> hosts_without_showing;
  base::RepeatingCallback<bool(Profile*)> shows_extension_view;
  base::RepeatingCallback<std::vector<int>(content::WebContents*)> kept_awake;
  base::RepeatingCallback<void(Browser*)> close_browser;
  base::RepeatingCallback<void(Profile*)> forget_profile;
  ProfileDirectoryFn profile_directory;
};

std::optional<base::Value> DispatchDesktopIdleProfileOp(
    const base::DictValue& args,
    const DesktopIdleProfileHooks& hooks);

bool DesktopTabSleepsOrCanSleep(content::WebContents* contents, bool sleep);
std::optional<std::string> DesktopProfileHeldOpenBy(Profile* profile);
std::string ReleaseDesktopIdleProfile(Profile* profile);

void KeepLeavingDesktopProfile(Profile* profile);

}

#endif
