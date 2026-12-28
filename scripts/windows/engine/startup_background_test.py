import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent
WIN = ROOT / 'src/ardia/win'
CORE = ROOT.parents[2] / 'engine/ardiacore/src'

FIXTURE = r"""
#include <algorithm>
#include <cassert>
#include <initializer_list>
#include <iostream>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <utility>

#include "ardia/core/ac_launch_switches.h"
#include "ardia/win/main.h"
#include "ardia/win/start_failure.h"

namespace base {
class CommandLine {
 public:
  static CommandLine* ForCurrentProcess() {
    static CommandLine current;
    return &current;
  }

  bool HasSwitch(std::string_view name) const {
    return switches.contains(std::string(name));
  }

  void AppendSwitch(std::string_view name) { switches.emplace(name); }

  void InitFromArguments(std::initializer_list<std::string_view> args) {
    switches.clear();
    for (auto arg : args) {
      if (arg == "--") {
        break;
      }
      if (arg.starts_with("--")) {
        arg.remove_prefix(2);
        std::string name(arg.substr(0, arg.find('=')));
        for (char& ch : name) {
          if (ch >= 'A' && ch <= 'Z') {
            ch += 'a' - 'A';
          }
        }
        AppendSwitch(name);
      }
    }
  }

 private:
  std::set<std::string> switches;
};
std::wstring UTF8ToWide(const std::string& value) {
  return {value.begin(), value.end()};
}
}

using DWORD = unsigned long;
std::optional<std::wstring> environment;

DWORD GetEnvironmentVariableW(const wchar_t* name, wchar_t* output, DWORD size) {
  assert(std::wstring_view(name) == L"ARDIA_BACKGROUND");
  if (!environment || environment->empty()) {
    return 0;
  }
  if (environment->size() >= size) {
    return environment->size() + 1;
  }
  std::copy(environment->begin(), environment->end(), output);
  output[environment->size()] = L'\0';
  return environment->size();
}

constexpr int MB_OK = 0;
constexpr int MB_ICONERROR = 1;
constexpr int MB_SETFOREGROUND = 2;
constexpr int MB_TASKMODAL = 4;
constexpr int MB_TOPMOST = 8;
constexpr int MB_ICONINFORMATION = 16;

int dialogs = 0;
bool settled = false;
bool settled_when_shown = false;
std::wstring shown;
void MessageBoxW(void*, const wchar_t* text, const wchar_t*, int) {
  ++dialogs;
  shown = text;
  settled_when_shown = settled;
}

namespace base {
template <typename Type>
struct NoDestructor {
  Type value;
  Type& operator*() { return value; }
};
template <typename Run>
Run BindOnce(Run run) { return run; }
std::u16string WideToUTF16(const std::wstring& value) {
  return {value.begin(), value.end()};
}
}

namespace gfx {
using NativeWindow = void*;
using NativeView = void*;
}
namespace ui {
enum class ZOrderLevel { kNormal, kFloatingWindow };
namespace mojom {
enum class ModalType { kNone, kWindow };
enum class DialogButton { kNone, kOk };
}
}
namespace views {
struct MessageBoxView {
  std::u16string text;
};
struct DialogDelegate;
struct Widget {
  enum class ClosedReason { kAcceptButtonClicked };
  struct InitParams {
    enum Ownership { NATIVE_WIDGET_OWNS_WIDGET, CLIENT_OWNS_WIDGET };
  };
  static inline Widget* open = nullptr;
  static inline int active = 0;
  Widget() {
    assert(!open);
    open = this;
  }
  ~Widget() { open = nullptr; }
  void MakeCloseSynchronous(void (*run)(ClosedReason)) { close = run; }
  void SetZOrderLevel(ui::ZOrderLevel wanted) { level = wanted; }
  void Show() { ++active; }
  void ShowInactive() { visible = true; }
  DialogDelegate* delegate = nullptr;
  void (*close)(ClosedReason) = nullptr;
  ui::ZOrderLevel level = ui::ZOrderLevel::kNormal;
  bool visible = false;
};
struct DialogDelegate {
  void SetOwnershipOfNewWidget(Widget::InitParams::Ownership wanted) {
    ownership = wanted;
  }
  void SetTitle(std::u16string value) { title = value; }
  void SetModalType(ui::mojom::ModalType value) { modal = value; }
  void SetButtons(int value) { buttons = value; }
  void SetContentsView(std::unique_ptr<MessageBoxView> view) {
    contents = std::move(view);
  }
  static Widget* CreateDialogWidget(DialogDelegate* delegate, gfx::NativeWindow,
                                    gfx::NativeView) {
    assert(delegate->ownership == Widget::InitParams::CLIENT_OWNS_WIDGET);
    auto* widget = new Widget;
    widget->delegate = delegate;
    return widget;
  }
  Widget::InitParams::Ownership ownership =
      Widget::InitParams::NATIVE_WIDGET_OWNS_WIDGET;
  std::u16string title;
  ui::mojom::ModalType modal = ui::mojom::ModalType::kWindow;
  int buttons = 0;
  std::unique_ptr<MessageBoxView> contents;
};
}

#define LOG(level) std::clog

namespace switches {
constexpr char kMuteAudio[] = "mute-audio";
constexpr char kUseFakeDeviceForMediaStream[] = "use-fake-device-for-media-stream";
}

namespace ardia_win {
namespace webui {
struct Path {
  std::string AsUTF8Unsafe() const { return "test-bundle"; }
};
Path AssetDirectory() { return {}; }
}
void NoteForTest(const std::string&) {}
void MarkStartSettledBeforeQuit() { settled = true; }
void QuitApp() {}
std::wstring LaunchLogPath() { return L"test.log"; }
"""

