#ifndef ARDIA_DESKTOP_AC_DESKTOP_IDLE_PROFILES_H_
#define ARDIA_DESKTOP_AC_DESKTOP_IDLE_PROFILES_H_

#include <string>
#include <vector>

#include "base/functional/callback.h"
#include "base/values.h"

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
  base::RepeatingCallback<std::vector<int>(content::WebContents*)> kept_awake;
};

base::DictValue SleepIdleProfileAnswer(Profile* profile,
                                       const base::DictValue& args,
                                       const DesktopIdleProfileHooks& hooks);
base::DictValue UnloadIdleProfileAnswer(Profile* profile,
                                        const DesktopIdleProfileHooks& hooks);
bool UnloadDesktopTabKeepingHistory(content::WebContents* contents);

}

#endif
