#include "ardia/desktop/ac_desktop_engine_ops.h"

#include <cstddef>
#include <cstdint>
#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "ardia/core/ac_content_hooks.h"
#include "ardia/core/ac_hooks.h"
#include "ardia/desktop/ac_desktop_cast.h"
#include "ardia/desktop/ac_desktop_engine_api.h"
#include "ardia/desktop/ac_desktop_app_links.h"
#include "ardia/desktop/ac_desktop_page_channel.h"
#include "ardia/desktop/ac_desktop_pip_captions.h"
#include "ardia/desktop/ac_desktop_search_engines.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/base64.h"
#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/location.h"
#include "base/memory/ref_counted_memory.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "chrome/browser/ardia/ac_device_choosers.h"
#include "chrome/browser/ardia/ac_permission_prompts.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/content_settings/host_content_settings_map_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/profiles/profile_manager_observer.h"
#include "chrome/browser/profiles/profile_observer.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "components/content_settings/core/common/content_settings.h"
#include "components/content_settings/core/common/content_settings_types.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/browser_thread.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "extensions/browser/extension_install_prompt_client.h"
#include "extensions/browser/install_prompt_data.h"
#include "extensions/common/extension.h"
#include "extensions/common/extension_id.h"
#include "ui/gfx/image/image.h"

extern bool g_ardia_linux_wheel_zoom_off;

namespace ardia::desktop {

namespace {

constexpr size_t kMaxPromptEventBytes = 64 * 1024;

using InstallDone = extensions::ExtensionInstallPromptClient::DoneCallback;
using InstallPayload =
    extensions::ExtensionInstallPromptClient::DoneCallbackPayload;
using InstallResult = extensions::ExtensionInstallPromptClient::Result;

void ApplyDesktopAutoPictureInPicture(Profile* profile) {
  if (!profile || profile->IsOffTheRecord() || profile->ShutdownStarted()) {
    return;
  }
  if (HostContentSettingsMap* map =
          HostContentSettingsMapFactory::GetForProfile(profile)) {
    map->SetDefaultContentSetting(
        ContentSettingsType::AUTO_PICTURE_IN_PICTURE,
        g_ardia_auto_picture_in_picture_off ? CONTENT_SETTING_BLOCK
                                            : CONTENT_SETTING_ALLOW);
  }
}

class DesktopAutoPictureInPictureApplier : public ProfileManagerObserver {
 public:
  static DesktopAutoPictureInPictureApplier* Get() {
    static base::NoDestructor<DesktopAutoPictureInPictureApplier> applier;
    return applier.get();
  }

  void ApplyAll() {
    ProfileManager* manager =
        g_browser_process ? g_browser_process->profile_manager() : nullptr;
    if (!manager) {
      return;
    }
    if (!observation_.IsObserving()) {
      observation_.Observe(manager);
    }
    for (Profile* profile : manager->GetLoadedProfiles()) {
      ApplyDesktopAutoPictureInPicture(profile);
    }
  }

 private:
  friend class base::NoDestructor<DesktopAutoPictureInPictureApplier>;

  DesktopAutoPictureInPictureApplier() = default;
  ~DesktopAutoPictureInPictureApplier() override = default;

  void OnProfileAdded(Profile* profile) override {
    ApplyDesktopAutoPictureInPicture(profile);
  }

  void OnProfileManagerDestroying() override { observation_.Reset(); }

