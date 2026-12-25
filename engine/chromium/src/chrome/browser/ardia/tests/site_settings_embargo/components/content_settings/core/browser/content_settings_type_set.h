#pragma once
#include "components/content_settings/core/common/content_settings_types.h"
class ContentSettingsTypeSet {
 public:
  explicit ContentSettingsTypeSet(ContentSettingsType type) : type_(type), all_(false) {}
  ContentSettingsTypeSet() : type_(ContentSettingsType::POPUPS), all_(true) {}
  bool ContainsAllTypes() const { return all_; }
  ContentSettingsType GetType() const { return type_; }

 private:
  ContentSettingsType type_;
  bool all_;
};
