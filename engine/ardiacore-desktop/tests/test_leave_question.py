import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

from test_shared_ops import DESKTOP, SOURCE, STUB_HEADERS, _sanitizer_flags

REPO = SOURCE.parents[2]
SHARED = ('base/functional/bind.h', 'base/functional/callback.h', 'base/memory/scoped_refptr.h',
          'base/memory/weak_ptr.h', 'base/task/single_thread_task_runner.h', 'base/location.h')

STUBS = {
    'base/values.h': '#pragma once\n',
    'base/time/time.h': r'''
#pragma once
namespace base {
inline double g_now = 100;
struct TimeDelta { double s = 0; };
constexpr TimeDelta Seconds(double s) { return {s}; }
struct TimeTicks {
  double s = 0;
  static TimeTicks Now() { return {g_now}; }
  TimeTicks operator+(TimeDelta d) const { return {s + d.s}; }
  bool operator<(const TimeTicks& other) const { return s < other.s; }
};
}
''',
    'base/timer/timer.h': r'''
#pragma once
#include "base/functional/callback.h"
#include "base/time/time.h"
namespace base {
struct OneShotTimer {
  void Start(int, TimeDelta delay, OnceClosure task) { delay_ = delay.s; task_ = std::move(task); last = this; }
  void Stop() { task_.Reset(); }
  bool Fire() { if (!task_) return false; auto task = std::move(task_); std::move(task).Run(); return true; }
  ~OneShotTimer() { if (last == this) last = nullptr; }
  static inline OneShotTimer* last = nullptr;
  double delay_ = 0;
  OnceClosure task_;
};
}
''',
    'content/public/browser/web_contents.h': r'''
#pragma once
#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>
#include "base/functional/callback.h"
namespace base { struct DictValue {}; enum TerminationStatus { TERMINATION_STATUS_PROCESS_CRASHED }; }
namespace content {
enum class Visibility { HIDDEN, VISIBLE };
enum JavaScriptDialogType { JAVASCRIPT_DIALOG_TYPE_ALERT };
struct RenderFrameHost;
struct WebContents;
struct NavigationHandle {
  bool main = true, committed = true, same = false;
  bool IsInPrimaryMainFrame() const { return main; }
  bool HasCommitted() const { return committed; }
  bool IsSameDocument() const { return same; }
};
struct WeakDocumentPtr {
  std::shared_ptr<bool> alive;
  RenderFrameHost* frame = nullptr;
  RenderFrameHost* AsRenderFrameHostIfValid() const { return alive && *alive ? frame : nullptr; }
};
struct RenderFrameHost {
  std::shared_ptr<bool> alive = std::make_shared<bool>(true);
  WeakDocumentPtr GetWeakDocumentPtr() { return {alive, this}; }
};
struct JavaScriptDialogManager {
  using DialogClosedCallback = base::OnceCallback<void(bool, const std::u16string&)>;
  virtual ~JavaScriptDialogManager() = default;
  virtual void RunJavaScriptDialog(WebContents*, RenderFrameHost*, JavaScriptDialogType, const std::u16string&,
                                   const std::u16string&, DialogClosedCallback, bool*) = 0;
  virtual void RunBeforeUnloadDialog(WebContents*, RenderFrameHost*, bool, DialogClosedCallback) = 0;
  virtual bool HandleJavaScriptDialog(WebContents*, bool, const std::u16string*) { return false; }
  virtual void CancelDialogs(WebContents*, bool) = 0;
};
struct WebContentsObserver {
  explicit WebContentsObserver(WebContents* contents) : contents_(contents) {}
  virtual ~WebContentsObserver() = default;
  virtual void BeforeUnloadFired(bool) {}
  virtual void DidFinishNavigation(NavigationHandle*) {}
  virtual void OnVisibilityChanged(Visibility) {}
  virtual void PrimaryMainFrameRenderProcessGone(base::TerminationStatus) {}
  WebContents* web_contents() const { return contents_; }
  WebContents* contents_;
};
struct WebContents {
  bool wants_to_ask = true;
  Visibility visibility = Visibility::VISIBLE;
  std::vector<bool> dispatched;
  bool NeedToFireBeforeUnload() const { return wants_to_ask; }
  void DispatchBeforeUnload(bool auto_cancel) { dispatched.push_back(auto_cancel); }
  Visibility GetVisibility() const { return visibility; }
};
template <typename T>
struct WebContentsUserData {
  explicit WebContentsUserData(WebContents&) {}
  static std::map<WebContents*, std::unique_ptr<T>>& All() { static std::map<WebContents*, std::unique_ptr<T>> all; return all; }
  static T* FromWebContents(WebContents* contents) { auto it = All().find(contents); return it == All().end() ? nullptr : it->second.get(); }
  static T* GetOrCreateForWebContents(WebContents* contents) {
    auto& slot = All()[contents];
    if (!slot) slot.reset(new T(contents));
    return slot.get();
  }
};
}
#define WEB_CONTENTS_USER_DATA_KEY_DECL() static const int kUserDataKey
#define WEB_CONTENTS_USER_DATA_KEY_IMPL(type) const int type::kUserDataKey = 0
''',
    'chrome/browser/lifetime/browser_shutdown.h': r'''
#pragma once
namespace browser_shutdown { inline bool g_quitting = false; inline bool IsTryingToQuit() { return g_quitting; } }
''',
    'chrome/browser/ui/browser.h': '#pragma once\nstruct Browser { bool closing = false; };\n',
    'chrome/browser/ui/unload_controller.h': r'''
#pragma once
#include "chrome/browser/ui/browser.h"
struct UnloadController {
  bool closing;
  bool is_attempting_to_close_browser() const { return closing; }
  static UnloadController* From(Browser* browser) { static UnloadController one; one.closing = browser->closing; return &one; }
};
''',
    'components/javascript_dialogs/tab_modal_dialog_manager.h': r'''
#pragma once
#include "content/public/browser/web_contents.h"
namespace javascript_dialogs {
struct TabModalDialogManager : content::JavaScriptDialogManager {
  static TabModalDialogManager* FromWebContents(content::WebContents*) { static TabModalDialogManager one; return &one; }
  void RunJavaScriptDialog(content::WebContents*, content::RenderFrameHost*, content::JavaScriptDialogType,
                           const std::u16string&, const std::u16string&, DialogClosedCallback, bool*) override {}
  void RunBeforeUnloadDialog(content::WebContents*, content::RenderFrameHost*, bool, DialogClosedCallback callback) override {
    ++shown; open = std::move(callback);
  }
  void CancelDialogs(content::WebContents*, bool) override { ++cancelled; }
  int shown = 0, cancelled = 0;
  DialogClosedCallback open;
};
}
''',
    'ardia/desktop/ac_desktop_host_core.h': r'''
#pragma once
#include "chrome/browser/ui/browser.h"
#include "content/public/browser/web_contents.h"
namespace ardia::desktop {
struct DesktopHostCore { static inline Browser browser; static Browser* BrowserOf(content::WebContents*) { return &browser; } };
}
''',
    'ardia/desktop/ac_desktop_tab_observer.h': r'''
#pragma once
#include <string>
#include <string_view>
#include <vector>
#include "content/public/browser/web_contents.h"
namespace ardia::desktop {
struct DesktopTabObserver {
  static inline bool closing = false;
  static inline std::vector<std::string> sent;
  static DesktopTabObserver* FromWebContents(content::WebContents*) { static DesktopTabObserver one; return &one; }
  bool closing_after_unload() const { return closing; }
  void Send(std::string_view name, base::DictValue) { sent.emplace_back(name); }
};
}
''',
}
for name in ('javascript_dialog_manager', 'weak_document_ptr', 'web_contents_observer', 'web_contents_user_data',
             'navigation_handle', 'render_frame_host'):
    STUBS[f'content/public/browser/{name}.h'] = '#include "content/public/browser/web_contents.h"\n'

