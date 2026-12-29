#pragma once
#include "components/content_settings/core/common/content_settings_pattern.h"
enum ContentSetting {
  CONTENT_SETTING_DEFAULT = 0,
  CONTENT_SETTING_ALLOW = 1,
  CONTENT_SETTING_BLOCK = 2,
  CONTENT_SETTING_ASK = 3,
  CONTENT_SETTING_SESSION_ONLY = 4,
};
namespace content_settings::mojom {
enum class ProviderType {
  kPrefProvider,
  kDefaultProvider,
};
}
struct ContentSettingPatternSource {
  ContentSettingsPattern primary_pattern;
  ContentSettingsPattern secondary_pattern;
  content_settings::mojom::ProviderType source = content_settings::mojom::ProviderType::kPrefProvider;
  bool incognito = false;
  ContentSetting setting = CONTENT_SETTING_DEFAULT;
};