SCENARIOS = r"""
}

int main() {
  using namespace ardia_win;
  auto* command_line = base::CommandLine::ForCurrentProcess();
  auto exercise = [&](std::initializer_list<std::string_view> args,
                      std::optional<std::wstring> value, bool background) {
    environment = value;
    for (auto normalize : {NormalizeHosted, NormalizeWebUI}) {
      command_line->InitFromArguments(args);
      assert(IsBackgroundLaunch() == background);
      normalize(command_line);
      assert(command_line->HasSwitch(ardiacore::kBackgroundSwitch) == background);
      dialogs = 0;
      shown.clear();
      ShowStartFailureAndQuit(L"failure", L"advice");
      assert(dialogs == (background ? 0 : 1));
      assert((shown.find(L"failure") != std::wstring::npos) == !background);
      assert((shown.find(L"advice") != std::wstring::npos) == !background);
      dialogs = 0;
      settled = false;
      RefuseMissingBundle();
      assert(dialogs == (background ? 0 : 1));
      assert(background || settled_when_shown);
      dialogs = 0;
      ShowRecoveryNotice(L"old session");
      assert(dialogs == 0);
      assert((views::Widget::open != nullptr) == !background);
      OpenRecoveryNotice().reset();
      assert(!views::Widget::open);
    }
  };
  exercise({}, std::nullopt, false);
  exercise({"--background"}, std::nullopt, true);
  exercise({"--ardia-background"}, std::nullopt, true);
  exercise({"--background=0"}, std::nullopt, true);
  exercise({"--BACKGROUND"}, std::nullopt, true);
  exercise({"--", "--background"}, std::nullopt, false);
  exercise({}, L"1", true);
  exercise({}, L"0", false);
  exercise({}, L"", false);
  exercise({}, L"\u96ea", true);
  exercise({"--background"}, L"0", true);

  command_line->InitFromArguments({});
  environment = std::nullopt;
  ShowRecoveryNotice(L"C:\\old session");
  auto* notice = views::Widget::open;
  assert(notice && notice->visible && views::Widget::active == 0);
  assert(notice->level == ui::ZOrderLevel::kFloatingWindow);
  assert(notice->delegate->modal == ui::mojom::ModalType::kNone);
  assert(notice->delegate->buttons ==
         static_cast<int>(ui::mojom::DialogButton::kOk));
  assert(notice->delegate->title == u"Ardia");
  assert(notice->delegate->contents->text ==
         u"Ardia didn't finish starting the last few times, so it opened "
         u"without your last session.\n\nYour bookmarks, history and passwords "
         u"are untouched. The session it set aside is in C:\\old session.");
  notice->close(views::Widget::ClosedReason::kAcceptButtonClicked);
  assert(!views::Widget::open);
}
"""