MAIN = r'''
#undef NDEBUG
#include <cassert>
#include <optional>
#include "ardia/desktop/ac_desktop_host_core.h"
#include "ardia/desktop/ac_desktop_leave_question.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/task/single_thread_task_runner.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "components/javascript_dialogs/tab_modal_dialog_manager.h"

content::JavaScriptDialogManager* (*g_ardia_leave_dialog_manager)(content::WebContents*) = nullptr;
bool (*g_ardia_leave_only_answered)(content::WebContents*) = nullptr;
bool (*g_ardia_leave_holds_close)(content::WebContents*) = nullptr;

using namespace ardia::desktop;
using Question = DesktopLeaveQuestion;
using Dialogs = javascript_dialogs::TabModalDialogManager;

struct Page {
  content::WebContents contents;
  content::RenderFrameHost frame;
  std::optional<bool> answer;
  ~Page() { Question::All().erase(&contents); base::SingleThreadTaskRunner::GetCurrentDefault()->RunAll(); }
  void Ask() { Question::Ask(&contents, [this](bool leave) { assert(!answer); answer = leave; }); }
  Question* question() { return Question::FromWebContents(&contents); }
  bool ShowsDialog() {
    auto* manager = g_ardia_leave_dialog_manager(&contents);
    assert(manager);
    const int before = Dialogs::FromWebContents(&contents)->shown;
    manager->RunBeforeUnloadDialog(&contents, &frame, false, [this](bool leave, const std::u16string&) {
      dialog = leave;
      if (question()) question()->BeforeUnloadFired(leave);
    });
    return Dialogs::FromWebContents(&contents)->shown == before + 1;
  }
  bool KeptOpen(bool proceed) {
    question()->BeforeUnloadFired(proceed);
    return g_ardia_leave_only_answered(&contents);
  }
  std::optional<bool> dialog;
};

void Settle() { base::SingleThreadTaskRunner::GetCurrentDefault()->RunAll(); }

void CancelKeepsThePageAndAsksAgain() {
  Page page;
  assert(Question::PageWantsToAsk(&page.contents));
  page.Ask();
  assert(page.contents.dispatched == std::vector<bool>{false});
  assert(page.ShowsDialog());
  assert(!page.answer);
  assert(page.KeptOpen(false));
  Settle();
  assert(page.answer == false);
  assert(!Question::TakeApproval(&page.contents));
  assert(!g_ardia_leave_dialog_manager(&page.contents));
  page.answer.reset();
  page.Ask();
  assert(page.contents.dispatched.size() == 2);
}

void LeaveClosesWithoutASecondQuestion() {
  Page page;
  page.Ask();
  assert(page.KeptOpen(true));
  assert(!g_ardia_leave_only_answered(&page.contents));
  Settle();
  assert(page.answer == true);
  assert(Question::TakeApproval(&page.contents));
  assert(!Question::TakeApproval(&page.contents));
}

void AnOldApprovalNoLongerCounts() {
  Page page;
  page.Ask();
  page.KeptOpen(true);
  Settle();
  base::g_now += 6;
  assert(!Question::TakeApproval(&page.contents));
}

void APageThatDoesNotWantToAskClosesAtOnce() {
  Page page;
  page.contents.wants_to_ask = false;
  assert(!Question::PageWantsToAsk(&page.contents));
  page.Ask();
  assert(page.answer == true && page.contents.dispatched.empty());
}

void OnlyOneQuestionPerPage() {
  Page page;
  page.Ask();
  std::optional<bool> second;
  Question::Ask(&page.contents, [&](bool leave) { second = leave; });
  assert(second == false && !page.answer && page.contents.dispatched.size() == 1);
}

void AWindowThatClosesOrAQuitAsksByItself() {
  Page page;
  DesktopHostCore::browser.closing = true;
  page.Ask();
  assert(page.answer == false && page.contents.dispatched.empty());
  DesktopHostCore::browser.closing = false;
  page.answer.reset();
  browser_shutdown::g_quitting = true;
  page.Ask();
  assert(page.answer == false && page.contents.dispatched.empty());
  browser_shutdown::g_quitting = false;
}

void ANewPageForgetsTheQuestion() {
  Page page;
  page.Ask();
  bool closed = false;
  Question::CloseWhenAnswered(&page.contents, [&] { closed = true; });
  page.KeptOpen(true);
  content::NavigationHandle moved;
  moved.same = true;
  page.question()->DidFinishNavigation(&moved);
  moved.same = false;
  page.question()->DidFinishNavigation(&moved);
  Settle();
  assert(page.answer == false && !closed);
  assert(!Question::TakeApproval(&page.contents));
}

void ACloseDuringTheQuestionWaitsForTheAnswer() {
  for (bool leave : {false, true}) {
    Page page;
    page.Ask();
    assert(Question::Asking(&page.contents));
    bool closed = false;
    Question::CloseWhenAnswered(&page.contents, [&] { assert(page.answer == true); closed = true; });
    page.KeptOpen(leave);
    assert(!closed);
    Settle();
    assert(closed == leave && page.answer == leave);
  }
}

void AShownPageSaysThatItsQuestionIsShowing() {
  Page page;
  DesktopTabObserver::sent.clear();
  page.Ask();
  page.ShowsDialog();
  assert(DesktopTabObserver::sent == std::vector<std::string>{"asksToLeave"});
}

void AHiddenPageComesForwardBeforeItsQuestion() {
  Page page;
  page.contents.visibility = content::Visibility::HIDDEN;
  DesktopTabObserver::sent.clear();
  page.Ask();
  assert(DesktopTabObserver::sent.empty());
  assert(!page.ShowsDialog());
  assert(DesktopTabObserver::sent == std::vector<std::string>{"asksToLeave"});
  const int before = Dialogs::FromWebContents(&page.contents)->shown;
  page.contents.visibility = content::Visibility::VISIBLE;
  page.question()->OnVisibilityChanged(content::Visibility::VISIBLE);
  assert(base::OneShotTimer::last->delay_ == 0 && base::OneShotTimer::last->Fire());
  assert(Dialogs::FromWebContents(&page.contents)->shown == before + 1);
  assert(!base::OneShotTimer::last->Fire());
}

void APageThatNeverShowsStillAsks() {
  Page page;
  page.contents.visibility = content::Visibility::HIDDEN;
  page.Ask();
  assert(!page.ShowsDialog());
  const int before = Dialogs::FromWebContents(&page.contents)->shown;
  assert(base::OneShotTimer::last->delay_ == 1 && base::OneShotTimer::last->Fire());
  assert(Dialogs::FromWebContents(&page.contents)->shown == before + 1);
}

void AWaitingQuestionEndsWithItsPage() {
  Page cancelled;
  cancelled.contents.visibility = content::Visibility::HIDDEN;
  cancelled.Ask();
  cancelled.ShowsDialog();
  g_ardia_leave_dialog_manager(&cancelled.contents)->CancelDialogs(&cancelled.contents, false);
  assert(cancelled.dialog == false && !base::OneShotTimer::last->Fire());

  Page gone;
  gone.contents.visibility = content::Visibility::HIDDEN;
  gone.Ask();
  gone.ShowsDialog();
  *gone.frame.alive = false;
  const int before = Dialogs::FromWebContents(&gone.contents)->shown;
  assert(base::OneShotTimer::last->Fire());
  assert(gone.dialog == false && Dialogs::FromWebContents(&gone.contents)->shown == before);
}

void AQuestionWhoseFrameIsGoneNeverStaysOpen() {
  Page page;
  page.contents.visibility = content::Visibility::HIDDEN;
  page.Ask();
  g_ardia_leave_dialog_manager(&page.contents)
      ->RunBeforeUnloadDialog(&page.contents, &page.frame, false, [](bool, const std::u16string&) {});
  *page.frame.alive = false;
  assert(base::OneShotTimer::last->Fire());
  Settle();
  assert(!page.answer && Question::Asking(&page.contents));
  assert(base::OneShotTimer::last->delay_ == 1 && base::OneShotTimer::last->Fire());
  Settle();
  assert(page.answer == true && !Question::Asking(&page.contents));

  Page answered;
  answered.contents.visibility = content::Visibility::HIDDEN;
  answered.Ask();
  answered.ShowsDialog();
  *answered.frame.alive = false;
  assert(base::OneShotTimer::last->Fire());
  Settle();
  assert(answered.answer == false);
  answered.answer.reset();
  answered.Ask();
  assert(!base::OneShotTimer::last->Fire());
  Settle();
  assert(!answered.answer && Question::Asking(&answered.contents));
}

void ACrashedOrDestroyedPageCanClose() {
  Page crashed;
  crashed.Ask();
  crashed.question()->PrimaryMainFrameRenderProcessGone(base::TERMINATION_STATUS_PROCESS_CRASHED);
  Settle();
  assert(crashed.answer == true);

  Page crashed_while_waiting;
  crashed_while_waiting.contents.visibility = content::Visibility::HIDDEN;
  crashed_while_waiting.Ask();
  crashed_while_waiting.ShowsDialog();
  crashed_while_waiting.question()->PrimaryMainFrameRenderProcessGone(base::TERMINATION_STATUS_PROCESS_CRASHED);
  assert(crashed_while_waiting.dialog == false);
  Settle();
  assert(crashed_while_waiting.answer == true);

  Page destroyed;
  destroyed.contents.visibility = content::Visibility::HIDDEN;
  destroyed.Ask();
  destroyed.ShowsDialog();
  Question::All().erase(&destroyed.contents);
  Settle();
  assert(destroyed.answer == true);
}

void APageCannotCloseItselfUnderItsQuestion() {
  Page page;
  assert(!g_ardia_leave_holds_close(&page.contents));
  page.Ask();
  assert(g_ardia_leave_holds_close(&page.contents));
  DesktopHostCore::browser.closing = true;
  assert(!g_ardia_leave_holds_close(&page.contents));
  DesktopHostCore::browser.closing = false;
  page.KeptOpen(true);
  assert(!g_ardia_leave_holds_close(&page.contents));
}

void AnotherCloseStillRunsAsBefore() {
  Page page;
  page.Ask();
  DesktopTabObserver::closing = true;
  assert(!page.KeptOpen(true));
  DesktopTabObserver::closing = false;

  Page untouched;
  assert(!g_ardia_leave_only_answered(&untouched.contents));
  assert(!g_ardia_leave_dialog_manager(&untouched.contents));
}

int main() {
  InstallDesktopLeaveQuestion();
  CancelKeepsThePageAndAsksAgain();
  LeaveClosesWithoutASecondQuestion();
  AnOldApprovalNoLongerCounts();
  APageThatDoesNotWantToAskClosesAtOnce();
  OnlyOneQuestionPerPage();
  AWindowThatClosesOrAQuitAsksByItself();
  ANewPageForgetsTheQuestion();
  ACloseDuringTheQuestionWaitsForTheAnswer();
  AShownPageSaysThatItsQuestionIsShowing();
  AHiddenPageComesForwardBeforeItsQuestion();
  APageThatNeverShowsStillAsks();
  AWaitingQuestionEndsWithItsPage();
  AQuestionWhoseFrameIsGoneNeverStaysOpen();
  ACrashedOrDestroyedPageCanClose();
  APageCannotCloseItselfUnderItsQuestion();
  AnotherCloseStillRunsAsBefore();
  return 0;
}
'''


class LeaveQuestionTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which(os.environ.get('CXX', 'c++')), 'no C++ compiler')
    def test_the_question_against_stubs(self):
        compiler = os.environ.get('CXX', 'c++')
        with tempfile.TemporaryDirectory(prefix='ardia-leave-question-') as scratch:
            stubs = pathlib.Path(scratch, 'stubs')
            for rel, content in {**{name: STUB_HEADERS[name] for name in SHARED}, **STUBS}.items():
                path = stubs / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content)
            main_cc = pathlib.Path(scratch, 'main.cc')
            main_cc.write_text(MAIN)
            binary = pathlib.Path(scratch, 'leave_question_test')
            built = subprocess.run(
                [compiler, '-std=c++20', *_sanitizer_flags(compiler, scratch), '-Wall', '-Wextra', '-Werror',
                 '-Wno-unused-parameter', '-Wno-mismatched-tags', '-Wno-unused-const-variable', '-I', str(stubs), '-I', str(SOURCE),
                 str(DESKTOP / 'ac_desktop_leave_question.cc'), str(main_cc), '-o', str(binary)],
                capture_output=True, text=True, timeout=180)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=60)
            self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)

    def test_both_systems_install_it_and_share_one_patch(self):
        for host in ('engine/ardiacore-linux/src/ardia/linux/ac_linux_host.cc',
                     'scripts/windows/engine/src/ardia/win/main.cc'):
            self.assertIn('ardia::desktop::InstallDesktopLeaveQuestion();', (REPO / host).read_text(), host)
        series = (REPO / 'engine/patches/series').read_text()
        self.assertRegex(series, re.compile(r'^chromium chromium-desktop-leave-question\.patch linux,win$', re.M))
        patch = (REPO / 'engine/patches/chromium-desktop-leave-question.patch').read_text()
        for hook in ('g_ardia_leave_dialog_manager', 'g_ardia_leave_only_answered', 'g_ardia_leave_holds_close'):
            self.assertIn(hook, patch)


if __name__ == '__main__':
    unittest.main()
