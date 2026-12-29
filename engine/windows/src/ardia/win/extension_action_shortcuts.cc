#include "ardia/win/extension_action_shortcuts.h"

#include <utility>

#include "ardia/win/api.h"
#include "base/values.h"
#include "chrome/browser/extensions/commands/command_service.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/tab_list/tab_list_interface.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "extensions/browser/extension_util.h"
#include "extensions/common/api/extension_action/action_info.h"
#include "extensions/common/command.h"
#include "extensions/common/extension.h"
#include "ui/base/accelerators/global_accelerator_listener/global_accelerator_listener.h"

namespace ardia_win {

namespace {

bool RecordingAShortcut() {
  const ui::GlobalAcceleratorListener* global =
      ui::GlobalAcceleratorListener::GetInstance();
  return global && global->IsShortcutHandlingSuspended();
}

}

ExtensionActionShortcuts::ExtensionActionShortcuts(
    BrowserWindowInterface* browser)
    : ExtensionKeybindingRegistry(browser->GetProfile(),
                                  TabListInterface::From(browser),
                                  ALL_EXTENSIONS) {
  Init();
}

ExtensionActionShortcuts::~ExtensionActionShortcuts() = default;

bool ExtensionActionShortcuts::Run(const ui::Accelerator& accelerator,
                                   const std::string& tab) const {
  const auto action = actions_.find(accelerator);
  if (action == actions_.end() || RecordingAShortcut()) {
    return false;
  }
  if (accelerator.IsRepeat()) {
    return true;
  }
  base::DictValue shortcut;
  shortcut.Set("extensionId", action->second);
  base::DictValue question;
  question.Set("question", "extensionActionShortcut");
  question.Set("tab", tab);
  question.Set("payload", shortcut.Clone());
  if (AskQuestion(question) != "true") {
    return false;
  }
  base::DictValue event;
  event.Set("event", "extensionActionShortcut");
  event.Set("key", tab);
  event.Set("shortcut", std::move(shortcut));
  Emit("bridge", std::move(event));
  return true;
}

bool ExtensionActionShortcuts::PopulateCommands(
    const extensions::Extension* extension,
    ui::CommandMap* commands) {
  content::BrowserContext* context = browser_context();
  if (context->IsOffTheRecord() &&
      !extensions::util::IsIncognitoEnabled(extension->id(), context)) {
    return false;
  }
  using Type = extensions::ActionInfo::Type;
  extensions::CommandService* service =
      extensions::CommandService::Get(context);
  for (Type type : {Type::kAction, Type::kBrowser, Type::kPage}) {
    extensions::Command action;
    if (service->GetExtensionActionCommand(extension->id(), type,
                                           extensions::CommandService::ACTIVE,
                                           &action, nullptr)) {
      (*commands)[action.command_name()] = action;
      return true;
    }
  }
  return false;
}

bool ExtensionActionShortcuts::RegisterAccelerator(
    const ui::Accelerator& accelerator,
    const extensions::ExtensionId& extension_id,
    const std::string& command_name) {
  actions_[accelerator] = extension_id;
  return true;
}

void ExtensionActionShortcuts::UnregisterAccelerator(
    const ui::Accelerator& accelerator) {
  actions_.erase(accelerator);
}

bool ExtensionActionShortcuts::ShouldIgnoreCommand(
    const std::string& command) const {
  return !command.empty() &&
         !extensions::Command::IsActionRelatedCommand(command);
}

}
