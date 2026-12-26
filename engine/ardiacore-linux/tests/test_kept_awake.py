import pathlib
import re
import tempfile
import unittest

from support import DESKTOP, LINUX, ROOT, VALUES, compile_and_run
from test_tab_sleep import STUBS

WINDOWS = ROOT.parent.parent / 'scripts/windows/engine/src'

PAGE = {
    'base/functional/function_ref.h': r'''
#pragma once
#include <functional>
namespace base { template <typename T> using FunctionRef = const std::function<T>&; }
''',
    'content/public/browser/navigation_entry.h': r'''
#pragma once
namespace content { class NavigationEntry { public: bool post = false; bool GetHasPostData() const { return post; } }; }
''',
    'content/public/browser/navigation_controller.h': r'''
#pragma once
#include "content/public/browser/navigation_entry.h"
namespace content {
class NavigationController {
 public:
  NavigationEntry* entry = nullptr;
  NavigationEntry* GetLastCommittedEntry() { return entry; }
};
}
''',
    'content/public/browser/render_frame_host.h': r'''
#pragma once
#include <vector>
namespace content {
class RenderFrameHost {
 public:
  bool live_connection = false;
  std::vector<RenderFrameHost*> children;
  template <typename T> void ForEachRenderFrameHost(T visit) {
    visit(this);
    for (RenderFrameHost* child : children) child->ForEachRenderFrameHost(visit);
  }
};
}
''',
    'content/public/browser/ardia_live_connection.h': r'''
#pragma once
#include "content/public/browser/render_frame_host.h"
namespace content { inline bool ArdiaFrameHasLiveConnection(RenderFrameHost* frame) { return frame->live_connection; } }
''',
    'components/download/public/common/download_item.h': r'''
#pragma once
namespace content { class WebContents; }
namespace download {
class DownloadItem {
 public:
  enum DownloadState { IN_PROGRESS, COMPLETE };
  DownloadState state = COMPLETE;
  content::WebContents* contents = nullptr;
  DownloadState GetState() const { return state; }
};
}
''',
    'content/public/browser/download_manager.h': r'''
#pragma once
#include <vector>
#include "components/download/public/common/download_item.h"
namespace content {
class DownloadManager {
 public:
  using DownloadVector = std::vector<download::DownloadItem*>;
  DownloadVector items;
  void GetAllDownloads(DownloadVector* all) { *all = items; }
};
}
''',
    'content/public/browser/download_item_utils.h': r'''
#pragma once
#include "components/download/public/common/download_item.h"
namespace content::DownloadItemUtils {
inline WebContents* GetOriginalWebContents(const download::DownloadItem* item) { return item->contents; }
}
''',
    'content/public/browser/browser_context.h': r'''
#pragma once
#include "content/public/browser/download_manager.h"
namespace content {
class BrowserContext {
 public:
  DownloadManager* manager = nullptr;
  DownloadManager* GetDownloadManager() { return manager; }
};
}
''',
    'content/public/browser/web_contents.h': r'''
#pragma once
#include "content/public/browser/browser_context.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/render_frame_host.h"
namespace content {
class WebContents {
 public:
  bool discarded = false;
  bool before_unload = false;
  RenderFrameHost* main = nullptr;
  BrowserContext* context = nullptr;
  NavigationController controller;
  bool WasDiscarded() const { return discarded; }
  bool NeedToFireBeforeUnload() { return before_unload; }
  RenderFrameHost* GetPrimaryMainFrame() { return main; }
  BrowserContext* GetBrowserContext() { return context; }
  NavigationController& GetController() { return controller; }
};
}
''',
    'components/performance_manager/public/graph/frame_node.h': r'''
#pragma once
#include <vector>
namespace performance_manager {
class FrameNode {
 public:
  bool used = false;
  bool web_lock = false;
  bool indexed_db_lock = false;
  std::vector<const FrameNode*> children;
  bool HadUserActivation() const { return used; }
  bool IsHoldingWebLock() const { return web_lock; }
  bool IsHoldingBlockingIndexedDBLock() const { return indexed_db_lock; }
  const std::vector<const FrameNode*>& GetChildFrameNodes() const { return children; }
};
}
''',
    'components/performance_manager/public/graph/page_node.h': r'''
#pragma once
#include <vector>
#include "components/performance_manager/public/graph/frame_node.h"
#include "components/performance_manager/public/graph/graph.h"
namespace performance_manager {
class PageNode {
 public:
  Graph* graph = nullptr;
  bool uses_web_rtc = false;
  std::vector<const FrameNode*> mains;
  Graph* GetGraph() const { return graph; }
  bool UsesWebRTC() const { return uses_web_rtc; }
  const std::vector<const FrameNode*>& GetMainFrameNodes() const { return mains; }
};
}
''',
}

ELIGIBILITY = 'chrome/browser/performance_manager/policies/discard_eligibility_policy.h'
ANSWER = '    if (cannot_discard_reasons) *cannot_discard_reasons = reasons;\n'
OWN_REASONS_FIRST = '''    if (g_ardia_keeps_page && discard_reason != DiscardReason::EXTERNAL && g_ardia_keeps_page(page_node)) {
      if (cannot_discard_reasons) *cannot_discard_reasons = {CannotDiscardReason::kOptedOut};
      return CanDiscardResult::kProtected;
    }
'''
AUTO_RESET = r'''
#pragma once
#include <utility>
namespace base {
template <typename T>
class AutoReset {
 public:
  template <typename U>
  AutoReset(T* variable, U&& value)
      : variable_(variable), before_(std::exchange(*variable, std::forward<U>(value))) {}
  AutoReset(const AutoReset&) = delete;
  ~AutoReset() { *variable_ = before_; }

 private:
  T* variable_;
  T before_;
};
}
'''


