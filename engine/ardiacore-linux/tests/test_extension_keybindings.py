import pathlib
import tempfile
import unittest

from support import LINUX, compile_and_run

STUBS = r'''
#pragma once
#include <functional>
#include <map>
#include <string>
#include <vector>
namespace base {
template <typename T> struct RepeatingCallback : std::function<T> {
  using std::function<T>::function;
  template <typename... A> auto Run(A... args) const { return (*this)(args...); }
};
}
template <typename T> using raw_ptr = T*;
namespace ui {
enum { EF_SHIFT_DOWN = 1, EF_CONTROL_DOWN = 2, EF_ALT_DOWN = 4, EF_COMMAND_DOWN = 8, EF_IS_REPEAT = 16 };
struct Accelerator {
  int key = 0;
  int flags = 0;
  Accelerator() = default;
  Accelerator(int key_code, int modifiers) : key(key_code), flags(modifiers) {}
  int key_code() const { return key; }
  int modifiers() const { return flags; }
  bool IsRepeat() const { return flags & EF_IS_REPEAT; }
};
}
namespace content {
class WebContents {};
struct BrowserContext { bool IsOffTheRecord() const { return false; } };
}
using Profile = content::BrowserContext;
struct TabStripModel {
  content::WebContents* active = nullptr;
  content::WebContents* GetActiveWebContents() { return active; }
};
class BrowserWindowInterface {
 public:
  Profile profile;
  TabStripModel tabs;
  Profile* GetProfile() { return &profile; }
  TabStripModel* GetTabStripModel() { return &tabs; }
};
struct TabListInterface { static TabListInterface* From(BrowserWindowInterface*) { return nullptr; } };
namespace extensions {
using ExtensionId = std::string;
struct ActionInfo { enum class Type { kAction }; };
struct Command {
  std::string name;
  ui::Accelerator keys;
  const std::string& command_name() const { return name; }
};
struct Extension {
  std::string id_;
  const std::string& id() const { return id_; }
};
namespace util { inline bool IsIncognitoEnabled(const std::string&, content::BrowserContext*) { return true; } }
}
namespace ui { using CommandMap = std::map<std::string, extensions::Command>; }
namespace extensions {
struct CommandService {
  enum QueryType { ACTIVE };
  enum CommandScope { REGULAR };
  static CommandService* Get(content::BrowserContext*) {
    static CommandService service;
    return &service;
  }
  bool GetNamedCommands(const std::string&, QueryType, CommandScope, ui::CommandMap* commands) {
    (*commands)["named"] = Command{"named", {'9', ui::EF_CONTROL_DOWN | ui::EF_SHIFT_DOWN}};
    return true;
  }
  bool GetExtensionActionCommand(const std::string&, ActionInfo::Type, QueryType, Command* command, bool*) {
    *command = Command{"_execute_action", {'Y', ui::EF_CONTROL_DOWN | ui::EF_SHIFT_DOWN}};
    return true;
  }
};
class ExtensionKeybindingRegistry {
 public:
  enum ExtensionFilter { ALL_EXTENSIONS };
  ExtensionKeybindingRegistry(content::BrowserContext* context, TabListInterface*, ExtensionFilter) : context_(context) {}
  virtual ~ExtensionKeybindingRegistry() = default;
  void Init() {
    const Extension extension{"alpha"};
    ui::CommandMap commands;
    PopulateCommands(&extension, &commands);
    for (const auto& [name, command] : commands) RegisterAccelerator(command.keys, extension.id(), name);
  }
  void Shutdown() { context_ = nullptr; }
  bool shortcut_handling_suspended() const { return suspended; }
  bool suspended = false;
  std::vector<int> notified;

 protected:
  content::BrowserContext* browser_context() const { return context_; }
  bool NotifyEventTargets(const ui::Accelerator& accelerator) {
    notified.push_back(accelerator.key_code());
    return true;
  }

 private:
  virtual bool PopulateCommands(const Extension*, ui::CommandMap*) { return false; }
  virtual bool RegisterAccelerator(const ui::Accelerator&, const ExtensionId&, const std::string&) { return false; }
  virtual void UnregisterAccelerator(const ui::Accelerator&) {}
  virtual bool ShouldIgnoreCommand(const std::string&) const { return false; }
  content::BrowserContext* context_;
};
struct ExtensionCommandsGlobalRegistry : ExtensionKeybindingRegistry {
  ExtensionCommandsGlobalRegistry() : ExtensionKeybindingRegistry(nullptr, nullptr, ALL_EXTENSIONS) {}
  static ExtensionCommandsGlobalRegistry* Get(content::BrowserContext* context) {
    static ExtensionCommandsGlobalRegistry registry;
    return context ? &registry : (std::abort(), nullptr);
  }
};
}
'''

