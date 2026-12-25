#pragma once
#include "components/content_settings/core/browser/content_settings_type_set.h"
#include "components/content_settings/core/common/content_settings_pattern.h"
namespace content_settings {
class Observer {
 public:
  virtual ~Observer() = default;
  virtual void OnContentSettingChanged(const ContentSettingsPattern& primary_pattern,
                                       const ContentSettingsPattern& secondary_pattern,
                                       ContentSettingsTypeSet content_type_set) = 0;
};
}
