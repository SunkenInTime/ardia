#include <cstdio>
#include <string>
#include <utility>

#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/content_settings/host_content_settings_map_factory.h"
#include "chrome/browser/permissions/permission_decision_auto_blocker_factory.h"
#include "components/content_settings/core/browser/content_settings_registry.h"
#include "components/content_settings/core/common/content_settings_types.h"
#include "components/permissions/permission_decision_auto_blocker.h"
#include "url/gurl.h"

namespace ardia {
void Emit(const char*, Profile*, base::DictValue) {}
}

void ac_site_settings_get(ardia::Call& call);
void ac_site_settings_set(ardia::Call& call);
void ac_site_settings_reset(ardia::Call& call);

namespace {

int failures = 0;

void Expect(bool ok, const std::string& scenario, const std::string& what) {
  if (!ok) {
    ++failures;
    std::printf("FAIL %s: %s\n", scenario.c_str(), what.c_str());
  }
}

void RegisterCommonTypes() {
  auto* registry = content_settings::ContentSettingsRegistry::GetInstance();
  registry->Clear();
  for (ContentSettingsType type : {
           ContentSettingsType::POPUPS,
           ContentSettingsType::MEDIASTREAM_CAMERA,
           ContentSettingsType::MEDIASTREAM_MIC,
           ContentSettingsType::GEOLOCATION,
           ContentSettingsType::NOTIFICATIONS,
       }) {
    content_settings::ContentSettingsInfo info;
    info.SetValid({CONTENT_SETTING_ALLOW, CONTENT_SETTING_BLOCK, CONTENT_SETTING_ASK});
    registry->Register(type, std::move(info));
  }
}

struct Fixture {
  Profile profile;
  permissions::PermissionDecisionAutoBlocker blocker;
  HostContentSettingsMap* map = nullptr;

  Fixture() {
    RegisterCommonTypes();
    map = HostContentSettingsMapFactory::GetForProfile(&profile);
    PermissionDecisionAutoBlockerFactory::Blockers()[&profile] = &blocker;
  }

