import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

WIN = pathlib.Path(__file__).resolve().parents[1] / 'src/ardia/win'

STUBS = {
    'ui/base/ime/input_method.h': r'''
#pragma once
namespace ui {
struct TextInputClient {};
struct InputMethod {
  TextInputClient* client = nullptr;
  int handed_over = 0;
  TextInputClient* GetTextInputClient() const { return client; }
  void SetFocusedTextInputClient(TextInputClient* next) { client = next; ++handed_over; }
};
}
''',
    'ui/aura/window_tree_host.h': r'''
#pragma once
#include "ui/base/ime/input_method.h"
namespace aura {
struct WindowTreeHost {
  ui::InputMethod* typing = nullptr;
  ui::InputMethod* GetInputMethod() { return typing; }
};
}
''',
    'ui/aura/window.h': r'''
#pragma once
#include "ui/aura/window_tree_host.h"
namespace aura {
struct Window {
  WindowTreeHost* host = nullptr;
  void* widget = nullptr;
  WindowTreeHost* GetHost() { return host; }
};
}
''',
    'content/public/browser/render_process_host.h': r'''
#pragma once
namespace content {
struct RenderProcessHost {
  bool blocked = false;
  bool IsBlocked() const { return blocked; }
};
}
''',
    'content/public/browser/render_widget_host.h': r'''
#pragma once
#include "content/public/browser/render_process_host.h"
namespace content {
struct RenderWidgetHost {
  RenderProcessHost process;
  int told = 0;
  RenderProcessHost* GetProcess() { return &process; }
  void Focus() { ++told; }
};
}
''',
    'content/public/browser/render_widget_host_view.h': r'''
#pragma once
#include "content/public/browser/render_widget_host.h"
#include "ui/aura/window.h"
namespace content {
struct RenderWidgetHostView {
  RenderWidgetHost page;
  aura::Window window;
  ui::TextInputClient text;
  bool focused = false;
  bool HasFocus() const { return focused; }
  RenderWidgetHost* GetRenderWidgetHost() { return &page; }
  aura::Window* GetNativeView() { return &window; }
  ui::TextInputClient* GetTextInputClient() { return &text; }
};
}
''',
    'content/public/browser/web_contents.h': r'''
#pragma once
#include "content/public/browser/render_widget_host_view.h"
namespace content {
class WebContents {
 public:
  RenderWidgetHostView* view = nullptr;
  int asked = 0;
  bool asked_first = false;
  void (*moved)(WebContents*) = nullptr;
  RenderWidgetHostView* GetRenderWidgetHostView() { return view; }
  void Focus() {
    ++asked;
    asked_first = view->page.told == 0;
    if (!view->focused) {
      view->focused = true;
      view->page.Focus();
      view->window.host->typing->SetFocusedTextInputClient(&view->text);
      moved(this);
    }
  }
};
}
''',
    'components/javascript_dialogs/app_modal_dialog_queue.h': r'''
#pragma once
namespace javascript_dialogs {
struct AppModalDialogQueue {
  bool open = false;
  bool HasActiveDialog() const { return open; }
  static AppModalDialogQueue* GetInstance() { static AppModalDialogQueue queue; return &queue; }
};
}
''',
    'ui/views/focus/focus_manager.h': r'''
#pragma once
namespace views {
struct View {};
struct FocusManager {
  View* focused = nullptr;
  View* GetFocusedView() { return focused; }
};
}
''',
    'ui/views/widget/widget.h': r'''
#pragma once
#include "ui/aura/window.h"
#include "ui/views/focus/focus_manager.h"
namespace views {
struct Widget {
  FocusManager focus;
  FocusManager* GetFocusManager() { return &focus; }
  static Widget* GetTopLevelWidgetForNativeView(aura::Window* window) { return static_cast<Widget*>(window->widget); }
};
}
''',
    'components/web_modal/web_contents_modal_dialog_manager.h': r'''
#pragma once
#include "content/public/browser/web_contents.h"
namespace web_modal {
struct WebContentsModalDialogManager {
  bool open = false;
  bool IsDialogActive() const { return open; }
  static WebContentsModalDialogManager* FromWebContents(content::WebContents*) { return over_the_tab; }
  static inline WebContentsModalDialogManager* over_the_tab = nullptr;
};
}
''',
}

