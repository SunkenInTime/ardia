#ifndef ARDIA_DESKTOP_AC_DESKTOP_IDLE_PROFILES_H_
#define ARDIA_DESKTOP_AC_DESKTOP_IDLE_PROFILES_H_

#include <optional>
#include <string>
#include <vector>

#include "base/functional/callback.h"

class BrowserWindowInterface;
class Profile;

namespace content {
class WebContents;
}

namespace ardia::desktop {

struct DesktopIdleProfileHooks {
  base::RepeatingCallback<content::WebContents*(const std::string&)> find_tab;
  base::RepeatingCallback<bool(const BrowserWindowInterface*)> hidden_page;
  base::RepeatingCallback<bool(Profile*)> shows_extension_view;
  base::RepeatingCallback<void(Profile*)> close_pages;
};

std::optional<std::string> SleepIdleDesktopProfile(
    Profile* profile,
    const std::vector<std::string>& hosted_tabs,
    const DesktopIdleProfileHooks& hooks);
std::string UnloadIdleDesktopProfile(Profile* profile,
                                     const DesktopIdleProfileHooks& hooks);
bool UnloadDesktopTabKeepingHistory(content::WebContents* contents);

}

#endif
