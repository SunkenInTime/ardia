from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

WINDOWS = Path(__file__).resolve().parents[1]
APP = WINDOWS / 'src/ardia/win'
COMPILER = shutil.which('clang++') or shutil.which('g++')

STUBS = r'''
#pragma once
#include <cassert>
#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <tuple>
#include <utility>
#include <vector>
namespace base {
struct DictValue {
  std::map<std::string, std::string> fields;
  void Set(std::string_view name, std::string value) { fields[std::string(name)] = std::move(value); }
  void Set(std::string_view name, DictValue value) {
    for (auto& [key, inner] : value.fields) fields[std::string(name) + "." + key] = inner;
  }
  DictValue Clone() const { return *this; }
};
}
namespace ui {
struct Accelerator {
  int key = 0;
  int modifiers = 0;
  bool repeat = false;
  bool IsRepeat() const { return repeat; }
  bool operator<(const Accelerator& other) const {
    return std::tie(key, modifiers) < std::tie(other.key, other.modifiers);
  }
};
struct GlobalAcceleratorListener {
  bool suspended = false;
  static GlobalAcceleratorListener* GetInstance() {
    static GlobalAcceleratorListener listener;
    return &listener;
  }
  bool IsShortcutHandlingSuspended() const { return suspended; }
};
}
namespace extensions {
using ExtensionId = std::string;
struct ActionInfo { enum class Type { kAction, kBrowser, kPage }; };
struct Command {
  std::string name;
  ui::Accelerator keys;
  const std::string& command_name() const { return name; }
  const ui::Accelerator& accelerator() const { return keys; }
  static bool IsActionRelatedCommand(const std::string& name) { return name.starts_with("_execute_"); }
};
}
namespace ui { using CommandMap = std::map<std::string, extensions::Command>; }
namespace extensions {
struct Extension {
  std::string id_;
  ActionInfo::Type type;
  std::optional<Command> action;
  bool incognito = false;
  const std::string& id() const { return id_; }
};
inline std::vector<Extension> installed;
}
namespace content {
struct BrowserContext {
  bool off_the_record = false;
  bool IsOffTheRecord() const { return off_the_record; }
};
}
using Profile = content::BrowserContext;
class BrowserWindowInterface {
 public:
  Profile profile;
  Profile* GetProfile() { return &profile; }
};
struct TabListInterface { static TabListInterface* From(BrowserWindowInterface*) { return nullptr; } };
namespace extensions {
namespace util {
inline bool IsIncognitoEnabled(const std::string& id, content::BrowserContext*) {
  for (const Extension& extension : installed) if (extension.id() == id) return extension.incognito;
  return false;
}
}
struct CommandService {
  enum QueryType { ALL, ACTIVE };
  static CommandService* Get(content::BrowserContext*) {
    static CommandService service;
    return &service;
  }
  bool GetExtensionActionCommand(const std::string& id, ActionInfo::Type type, QueryType, Command* command, bool*) {
    for (const Extension& extension : installed) {
      if (extension.id() == id && extension.type == type && extension.action) {
        *command = *extension.action;
        return true;
      }
    }
    return false;
  }
};
class ExtensionKeybindingRegistry {
 public:
  enum ExtensionFilter { ALL_EXTENSIONS };
  ExtensionKeybindingRegistry(content::BrowserContext* context, TabListInterface*, ExtensionFilter)
      : context_(context) {}
  virtual ~ExtensionKeybindingRegistry() = default;
  void Init() {
    for (const Extension& extension : installed) Add(extension, "");
  }
  void Add(const Extension& extension, const std::string& name) {
    ui::CommandMap commands;
    if (ShouldIgnoreCommand(name) || !PopulateCommands(&extension, &commands)) return;
    for (const auto& [key, command] : commands) {
      RegisterAccelerator(command.accelerator(), extension.id(), command.command_name());
    }
  }
  void Remove(const ui::Accelerator& accelerator) { UnregisterAccelerator(accelerator); }
  content::BrowserContext* browser_context() const { return context_; }

 private:
  virtual bool PopulateCommands(const Extension*, ui::CommandMap*) = 0;
  virtual bool RegisterAccelerator(const ui::Accelerator&, const ExtensionId&, const std::string&) = 0;
  virtual void UnregisterAccelerator(const ui::Accelerator&) = 0;
  virtual bool ShouldIgnoreCommand(const std::string&) const = 0;
  content::BrowserContext* context_;
};
}
namespace ardia_win {
inline std::string answer = "true";
inline std::vector<base::DictValue> asked, sent;
inline std::optional<std::string> AskQuestion(const base::DictValue& question) {
  asked.push_back(question);
  return answer.empty() ? std::nullopt : std::optional(answer);
}
inline void Emit(std::string_view topic, base::DictValue event) {
  assert(topic == "bridge");
  sent.push_back(std::move(event));
}
}
'''