CASES = r'''
#include "ardia/win/page_keyboard.h"

#include <iostream>

#include "components/javascript_dialogs/app_modal_dialog_queue.h"
#include "components/web_modal/web_contents_modal_dialog_manager.h"
#include "content/public/browser/web_contents.h"
#include "ui/views/widget/widget.h"

views::View page_view;

struct Tab {
  views::Widget widget;
  ui::InputMethod typing;
  aura::WindowTreeHost host;
  content::RenderWidgetHostView view;
  content::WebContents contents;
  Tab() { host.typing = &typing; contents.view = &view; view.window.host = &host; view.window.widget = &widget; view.focused = true;
    contents.moved = [](content::WebContents* page) { static_cast<views::Widget*>(page->view->window.widget)->focus.focused = &page_view; }; }
  void Check() { ardia_win::GivePageFocusNothingHas(&contents); ardia_win::TellPageItHasTheKeyboard(&contents); }
  int Told() { return view.page.told; }
};

int failures = 0;
void Expect(bool ok, const char* what) {
  if (!ok) { ++failures; std::cout << "FAILED " << what << "\n"; }
}

int main() {
  using ardia_win::TellPageItHasTheKeyboard;
  {
    Tab missed;
    Expect(TellPageItHasTheKeyboard(&missed.contents), "a page that missed the message is told");
    Expect(missed.Told() == 1 && missed.typing.client == &missed.view.text, "it gets the focus and the typing");
    Expect(!TellPageItHasTheKeyboard(&missed.contents), "it isn't told twice");
    Expect(missed.Told() == 1 && missed.typing.handed_over == 1, "a second check sends nothing");
  }
  {
    Tab well;
    well.typing.client = &well.view.text;
    Expect(!TellPageItHasTheKeyboard(&well.contents) && well.Told() == 0 && well.typing.handed_over == 0, "a page that knows hears nothing");
  }
  {
    Tab other;
    ui::TextInputClient devtools;
    other.typing.client = &devtools;
    Expect(!TellPageItHasTheKeyboard(&other.contents) && other.Told() == 0 && other.typing.client == &devtools, "typing that belongs to another view stays there");
  }
  {
    Tab elsewhere;
    elsewhere.view.focused = false;
    Expect(!TellPageItHasTheKeyboard(&elsewhere.contents) && elsewhere.Told() == 0 && !elsewhere.typing.client, "a page without the focus doesn't get it");
  }
  {
    Tab asking;
    asking.view.page.process.blocked = true;
    Expect(!TellPageItHasTheKeyboard(&asking.contents) && asking.Told() == 0, "nothing happens while the question is open");
    asking.view.page.process.blocked = false;
    Expect(TellPageItHasTheKeyboard(&asking.contents) && asking.Told() == 1, "it's told after the answer");
  }
  {
    Tab covered;
    web_modal::WebContentsModalDialogManager login{true};
    web_modal::WebContentsModalDialogManager::over_the_tab = &login;
    Expect(!TellPageItHasTheKeyboard(&covered.contents) && covered.Told() == 0 && !covered.typing.client, "nothing happens under a login window");
    login.open = false;
    Expect(TellPageItHasTheKeyboard(&covered.contents) && covered.Told() == 1, "a manager without an open window changes nothing");
    web_modal::WebContentsModalDialogManager::over_the_tab = nullptr;
  }
  {
    Tab closed;
    closed.view.window.host = nullptr;
    Expect(!TellPageItHasTheKeyboard(&closed.contents) && closed.Told() == 0, "a page without a window is left alone");
    content::WebContents empty;
    Expect(!TellPageItHasTheKeyboard(&empty) && !TellPageItHasTheKeyboard(nullptr), "no page, nothing to tell");
  }
  using ardia_win::GivePageFocusNothingHas;
  {
    Tab lost;
    lost.view.focused = false;
    lost.Check();
    Expect(lost.contents.asked == 1 && lost.view.focused && lost.widget.focus.focused == &page_view, "a page gets the focus that nothing in its window has");
    Expect(lost.Told() == 1 && lost.typing.client == &lost.view.text && lost.typing.handed_over == 1, "it hears of it once");
    lost.Check();
    Expect(lost.contents.asked == 1 && lost.Told() == 1, "a second check does nothing more");
  }
  {
    Tab first;
    first.Check();
    Expect(first.contents.asked == 1 && first.contents.asked_first && first.Told() == 1 && first.typing.client == &first.view.text, "a page that has the focus but missed the message is told once, after the focus was asked for");
  }
  {
    Tab busy;
    views::View devtools;
    busy.view.focused = false;
    busy.widget.focus.focused = &devtools;
    busy.Check();
    Expect(busy.contents.asked == 0 && busy.Told() == 0 && busy.widget.focus.focused == &devtools, "another view that has the focus keeps it");
  }
  {
    Tab asking;
    asking.view.focused = false;
    javascript_dialogs::AppModalDialogQueue::GetInstance()->open = true;
    Expect(!GivePageFocusNothingHas(&asking.contents) && asking.contents.asked == 0, "an open question keeps the focus");
    javascript_dialogs::AppModalDialogQueue::GetInstance()->open = false;
    asking.view.page.process.blocked = true;
    Expect(!GivePageFocusNothingHas(&asking.contents) && asking.contents.asked == 0, "a page that waits for an answer gets no focus");
    asking.view.page.process.blocked = false;
    Expect(GivePageFocusNothingHas(&asking.contents) && asking.contents.asked == 1, "it gets it after the answer");
  }
  {
    Tab covered;
    covered.view.focused = false;
    web_modal::WebContentsModalDialogManager login{true};
    web_modal::WebContentsModalDialogManager::over_the_tab = &login;
    Expect(!GivePageFocusNothingHas(&covered.contents) && covered.contents.asked == 0, "a login window keeps the focus");
    web_modal::WebContentsModalDialogManager::over_the_tab = nullptr;
  }
  {
    Tab closed;
    closed.view.window.widget = nullptr;
    content::WebContents empty;
    Expect(!GivePageFocusNothingHas(&closed.contents) && !GivePageFocusNothingHas(&empty) && !GivePageFocusNothingHas(nullptr), "no window or no page, no focus to give");
  }
  return failures;
}
'''


