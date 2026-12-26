#pragma once
#include <map>
#include "components/content_settings/core/browser/content_settings_info.h"
#include "components/content_settings/core/common/content_settings_types.h"
namespace content_settings {
class ContentSettingsRegistry {
 public:
  static ContentSettingsRegistry* GetInstance() {
    static ContentSettingsRegistry instance;
    return &instance;
  }
  const ContentSettingsInfo* Get(ContentSettingsType type) const {
    auto found = infos_.find(type);
    return found == infos_.end() ? nullptr : &found->second;
  }
  void Register(ContentSettingsType type, ContentSettingsInfo info = ContentSettingsInfo()) {
    infos_.insert_or_assign(type, std::move(info));
  }
  void Clear() { infos_.clear(); }

 private:
  std::map<ContentSettingsType, ContentSettingsInfo> infos_;
};
}
