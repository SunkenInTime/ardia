#pragma once
#include <cstdlib>
#include <map>
#include <string>
#include <utility>
#include <vector>
#include "components/content_settings/core/common/content_settings_types.h"
#include "url/gurl.h"
#include "url/origin.h"
namespace permissions {
class PermissionDecisionAutoBlocker {
 public:
  struct Entry {
    bool embargoed = false;
    int ignore_count = 0;
    int dismiss_count = 0;
  };
  void Seed(const GURL& site, ContentSettingsType type, bool embargoed, int ignore_count, int dismiss_count) {
    entries_[{url::Origin::Create(site).Serialize(), type}] = Entry{embargoed, ignore_count, dismiss_count};
  }
  Entry Get(const GURL& site, ContentSettingsType type) const {
    auto found = entries_.find({url::Origin::Create(site).Serialize(), type});
    return found == entries_.end() ? Entry{} : found->second;
  }
  static bool IsEnabledForContentSetting(ContentSettingsType type) {
    return type != ContentSettingsType::POPUPS;
  }
  bool IsEmbargoed(const GURL& site, ContentSettingsType type) {
    if (!IsEnabledForContentSetting(type)) std::abort();
    return Get(site, type).embargoed;
  }
  void RemoveEmbargoAndResetCounts(const GURL& url, ContentSettingsType permission) {
    const std::string origin = url::Origin::Create(url).Serialize();
    cleared_.push_back({origin, permission});
    entries_.erase({origin, permission});
  }
  std::map<std::pair<std::string, ContentSettingsType>, Entry> entries_;
  std::vector<std::pair<std::string, ContentSettingsType>> cleared_;
};
}