class KeptAwakeTests(unittest.TestCase):
    def test_each_reason_keeps_a_tab_awake_through_both_ways_the_app_asks(self):
        with tempfile.TemporaryDirectory(prefix='ardia-kept-awake-') as directory:
            include = pathlib.Path(directory) / 'include'
            for path, text in {'base/values.h': VALUES, **STUBS, **PAGE}.items():
                (include / path).parent.mkdir(parents=True, exist_ok=True)
                (include / path).write_text(text)
            output = compile_and_run(self, 'kept-awake', [
                LINUX / 'ac_linux_kept_awake.cc',
                LINUX / 'ac_linux_tab_sleep.cc',
                DESKTOP / 'ac_desktop_page_in_use.cc',
                DESKTOP / 'ac_desktop_sleep_core.cc',
                ROOT / 'tests/fixtures/kept_awake_scenarios.cc',
            ], extra_includes=[include])
        self.assertIn('kept awake scenarios passed', output)

    def test_windows_reports_typed_text_beside_its_own_reasons(self):
        stub = STUBS[ELIGIBILITY]
        self.assertEqual(stub.count(ANSWER), 1)
        stub = stub.replace(ANSWER, OWN_REASONS_FIRST + ANSWER).replace(
            'class DiscardEligibilityPolicy {',
            'extern bool (*g_ardia_keeps_page)(const PageNode* page_node);\nclass DiscardEligibilityPolicy {', 1)
        with tempfile.TemporaryDirectory(prefix='ardia-windows-kept-awake-') as directory:
            include = pathlib.Path(directory) / 'include'
            headers = {'base/values.h': VALUES, **STUBS, **PAGE, ELIGIBILITY: stub, 'base/auto_reset.h': AUTO_RESET}
            for path, text in headers.items():
                (include / path).parent.mkdir(parents=True, exist_ok=True)
                (include / path).write_text(text)
            output = compile_and_run(self, 'windows-kept-awake', [
                DESKTOP / 'ac_desktop_sleep_core.cc',
                ROOT / 'tests/fixtures/windows_kept_awake_scenarios.cc',
            ], extra_includes=[include, WINDOWS])
        self.assertIn('windows kept awake scenarios passed', output)
        calls = (WINDOWS / 'ardia/win/tab_calls.cc').read_text()
        for pause, dispatch in (('(method);', 'DispatchDesktopTabCall('), ('(op);', 'return ardia::desktop::DispatchDesktopTabOp(')):
            self.assertRegex(calls, re.escape(f'OwnReasonsPausedForSleepQuestion chromium_reasons_only{pause}')
                             + r'\s+[^;{]*' + re.escape(dispatch))

    def test_the_app_host_asks_for_the_reasons_whenever_the_app_puts_a_tab_to_sleep(self):
        app = (LINUX / 'ac_linux_app_host.cc').read_text()
        hooks = app[app.index('DesktopTabCallHooks TabCallHooks() {'):]
        hooks = hooks[:hooks.index('\n  }\n')]
        self.assertIn('hooks.kept_awake = base::BindRepeating(&LinuxTabKeptAwakeCodesNow);', hooks)
        for dispatch in ('DispatchDesktopTabCall(', 'DispatchDesktopTabOp('):
            call = app[app.index(f'ardia::desktop::{dispatch}'):]
            self.assertRegex(call[:call.index(';')], r'TabCallHooks\(\)\)\) \{')
        shared = (DESKTOP / 'ac_desktop_tab_calls.cc').read_text()
        for sleep in ('SleepDesktopTabIfHidden(', 'SleepDesktopTabIfUnused('):
            call = shared[shared.index(sleep):]
            self.assertIn('hooks.kept_awake.Run(contents)', call[:call.index(';')])

    def test_the_older_shell_asks_the_same_question(self):
        host = (LINUX / 'ac_linux_host.cc').read_text()
        asked = re.findall(r'SleepLinuxTabIf\w+\(contents, \*seconds, ([^;]*?)\)\)\);', host)
        self.assertEqual(asked, ['ardiacore::LinuxTabKeptAwakeNow(contents)'] * 2)
        self.assertNotIn('RunsDownload(', host)

    def test_linux_and_windows_share_the_form_answer_and_the_download(self):
        windows = ROOT.parent.parent / 'scripts/windows/engine/src/ardia/win/kept_pages.cc'
        for source in (LINUX / 'ac_linux_kept_awake.cc', windows):
            text = source.read_text()
            self.assertIn('ardia::desktop::PageAnswersForm(contents', text)
            self.assertIn('ardia::desktop::PageRunsDownload(contents', text)
            for own in ('GetHasPostData', 'GetAllDownloads', 'DownloadItemUtils'):
                self.assertNotIn(own, text)


if __name__ == '__main__':
    unittest.main()
