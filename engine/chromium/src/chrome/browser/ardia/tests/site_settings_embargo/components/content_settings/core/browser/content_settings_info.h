#pragma once
#include <set>
#include "components/content_settings/core/common/content_settings.h"
namespace content_settings {
class ContentSettingsInfo {
 public:
  bool IsSettingValid(ContentSetting setting) const {
    return valid_.empty() || valid_.contains(setting);
  }
  void SetValid(std::set<ContentSetting> valid) { valid_ = std::move(valid); }

 private:
  std::set<ContentSetting> valid_;
};
}