CHECKS = r'''
#undef NDEBUG
#include <cassert>
#include "ardia/linux/ac_linux_extension_keybindings.h"
#include "chrome/browser/extensions/extension_commands_global_registry.h"
int main() {
  constexpr int both = ui::EF_CONTROL_DOWN | ui::EF_SHIFT_DOWN;
  const ui::Accelerator action('Y', both), held('Y', both | ui::EF_IS_REPEAT), named('9', both), free_key('U', both);
  content::WebContents page;
  BrowserWindowInterface browser;
  browser.tabs.active = &page;
  std::vector<std::string> ran;
  ardia::LinuxExtensionKeybindings keys(&browser, [&](content::WebContents* contents, const std::string& id) {
    assert(contents == &page);
    ran.push_back(id);
    return true;
  });
  assert(!keys.Handle(free_key, false) && ran.empty() && keys.notified.empty());
  assert(keys.Handle(action, false) && ran == std::vector<std::string>{"alpha"} && keys.notified.empty());
  assert(keys.Handle(held, false) && ran.size() == 1);
  assert(keys.Handle(named, false) && keys.notified == std::vector<int>{'9'} && ran.size() == 1);
  assert(!keys.Handle(action, true) && !keys.Handle(named, true));

  extensions::ExtensionCommandsGlobalRegistry::Get(&browser.profile)->suspended = true;
  assert(!keys.Handle(action, false) && !keys.Handle(named, false) && ran.size() == 1 && keys.notified.size() == 1);
  extensions::ExtensionCommandsGlobalRegistry::Get(&browser.profile)->suspended = false;
  assert(keys.Handle(action, false) && ran.size() == 2);

  keys.Shutdown();
  assert(!keys.Handle(action, false) && !keys.Handle(named, false) && ran.size() == 2);
}
'''

STAND_INS = [
    'base/functional/callback.h', 'base/memory/raw_ptr.h', 'chrome/browser/extensions/commands/command_service.h',
    'chrome/browser/extensions/extension_commands_global_registry.h',
    'chrome/browser/extensions/extension_keybinding_registry.h', 'chrome/browser/profiles/profile.h',
    'chrome/browser/tab_list/tab_list_interface.h', 'chrome/browser/ui/browser_window/public/browser_window_interface.h',
    'chrome/browser/ui/tabs/tab_strip_model.h', 'content/public/browser/web_contents.h',
    'extensions/browser/extension_util.h', 'extensions/common/api/extension_action/action_info.h',
    'extensions/common/command.h', 'extensions/common/extension.h', 'extensions/common/extension_id.h',
    'ui/base/accelerators/accelerator.h', 'ui/events/event_constants.h',
]


class ExtensionKeybindingTests(unittest.TestCase):
    def test_a_key_runs_its_extension_but_not_while_a_shortcut_is_recorded(self):
        with tempfile.TemporaryDirectory(prefix='ardia-extension-keybindings-') as folder:
            root = pathlib.Path(folder)
            (root / 'stubs.h').write_text('#include <cstdlib>\n' + STUBS)
            for name in STAND_INS:
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text('#pragma once\n#include "stubs.h"\n')
            (root / 'checks.cc').write_text(CHECKS)
            compile_and_run(self, 'extension-keybindings', [
                LINUX / 'ac_linux_extension_keybindings.cc', LINUX / 'ac_linux_extension_shortcuts.cc', root / 'checks.cc',
            ], extra_includes=[root])


if __name__ == '__main__':
    unittest.main()