  ~Fixture() {
    profile.user_data.clear();
    PermissionDecisionAutoBlockerFactory::Blockers().erase(&profile);
    HostContentSettingsMapFactory::Maps().erase(&profile);
  }
};

ardia::Outcome SetSetting(Profile& profile, const std::string& origin, const std::string& type, const std::string& value) {
  ardia::Outcome outcome;
  ardia::Call call(&profile,
                   base::DictValue().Set("origin", origin).Set("type", type).Set("value", value),
                   &outcome);
  ac_site_settings_set(call);
  return outcome;
}

ardia::Outcome ResetSite(Profile& profile, const std::string& origin) {
  ardia::Outcome outcome;
  ardia::Call call(&profile, base::DictValue().Set("origin", origin), &outcome);
  ac_site_settings_reset(call);
  return outcome;
}

std::string AutoBlocked(Profile& profile, const std::string& origin) {
  ardia::Outcome outcome;
  ardia::Call call(&profile, base::DictValue().Set("origin", origin), &outcome);
  ac_site_settings_get(call);
  std::string blocked;
  const base::DictValue* settings = outcome.ok ? outcome.result.FindDict("settings") : nullptr;
  if (!settings) return "no answer";
  for (const char* name : {"popups", "camera", "microphone", "location", "notifications"}) {
    const base::DictValue* setting = settings->FindDict(name);
    if (!setting || !setting->FindString("value")) return std::string("no ") + name;
    if (setting->FindBool("autoBlocked") == true) blocked += std::string(name) + "=" + *setting->FindString("value") + " ";
  }
  return blocked;
}

bool Cleared(const permissions::PermissionDecisionAutoBlocker::Entry& entry) {
  return !entry.embargoed && entry.ignore_count == 0 && entry.dismiss_count == 0;
}

void ResetClearsEmbargoAndCountsForAllRegisteredTypes() {
  const std::string scenario = "reset clears embargo and counts";
  Fixture f;
  const GURL meet("https://meet.google.com/");
  const GURL other("https://example.com/");
  f.map->SetContentSettingDefaultScope(meet, meet, ContentSettingsType::MEDIASTREAM_MIC, CONTENT_SETTING_BLOCK);
  f.blocker.Seed(meet, ContentSettingsType::MEDIASTREAM_MIC, true, 4, 2);
  f.blocker.Seed(meet, ContentSettingsType::MEDIASTREAM_CAMERA, true, 3, 1);
  f.blocker.Seed(meet, ContentSettingsType::GEOLOCATION, true, 4, 0);
  f.blocker.Seed(meet, ContentSettingsType::NOTIFICATIONS, false, 1, 3);
  f.blocker.Seed(other, ContentSettingsType::MEDIASTREAM_MIC, true, 4, 2);

  const ardia::Outcome out = ResetSite(f.profile, "https://meet.google.com");
  Expect(out.ok, scenario, "reset succeeds");
  for (ContentSettingsType type : {
           ContentSettingsType::MEDIASTREAM_MIC,
           ContentSettingsType::MEDIASTREAM_CAMERA,
           ContentSettingsType::GEOLOCATION,
           ContentSettingsType::NOTIFICATIONS,
       }) {
    Expect(Cleared(f.blocker.Get(meet, type)), scenario, "target type embargo and counts cleared");
  }
  Expect(f.map->GetSettingsForOneType(ContentSettingsType::MEDIASTREAM_MIC).empty(), scenario, "mic exception cleared");
  const auto kept = f.blocker.Get(other, ContentSettingsType::MEDIASTREAM_MIC);
  Expect(kept.embargoed && kept.ignore_count == 4 && kept.dismiss_count == 2, scenario, "other origin untouched");
}

void SetDefaultAskAllowClearOnlyTargetEmbargo() {
  for (const char* value : {"default", "ask", "allow"}) {
    const std::string scenario = std::string("set ") + value + " clears target embargo";
    Fixture f;
    const GURL meet("https://meet.google.com/");
    const GURL other("https://example.com/");
    f.blocker.Seed(meet, ContentSettingsType::MEDIASTREAM_MIC, true, 4, 2);
    f.blocker.Seed(meet, ContentSettingsType::MEDIASTREAM_CAMERA, true, 2, 1);
    f.blocker.Seed(other, ContentSettingsType::MEDIASTREAM_MIC, true, 4, 1);

    const ardia::Outcome out = SetSetting(f.profile, "https://meet.google.com", "microphone", value);
    Expect(out.ok, scenario, "set succeeds");
    Expect(Cleared(f.blocker.Get(meet, ContentSettingsType::MEDIASTREAM_MIC)), scenario, "target cleared");
    const auto camera = f.blocker.Get(meet, ContentSettingsType::MEDIASTREAM_CAMERA);
    Expect(camera.embargoed && camera.ignore_count == 2 && camera.dismiss_count == 1, scenario, "other type untouched");
    const auto kept = f.blocker.Get(other, ContentSettingsType::MEDIASTREAM_MIC);
    Expect(kept.embargoed && kept.ignore_count == 4 && kept.dismiss_count == 1, scenario, "other origin untouched");
  }
}

void SetBlockAndErrorsKeepEmbargo() {
  const std::string scenario = "block and errors preserve embargo";
  Fixture f;
  const GURL meet("https://meet.google.com/");
  f.blocker.Seed(meet, ContentSettingsType::MEDIASTREAM_MIC, true, 4, 2);

  Expect(!SetSetting(f.profile, "https://meet.google.com", "microphone", "bogus").ok, scenario, "bogus value fails");
  Expect(!SetSetting(f.profile, "https://meet.google.com", "unknown", "allow").ok, scenario, "unknown type fails");
  Expect(!SetSetting(f.profile, "https://meet.google.com", "sensors", "allow").ok, scenario, "unregistered type fails");
  Expect(f.blocker.Get(meet, ContentSettingsType::MEDIASTREAM_MIC).embargoed, scenario, "errors keep embargo");

  Expect(SetSetting(f.profile, "https://meet.google.com", "microphone", "block").ok, scenario, "block succeeds");
  const auto blocked = f.blocker.Get(meet, ContentSettingsType::MEDIASTREAM_MIC);
  Expect(blocked.embargoed && blocked.ignore_count == 4 && blocked.dismiss_count == 2, scenario, "block keeps embargo");
}

void GetTellsWhatChromiumBlocksByItself() {
  const std::string scenario = "get names automatic blocks";
  const std::string origin = "https://meet.google.com";
  const GURL meet("https://meet.google.com/");
  const auto mic = ContentSettingsType::MEDIASTREAM_MIC;
  Fixture f;
  Expect(AutoBlocked(f.profile, origin).empty(), scenario, "nothing is blocked at first");
  f.blocker.Seed(meet, mic, false, 3, 2);
  Expect(AutoBlocked(f.profile, origin).empty(), scenario, "a few unanswered questions block nothing yet");
  f.blocker.Seed(meet, mic, true, 4, 0);
  f.blocker.Seed(meet, ContentSettingsType::GEOLOCATION, true, 0, 3);
  f.blocker.Seed(meet, ContentSettingsType::POPUPS, true, 4, 0);
  Expect(AutoBlocked(f.profile, origin) == "microphone=ask location=ask ", scenario,
         "it names the blocked ones and keeps the saved value, got " + AutoBlocked(f.profile, origin));
  Expect(AutoBlocked(f.profile, "https://example.com").empty(), scenario, "another site isn't blocked");
  for (const ContentSetting saved : {CONTENT_SETTING_ALLOW, CONTENT_SETTING_BLOCK}) {
    f.map->SetContentSettingDefaultScope(meet, meet, mic, saved);
    Expect(AutoBlocked(f.profile, origin) == "location=ask ", scenario, "a saved answer counts more than the automatic block");
  }
  Expect(SetSetting(f.profile, origin, "microphone", "ask").ok, scenario, "set ask succeeds");
  Expect(AutoBlocked(f.profile, origin) == "location=ask ", scenario, "choosing Ask ends the block");
  Expect(ResetSite(f.profile, origin).ok && AutoBlocked(f.profile, origin).empty(), scenario, "a reset ends every block");
}

void NullAutoBlockerDoesNotCrash() {
  const std::string scenario = "null auto blocker";
  Fixture f;
  PermissionDecisionAutoBlockerFactory::Blockers().erase(&f.profile);
  Expect(SetSetting(f.profile, "https://meet.google.com", "microphone", "allow").ok, scenario, "set succeeds");
  Expect(ResetSite(f.profile, "https://meet.google.com").ok, scenario, "reset succeeds");
  Expect(AutoBlocked(f.profile, "https://meet.google.com").empty(), scenario, "get answers");
}

}

int main() {
  ResetClearsEmbargoAndCountsForAllRegisteredTypes();
  SetDefaultAskAllowClearOnlyTargetEmbargo();
  SetBlockAndErrorsKeepEmbargo();
  GetTellsWhatChromiumBlocksByItself();
  NullAutoBlockerDoesNotCrash();
  if (failures != 0) {
    std::printf("%d failures\n", failures);
    return 1;
  }
  std::printf("site settings embargo scenarios passed\n");
  return 0;
}
