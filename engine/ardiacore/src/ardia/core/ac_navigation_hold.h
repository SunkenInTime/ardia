#ifndef ARDIA_CORE_AC_NAVIGATION_HOLD_H_
#define ARDIA_CORE_AC_NAVIGATION_HOLD_H_

#include <string>

class Profile;

namespace content {
class NavigationThrottleRegistry;
}

namespace ardiacore {

bool HoldNavigationsForRulesets(Profile* profile, const std::string& extension_id, bool renew);

void ReleaseNavigationHold(Profile* profile, const std::string& reason);

void ReleaseNavigationHoldReady(Profile* profile);

void MaybeAddNavigationHoldThrottle(content::NavigationThrottleRegistry& registry);

}

#endif