CHECKS = r'''
#include "ardia/win/extension_action_shortcuts.h"
using extensions::ActionInfo;
using extensions::Command;
using ardia_win::asked;
using ardia_win::sent;
using Fields = std::map<std::string, std::string>;
int main() {
  const ui::Accelerator open{1, 6}, old_kind{2, 6}, secret{3, 6}, other{1, 2};
  ui::Accelerator held = open;
  held.repeat = true;
  extensions::installed = {{"popup", ActionInfo::Type::kAction, Command{"_execute_action", open}},
                           {"mv2", ActionInfo::Type::kBrowser, Command{"_execute_browser_action", old_kind}, true},
                           {"unbound", ActionInfo::Type::kAction, std::nullopt}};
  BrowserWindowInterface browser;
  ardia_win::ExtensionActionShortcuts shortcuts(&browser);

  assert(!shortcuts.Run(other, "t-1") && !shortcuts.Run(secret, "t-1") && asked.empty());
  assert(shortcuts.Run(open, "t-1"));
  assert((asked.at(0).fields == Fields{{"question", "extensionActionShortcut"}, {"tab", "t-1"}, {"payload.extensionId", "popup"}}));
  assert((sent.at(0).fields == Fields{{"event", "extensionActionShortcut"}, {"key", "t-1"}, {"shortcut.extensionId", "popup"}}));
  assert(shortcuts.Run(held, "t-1") && asked.size() == 1 && sent.size() == 1);
  assert(shortcuts.Run(old_kind, "t-2") && sent.at(1).fields.at("shortcut.extensionId") == "mv2");

  for (const char* no : {"false", ""}) {
    ardia_win::answer = no;
    assert(!shortcuts.Run(open, "t-1") && sent.size() == 2);
  }
  ardia_win::answer = "true";

  ui::GlobalAcceleratorListener::GetInstance()->suspended = true;
  assert(!shortcuts.Run(open, "t-1") && sent.size() == 2);
  ui::GlobalAcceleratorListener::GetInstance()->suspended = false;

  shortcuts.Remove(open);
  assert(!shortcuts.Run(open, "t-1"));
  shortcuts.Add(extensions::installed[0], "named-command");
  assert(!shortcuts.Run(open, "t-1"));
  shortcuts.Add(extensions::installed[0], "_execute_action");
  assert(shortcuts.Run(open, "t-1") && sent.size() == 3);

  BrowserWindowInterface hidden{{true}};
  ardia_win::ExtensionActionShortcuts in_private(&hidden);
  assert(!in_private.Run(open, "t-3") && in_private.Run(old_kind, "t-3") && sent.size() == 4);
}
'''

STAND_INS = [
    'ardia/win/api.h', 'base/values.h', 'chrome/browser/extensions/commands/command_service.h',
    'chrome/browser/extensions/extension_keybinding_registry.h', 'chrome/browser/profiles/profile.h',
    'chrome/browser/tab_list/tab_list_interface.h', 'chrome/browser/ui/browser_window/public/browser_window_interface.h',
    'extensions/browser/extension_util.h', 'extensions/common/api/extension_action/action_info.h',
    'extensions/common/command.h', 'extensions/common/extension.h', 'extensions/common/extension_id.h',
    'ui/base/accelerators/accelerator.h',
    'ui/base/accelerators/global_accelerator_listener/global_accelerator_listener.h',
]


class ExtensionActionShortcutTests(unittest.TestCase):
    def test_the_host_offers_every_page_key_to_the_shown_tabs_extensions(self):
        host = (APP / 'host.cc').read_text()
        self.assertIn('g_ardia_win_dispatch_reserved_shortcut = &HostRunsExtensionShortcut;', host)
        self.assertIn('g_ardia_win_dispatch_reserved_shortcut = nullptr;', host)
        self.assertIn('return hosted.extension_shortcuts->Run(accelerator, hosted.shown);', host)
        offered = host[host.index('bool Host::RunExtensionShortcutFor('):host.index('void Host::AttachWindow(')]
        self.assertIn('hosted.parent != parent || hosted.shown != tab', offered)
        for refusal in ('!::IsWindowEnabled(parent)', 'focus->shortcut_handling_suspended()'):
            self.assertLess(offered.index(refusal), offered.index('RunExtensionShortcut(focus, accelerator)'))
        self.assertIn('focus->HasPriorityHandler(accelerator) &&\n            focus->ProcessAccelerator(accelerator)', offered)
        patch = (WINDOWS / 'patches/chromium-win-hosted-no-browser-shortcuts.patch').read_text()
        self.assertLess(patch.index('g_ardia_win_dispatch_reserved_shortcut(focus_manager, accelerator)'),
                        patch.index('focus_manager->HasPriorityHandler(accelerator)'))

    @unittest.skipUnless(COMPILER, 'needs a C++ compiler')
    def test_a_shortcut_activates_its_extension_once_in_the_tab_it_was_pressed_in(self):
        with tempfile.TemporaryDirectory(prefix='ardia-extension-shortcuts-') as folder:
            root = Path(folder)
            (root / 'stubs.h').write_text(STUBS)
            for name in STAND_INS:
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text('#pragma once\n#include "stubs.h"\n')
            shutil.copy(APP / 'extension_action_shortcuts.h', root / 'ardia/win/extension_action_shortcuts.h')
            (root / 'checks.cc').write_text(CHECKS)
            binary = root / 'checks'
            subprocess.run([COMPILER, '-std=c++20', '-Wall', '-Werror', '-UNDEBUG', '-I', str(root), str(root / 'checks.cc'),
                            str(APP / 'extension_action_shortcuts.cc'), '-o', str(binary)], check=True)
            subprocess.run([str(binary)], check=True, timeout=10)


if __name__ == '__main__':
    unittest.main()