  base::ScopedObservation<ProfileManager, ProfileManagerObserver> observation_{
      this};
};

std::string InstallPromptTypeName(
    extensions::InstallPromptData::PromptType type) {
  switch (type) {
    case extensions::InstallPromptData::INSTALL_PROMPT:
      return "install";
    case extensions::InstallPromptData::RE_ENABLE_PROMPT:
      return "re-enable";
    case extensions::InstallPromptData::PERMISSIONS_PROMPT:
      return "permissions";
    case extensions::InstallPromptData::EXTERNAL_INSTALL_PROMPT:
      return "external";
    case extensions::InstallPromptData::REMOTE_INSTALL_PROMPT:
      return "remote";
    case extensions::InstallPromptData::REPAIR_PROMPT:
      return "repair";
    default:
      return "other";
  }
}

void AbortDesktopExtensionInstall(const std::string& request_id);

class DesktopPendingExtensionInstall : public content::WebContentsObserver,
                                       public ProfileObserver {
 public:
  DesktopPendingExtensionInstall(InstallDone done_callback,
                                 Profile* owner_profile,
                                 content::WebContents* parent,
                                 std::string request_id)
      : content::WebContentsObserver(parent),
        done(std::move(done_callback)),
        profile(owner_profile->GetWeakPtr()),
        request_id_(std::move(request_id)) {
    if (owner_profile) {
      profile_observation_.Observe(owner_profile);
    }
  }

  void WebContentsDestroyed() override {
    parent_destroyed = true;
    content::GetUIThreadTaskRunner({})->PostTask(
        FROM_HERE,
        base::BindOnce(&ResolveDesktopExtensionInstall, request_id_, false));
  }

  void OnProfileWillBeDestroyed(Profile*) override {
    profile_observation_.Reset();
    AbortDesktopExtensionInstall(request_id_);
  }

  InstallDone done;
  base::WeakPtr<Profile> profile;
  bool parent_destroyed = false;
  bool emitted = false;

 private:
  base::ScopedObservation<Profile, ProfileObserver> profile_observation_{this};
  std::string request_id_;
};

struct ExtensionInstallPromptState {
  DesktopBridgeEventEmitter emit;
  ProfileDisplayNameFn display_name;
  int last_id = 0;
  std::map<std::string, std::unique_ptr<DesktopPendingExtensionInstall>>
      prompts;
};

ExtensionInstallPromptState& InstallPromptState() {
  static base::NoDestructor<ExtensionInstallPromptState> state;
  return *state;
}

void EmitDesktopExtensionInstallDismissed(const std::string& request_id) {
  auto& state = InstallPromptState();
  if (!state.emit) {
    return;
  }
  base::DictValue event;
  event.Set("event", "extensionInstallDismissed");
  event.Set("requestId", request_id);
  state.emit.Run(std::move(event));
}

void AbortDesktopExtensionInstall(const std::string& request_id) {
  auto& state = InstallPromptState();
  auto it = state.prompts.find(request_id);
  if (it == state.prompts.end()) {
    return;
  }
  const std::string dismissed_id = request_id;
  auto pending = std::move(it->second);
  state.prompts.erase(it);
  if (!pending) {
    return;
  }
  const bool dismiss = pending->emitted;
  InstallDone done = std::move(pending->done);
  pending.reset();
  if (done) {
    std::move(done).Run(InstallPayload(InstallResult::ABORTED));
  }
  if (dismiss) {
    EmitDesktopExtensionInstallDismissed(dismissed_id);
  }
}

bool HostDesktopExtensionInstallPrompt(
    Profile* profile,
    content::WebContents* parent,
    const extensions::InstallPromptData& prompt,
    InstallDone* done_callback) {
  const extensions::Extension* extension = prompt.extension();
  auto& state = InstallPromptState();
  if (!extension || !done_callback || done_callback->is_null() || !profile ||
      profile->ShutdownStarted() || !state.emit) {
    return false;
  }
  const std::string request_id =
      "install" + base::NumberToString(++state.last_id);
  if (prompt.type() == extensions::InstallPromptData::EXTERNAL_INSTALL_PROMPT) {
    state.prompts[request_id] = std::make_unique<DesktopPendingExtensionInstall>(
        std::move(*done_callback), profile, nullptr, request_id);
    content::GetUIThreadTaskRunner({})->PostTask(
        FROM_HERE,
        base::BindOnce(&AbortDesktopExtensionInstall, request_id));
    return true;
  }
  base::ListValue permissions;
  for (size_t i = 0; i < prompt.GetPermissionCount(); ++i) {
    permissions.Append(base::UTF16ToUTF8(prompt.GetPermission(i)));
  }
  std::string icon;
  if (!prompt.icon().IsEmpty()) {
    if (auto png = prompt.icon().As1xPNGBytes(); png && png->size()) {
      icon = "data:image/png;base64," +
             base::Base64Encode(base::span<const uint8_t>(*png));
    }
  }
  base::DictValue payload;
  payload.Set("requestId", request_id);
  payload.Set("id", extension->id());
  payload.Set("name", extension->name());
  payload.Set("version", extension->VersionString());
  payload.Set("type", InstallPromptTypeName(prompt.type()));
  payload.Set("icon", std::move(icon));
  payload.Set("permissions", std::move(permissions));

  Profile* original = profile->GetOriginalProfile();
  base::DictValue event;
  event.Set("event", "extensionInstallPrompt");
  event.Set("profile", DesktopNameOfProfile(original, state.display_name));
  if (parent &&
      Profile::FromBrowserContext(parent->GetBrowserContext()) == original) {
    if (DesktopTabObserver* observer =
            DesktopTabObserver::FromWebContents(parent);
        observer && !observer->key().empty()) {
      event.Set("key", observer->key());
    }
  }
  event.Set("prompt", std::move(payload));
  if (SerializeJson(event).size() > kMaxPromptEventBytes) {
    if (base::DictValue* prompt_dict = event.FindDict("prompt")) {
      prompt_dict->Set("icon", "");
    }
    if (SerializeJson(event).size() > kMaxPromptEventBytes) {
      state.prompts[request_id] =
          std::make_unique<DesktopPendingExtensionInstall>(
              std::move(*done_callback), profile, nullptr, request_id);
      content::GetUIThreadTaskRunner({})->PostTask(
          FROM_HERE,
          base::BindOnce(&AbortDesktopExtensionInstall, request_id));
      return true;
    }
  }

  state.prompts[request_id] = std::make_unique<DesktopPendingExtensionInstall>(
      std::move(*done_callback), profile, parent, request_id);

  content::GetUIThreadTaskRunner({})->PostTask(
      FROM_HERE,
      base::BindOnce(
          [](std::string id, base::DictValue bridge_event) {
            auto& current = InstallPromptState();
            auto pending = current.prompts.find(id);
            if (pending != current.prompts.end() &&
                !pending->second->parent_destroyed &&
                pending->second->profile &&
                !pending->second->profile->ShutdownStarted() && current.emit) {
              pending->second->emitted = true;
              current.emit.Run(std::move(bridge_event));
            }
          },
          request_id, std::move(event)));
  return true;
}

DesktopBridgeEventEmitter& SidePanelEmitter() {
  static base::NoDestructor<DesktopBridgeEventEmitter> emitter;
  return *emitter;
}

bool HostDesktopExtensionSidePanel(BrowserWindowInterface* browser,
                                   content::WebContents* contents,
                                   const extensions::ExtensionId& extension_id,
                                   bool open) {
  if (!SidePanelEmitter()) {
    return false;
  }
  if (tabs::TabInterface* active = !contents && browser
                                       ? browser->GetActiveTabInterface()
                                       : nullptr) {
    contents = active->GetContents();
  }
  DesktopTabObserver* observer =
      contents ? DesktopTabObserver::FromWebContents(contents) : nullptr;
  if (!observer || observer->key().empty()) {
    return true;
  }
  base::DictValue panel;
  panel.Set("extensionId", extension_id);
  panel.Set("open", open);
  base::DictValue event;
  event.Set("event", "extensionSidePanel");
  event.Set("key", observer->key());
  event.Set("panel", std::move(panel));
  SidePanelEmitter().Run(std::move(event));
  return true;
}

}

DesktopEngineOpHooks::DesktopEngineOpHooks() = default;
DesktopEngineOpHooks::DesktopEngineOpHooks(DesktopEngineOpHooks&&) = default;
DesktopEngineOpHooks& DesktopEngineOpHooks::operator=(DesktopEngineOpHooks&&) =
    default;
DesktopEngineOpHooks::~DesktopEngineOpHooks() = default;

void SetDesktopAutoPictureInPicture(bool enabled) {
  g_ardia_auto_picture_in_picture_off = !enabled;
  DesktopAutoPictureInPictureApplier::Get()->ApplyAll();
}

void InstallDesktopExtensionInstallPrompt(DesktopBridgeEventEmitter emit,
                                          ProfileDisplayNameFn display_name) {
  auto& state = InstallPromptState();
  state.emit = std::move(emit);
  state.display_name = std::move(display_name);
  g_ardia_extension_install_prompt = &HostDesktopExtensionInstallPrompt;
}

void UninstallDesktopExtensionInstallPrompt() {
  if (g_ardia_extension_install_prompt == &HostDesktopExtensionInstallPrompt) {
    g_ardia_extension_install_prompt = nullptr;
  }
  auto& state = InstallPromptState();
  state.emit.Reset();
  state.display_name.Reset();
  auto pending = std::move(state.prompts);
  state.prompts.clear();
  for (auto& [request_id, entry] : pending) {
    if (!entry || !entry->profile || !entry->done) {
      continue;
    }
    InstallDone done = std::move(entry->done);
    entry.reset();
    std::move(done).Run(InstallPayload(InstallResult::ABORTED));
  }
}

void InstallDesktopExtensionSidePanel(DesktopBridgeEventEmitter emit) {
  SidePanelEmitter() = std::move(emit);
  g_ardia_extension_side_panel = &HostDesktopExtensionSidePanel;
}

void UninstallDesktopExtensionSidePanel() {
  if (g_ardia_extension_side_panel == &HostDesktopExtensionSidePanel) {
    g_ardia_extension_side_panel = nullptr;
  }
  SidePanelEmitter().Reset();
}

void ResolveDesktopExtensionInstall(const std::string& request_id,
                                    bool accepted) {
  auto& state = InstallPromptState();
  auto it = state.prompts.find(request_id);
  if (it == state.prompts.end()) {
    return;
  }
  const std::string dismissed_id = request_id;
  auto pending = std::move(it->second);
  state.prompts.erase(it);
  if (!pending->profile) {
    const bool dismiss = pending->emitted;
    pending.reset();
    if (dismiss) {
      EmitDesktopExtensionInstallDismissed(dismissed_id);
    }
    return;
  }
  if (pending->profile->ShutdownStarted()) {
    const bool dismiss = pending->emitted;
    InstallDone done = std::move(pending->done);
    pending.reset();
    std::move(done).Run(InstallPayload(InstallResult::ABORTED));
    if (dismiss) {
      EmitDesktopExtensionInstallDismissed(dismissed_id);
    }
    return;
  }
  const bool dismiss = pending->emitted && pending->parent_destroyed;
  accepted = accepted && !pending->parent_destroyed;
  InstallDone done = std::move(pending->done);
  pending.reset();
  std::move(done).Run(InstallPayload(
      accepted ? InstallResult::ACCEPTED : InstallResult::USER_CANCELED));
  if (dismiss) {
    EmitDesktopExtensionInstallDismissed(dismissed_id);
  }
}

std::optional<base::Value> DispatchDesktopEngineOp(
    std::string_view op,
    const base::DictValue& args,
    const DesktopEngineOpHooks& hooks) {
  if (op == "setCommandScrollZoom") {
    g_ardia_linux_wheel_zoom_off = !args.FindBool("enabled").value_or(true);
    return base::Value(OkDict());
  }
  if (op == "setAutoPictureInPicture") {
    SetDesktopAutoPictureInPicture(args.FindBool("enabled").value_or(false));
    return base::Value(OkDict());
  }
  if (op == "setPictureInPictureClosePausesVideo" &&
      hooks.set_pip_close_pauses_video) {
    hooks.set_pip_close_pauses_video.Run(
        args.FindBool("pauses").value_or(false));
    return base::Value(OkDict());
  }
  if (op == "setPipCaptionStyle") {
    return base::Value(DesktopPipCaptions::SetStyle(args)
                           ? OkDict()
                           : ErrorDict("not a caption style"));
  }
  if (op == "startCasting") {
    StartDesktopCasting(args.FindInt("dialogId").value_or(0),
                        StringArg(args, "sinkId"),
                        args.FindInt("mode").value_or(0));
    return base::Value(OkDict());
  }
  if (op == "stopCasting") {
    StopDesktopCasting(args.FindInt("dialogId").value_or(0),
                       StringArg(args, "routeId"));
    return base::Value(OkDict());
  }
  if (op == "closeCastDialog") {
    CloseDesktopCastDialog(args.FindInt("dialogId").value_or(0));
    return base::Value(OkDict());
  }
  if (op == "terminateCastRoute") {
    TerminateDesktopCastRoute(StringArg(args, "routeId"));
    return base::Value(OkDict());
  }
  if (op == "selectDevice") {
    SelectDevice(args.FindInt("chooserId").value_or(0),
                 args.FindInt("index").value_or(-1));
    return base::Value(OkDict());
  }
  if (op == "deviceChooserAction") {
    ActOnDeviceChooser(args.FindInt("chooserId").value_or(0),
                       StringArg(args, "action"));
    return base::Value(OkDict());
  }
  if (op == "resolvePermission") {
    ResolvePermissionPrompt(StringArg(args, "requestId"),
                            StringArg(args, "result"),
                            args.FindBool("remember").value_or(false));
    return base::Value(OkDict());
  }
  if (op == "resolveExternalApp") {
    ResolveDesktopExternalApp(StringArg(args, "requestId"),
                              args.FindBool("open").value_or(false),
                              args.FindBool("remember").value_or(false));
    return base::Value(OkDict());
  }
  if (op == "testExternalLaunches") {
    return base::Value(DesktopExternalLaunchesForTest());
  }
  if (op == "setPageScript") {
    return base::Value(
        DesktopPageChannel::SetPageScript(StringArg(args, "script"))
            ? OkDict()
            : ErrorDict("the page script is too large"));
  }
  if (op == "resolveExtensionInstall") {
    ResolveDesktopExtensionInstall(StringArg(args, "requestId"),
                                   args.FindBool("accepted").value_or(false));
    return base::Value(OkDict());
  }
  if (op == "setDefaultSearchEngine") {
    const std::optional<std::string> error = SetDesktopDefaultSearchEngine(
        StringArg(args, "name"), StringArg(args, "keyword"),
        StringArg(args, "url"));
    return base::Value(error ? ErrorDict(*error) : OkDict());
  }
  return std::nullopt;
}

}
