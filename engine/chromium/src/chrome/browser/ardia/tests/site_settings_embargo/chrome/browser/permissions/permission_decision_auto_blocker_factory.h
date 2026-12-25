#pragma once
#include <map>
#include "components/permissions/permission_decision_auto_blocker.h"
class Profile;
class PermissionDecisionAutoBlockerFactory {
 public:
  static permissions::PermissionDecisionAutoBlocker* GetForProfile(Profile* profile) {
    auto found = Blockers().find(profile);
    return found == Blockers().end() ? nullptr : found->second;
  }
  static std::map<Profile*, permissions::PermissionDecisionAutoBlocker*>& Blockers() {
    static std::map<Profile*, permissions::PermissionDecisionAutoBlocker*> blockers;
    return blockers;
  }
};
