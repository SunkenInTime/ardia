#pragma once
#include <map>
#include "components/content_settings/core/browser/host_content_settings_map.h"
class Profile;
class HostContentSettingsMapFactory {
 public:
  static HostContentSettingsMap* GetForProfile(Profile* profile) { return &Maps()[profile]; }
  static std::map<Profile*, HostContentSettingsMap>& Maps() {
    static std::map<Profile*, HostContentSettingsMap> maps;
    return maps;
  }
};
