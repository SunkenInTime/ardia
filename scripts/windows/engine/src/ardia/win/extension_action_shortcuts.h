#ifndef ARDIA_WIN_EXTENSION_ACTION_SHORTCUTS_H_
#define ARDIA_WIN_EXTENSION_ACTION_SHORTCUTS_H_

#include <map>
#include <string>

#include "chrome/browser/extensions/extension_keybinding_registry.h"
#include "extensions/common/extension_id.h"
#include "ui/base/accelerators/accelerator.h"

class BrowserWindowInterface;

namespace ardia_win {

class ExtensionActionShortcuts : public extensions::ExtensionKeybindingRegistry {
 public:
  explicit ExtensionActionShortcuts(BrowserWindowInterface* browser);
  ExtensionActionShortcuts(const ExtensionActionShortcuts&) = delete;
  ExtensionActionShortcuts& operator=(const ExtensionActionShortcuts&) = delete;
  ~ExtensionActionShortcuts() override;

  bool Run(const ui::Accelerator& accelerator, const std::string& tab) const;

 private:
  bool PopulateCommands(const extensions::Extension* extension,
                        ui::CommandMap* commands) override;
  bool RegisterAccelerator(const ui::Accelerator& accelerator,
                           const extensions::ExtensionId& extension_id,
                           const std::string& command_name) override;
  void UnregisterAccelerator(const ui::Accelerator& accelerator) override;
  bool ShouldIgnoreCommand(const std::string& command) const override;

  std::map<ui::Accelerator, extensions::ExtensionId> actions_;
};

}

#endif