class PageKeyboardTest(unittest.TestCase):
    def test_only_a_page_that_missed_the_message_is_told(self):
        compiler = os.environ.get('CXX') or shutil.which('clang++') or shutil.which('g++')
        if not compiler:
            self.skipTest('needs a C++ compiler')
        with tempfile.TemporaryDirectory() as folder:
            root = pathlib.Path(folder)
            for name, text in STUBS.items():
                file = root / name
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text(text)
            (root / 'ardia').mkdir()
            (root / 'ardia/win').symlink_to(WIN)
            (root / 'cases.cc').write_text(CASES)
            subprocess.run([compiler, '-std=c++20', '-Wall', '-Werror', '-I', folder, str(root / 'cases.cc'),
                            str(WIN / 'page_keyboard.cc'), '-o', str(root / 'cases')], check=True)
            ran = subprocess.run([str(root / 'cases')], capture_output=True, text=True)
            self.assertEqual((ran.returncode, ran.stdout), (0, ''))

    def test_the_check_runs_when_windows_gives_the_page_window_the_keyboard(self):
        host = (WIN / 'host.cc').read_text()
        procedure = host[host.index('LRESULT CALLBACK PageProcedure('):]
        procedure = procedure[:procedure.index('\n}\n')]
        self.assertRegex(procedure, r'message == WM_SETFOCUS\) \{\s+Host::Get\(\)->PageWindowFocused\(window\);')
        check = host[host.index('void Host::CheckPageKeyboard('):]
        check = check[:check.index('\n}\n')]
        steps = ['::GetFocus() != window', 'GivePageFocusNothingHas(', 'TellPageItHasTheKeyboard(']
        self.assertEqual(steps, sorted(steps, key=check.index))
        self.assertEqual(len(re.findall(r'GivePageFocusNothingHas\(', host)), 1)
        self.assertEqual(len(re.findall(r'TellPageItHasTheKeyboard\(', host)), 1)


if __name__ == '__main__':
    unittest.main()