def function(source, signature):
    start = source.index(signature)
    return source[start:source.index('\n}', start) + 2] + (';' if signature.startswith('struct') else '')


class StartupBackground(unittest.TestCase):
    def test_startup_paths_use_shared_background_policy(self):
        main = (WIN / 'main.cc').read_text()
        webui = (WIN / 'webui/webui_shell.cc').read_text()
        for source, signature in [
            (main, 'void ShowStartFailureAndQuit'),
            (main, 'void ShowRecoveryNotice'),
            (webui, 'void RefuseMissingBundle'),
            (webui, 'void RefuseIncompleteMigration'),
        ]:
            self.assertIn('IsBackgroundLaunch()', function(source, signature))
        for signature in ('void RefuseMissingBundle', 'void RefuseIncompleteMigration'):
            self.assertRegex(function(webui, signature), r'(?s)MarkStartSettledBeforeQuit\(\);.*MessageBoxW')
        self.assertRegex(
            main, r'void PostMainMessageLoopRun\(\) override \{\s*OpenRecoveryNotice\(\)\.reset\(\);')

        windows = (WIN / 'webui/webui_windows.cc').read_text()
        self.assertIn('!ardiacore::BackgroundInstance()', windows)
        for signature in ('void AddLaunchSwitches(', 'void BeforeWebUIChromeMain('):
            startup = function(main, signature)
            self.assertIn('if (IsBackgroundLaunch())', startup)
            self.assertIn('AppendSwitch(ardiacore::kBackgroundSwitch)', startup)

    def test_background_aliases_suppress_startup_dialogs(self):
        compiler = shutil.which('clang++')
        if compiler is None:
            if 'CI' in os.environ:
                self.fail('clang++ is required for the startup dialog fixture in CI')
            self.skipTest('requires clang++')

        main = (WIN / 'main.cc').read_text()
        webui = (WIN / 'webui/webui_shell.cc').read_text()
        policy = '\n'.join(function(main, signature) for signature in (
            'std::wstring Environment(', 'bool Set(', 'bool IsBackgroundLaunch()',
            'void ShowStartFailureAndQuit', 'struct RecoveryNotice {',
            'std::unique_ptr<RecoveryNotice>& OpenRecoveryNotice()',
            'void CloseRecoveryNotice', 'void ShowRecoveryNotice'))
        policy += '\n' + function(webui, 'void RefuseMissingBundle')
        for name, signature in [('Hosted', 'void AddLaunchSwitches('),
                                ('WebUI', 'void BeforeWebUIChromeMain(')]:
            startup = function(main, signature)
            start = startup.index('  if (IsBackgroundLaunch())')
            end = startup.index('\n  }', start) + len('\n  }')
            policy += f'\nvoid Normalize{name}(base::CommandLine* command_line) {{\n'
            policy += startup[start:end] + '\n}\n'

        with tempfile.TemporaryDirectory(prefix='ardia-windows-startup-') as directory:
            cpp = Path(directory) / 'fixture.cc'
            binary = Path(directory) / 'fixture'
            cpp.write_text(FIXTURE + policy + SCENARIOS)
            subprocess.run([compiler, '-std=c++20', '-I', str(ROOT / 'src'),
                            '-I', str(CORE), str(cpp), '-o', str(binary)], check=True)
            subprocess.run([str(binary)], check=True, capture_output=True)
