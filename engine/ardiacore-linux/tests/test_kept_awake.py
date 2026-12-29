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
#include <map>
#include <memory>
#include <vector>
namespace content {
class RenderFrameHost {
 public:
  bool live_connection = false;
  std::map<const void*, std::shared_ptr<void>> document_data;
  std::vector<RenderFrameHost*> children;
  template <typename T> void ForEachRenderFrameHost(T visit) {
    visit(this);
    for (RenderFrameHost* child : children) child->ForEachRenderFrameHost(visit);
  }
};
}
''',
    'content/public/browser/document_user_data.h': r'''
#pragma once
#include "content/public/browser/render_frame_host.h"
namespace content {
template <typename T> class DocumentUserData {
 public:
  static T* GetForCurrentDocument(RenderFrameHost* frame) {
    auto found = frame->document_data.find(&T::kUserDataKey);
    return found == frame->document_data.end() ? nullptr : static_cast<T*>(found->second.get());
  }
  static T* GetOrCreateForCurrentDocument(RenderFrameHost* frame) {
    if (!GetForCurrentDocument(frame)) frame->document_data[&T::kUserDataKey] = std::shared_ptr<T>(new T(frame));
    return GetForCurrentDocument(frame);
  }
 protected:
  explicit DocumentUserData(RenderFrameHost*) {}
};
}
#define DOCUMENT_USER_DATA_KEY_DECL() static const int kUserDataKey = 0
#define DOCUMENT_USER_DATA_KEY_IMPL(Type) const int Type::kUserDataKey
''',
    'content/public/browser/navigation_handle.h': r'''
#pragma once
#include "content/public/browser/render_frame_host.h"
namespace content {
class NavigationHandle {
 public:
  bool post = false;
  bool same_document = false;
  bool main_frame = true;
  bool committed = true;
  RenderFrameHost* frame = nullptr;
  bool IsPost() const { return post; }
  bool IsSameDocument() const { return same_document; }
  bool IsInPrimaryMainFrame() const { return main_frame; }
  bool HasCommitted() const { return committed; }
  RenderFrameHost* GetRenderFrameHost() const { return frame; }
};
}
''',
    'content/public/browser/web_contents_observer.h': r'''
#pragma once
#include "content/public/browser/web_contents.h"
namespace content {
class WebContentsObserver {
 public:
  explicit WebContentsObserver(WebContents* contents) { contents->observers.push_back(this); }
  virtual ~WebContentsObserver() = default;
  virtual void DidFinishNavigation(NavigationHandle*) {}
};
inline void WebContents::Finish(NavigationHandle handle) {
  for (WebContentsObserver* observer : observers) observer->DidFinishNavigation(&handle);
}
}
''',
    'content/public/browser/web_contents_user_data.h': r'''
#pragma once
#include "content/public/browser/web_contents.h"
namespace content {
template <typename T> class WebContentsUserData {
 public:
  static void CreateForWebContents(WebContents* contents) {
    std::shared_ptr<void>& data = contents->user_data[&T::kUserDataKey];
    if (!data) data = std::shared_ptr<T>(new T(contents));
  }
 protected:
  explicit WebContentsUserData(WebContents&) {}
};
}
#define WEB_CONTENTS_USER_DATA_KEY_DECL() static const int kUserDataKey = 0
#define WEB_CONTENTS_USER_DATA_KEY_IMPL(Type) const int Type::kUserDataKey
''',
    'chrome/browser/ardia/ac_cli_visible_tabs.h': r'''
#pragma once
#include "content/public/browser/web_contents.h"
namespace ardia { inline bool HasOwnVisibleCapture(content::WebContents* contents) { return contents && contents->held; } }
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
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/render_frame_host.h"
namespace content {
class WebContentsObserver;
class WebContents {
 public:
  bool held = false;
  std::map<const void*, std::shared_ptr<void>> user_data;
  std::vector<WebContentsObserver*> observers;
  void Finish(NavigationHandle handle);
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
#include "base/memory/weak_ptr.h"
#include "components/performance_manager/public/graph/frame_node.h"
#include "components/performance_manager/public/graph/graph.h"
namespace content { class WebContents; }
namespace performance_manager {
class PageNode {
 public:
  Graph* graph = nullptr;
  content::WebContents* web_contents = nullptr;
  bool uses_web_rtc = false;
  std::vector<const FrameNode*> mains;
  base::WeakPtr<content::WebContents> GetWebContents() const { return base::WeakPtr<content::WebContents>(web_contents); }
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

WINDOWS_PAGE = {
    'ardia/win/host.h': r'''
#pragma once
namespace content { class WebContents; }
namespace ardia_win {
class Host {
 public:
  bool opens_live_page = false;
  static Host* Get() { static Host host; return &host; }
  bool OpensLivePage(content::WebContents*) const { return opens_live_page; }
};
}
''',
    'ardia/win/tab_calls.h': r'''
#pragma once
#include "content/public/browser/devtools_agent_host.h"
namespace ardia_win { inline const content::DevToolsAgentHostClient* EngineDevToolsClient(content::WebContents*) { return nullptr; } }
''',
    'base/memory/scoped_refptr.h': r'''
#pragma once
template <typename T>
class scoped_refptr {
 public:
  scoped_refptr(T* value = nullptr) : value_(value) {}
  T* get() const { return value_; }
  explicit operator bool() const { return value_ != nullptr; }
 private:
  T* value_;
};
''',
    'chrome/browser/devtools/devtools_window.h': r'''
#pragma once
namespace content { class WebContents; }
class DevToolsWindow { public: static DevToolsWindow* GetInstanceForInspectedWebContents(content::WebContents*) { return nullptr; } };
''',
    'content/public/browser/devtools_agent_host.h': r'''
#pragma once
#include "base/memory/scoped_refptr.h"
namespace content {
class WebContents;
class DevToolsAgentHostClient {};
class DevToolsAgentHost {
 public:
  static bool HasFor(WebContents*) { return false; }
  static scoped_refptr<DevToolsAgentHost> GetOrCreateFor(WebContents*) { return nullptr; }
  static scoped_refptr<DevToolsAgentHost> GetOrCreateForTab(WebContents*) { return nullptr; }
};
}
''',
    'content/public/browser/ardia_live_connection.h': PAGE['content/public/browser/ardia_live_connection.h'] + r'''
#include <vector>
#include "content/public/browser/devtools_agent_host.h"
namespace content {
inline bool ArdiaHasOtherDevToolsClient(DevToolsAgentHost*, const std::vector<const DevToolsAgentHostClient*>&) { return false; }
}
''',
    'content/public/browser/render_frame_host.h': PAGE['content/public/browser/render_frame_host.h'].replace(
        '  bool live_connection = false;\n', '''  bool live_connection = false;
  bool before_unload = false;
  bool GetSuddenTerminationDisablerState(blink::mojom::SuddenTerminationDisablerType) const { return before_unload; }
''').replace('#pragma once\n', '#pragma once\n#include "third_party/blink/public/mojom/frame/sudden_termination_disabler_type.mojom.h"\n'),
    'third_party/blink/public/mojom/frame/sudden_termination_disabler_type.mojom.h': r'''
#pragma once
namespace blink::mojom { enum class SuddenTerminationDisablerType { kBeforeUnloadHandler }; }
''',
}


def eligibility_that_asks_the_host(test):
    stub = STUBS[ELIGIBILITY]
    test.assertEqual(stub.count(ANSWER), 1)
    return stub.replace(ANSWER, OWN_REASONS_FIRST + ANSWER).replace(
        'class DiscardEligibilityPolicy {',
        'extern bool (*g_ardia_keeps_page)(const PageNode* page_node);\nclass DiscardEligibilityPolicy {', 1)


class KeptAwakeTests(unittest.TestCase):
    def test_each_reason_keeps_a_tab_awake_through_both_ways_the_app_asks(self):
        with tempfile.TemporaryDirectory(prefix='ardia-kept-awake-') as directory:
            include = pathlib.Path(directory) / 'include'
            headers = {'base/values.h': VALUES, **STUBS, **PAGE, ELIGIBILITY: eligibility_that_asks_the_host(self),
                       'base/auto_reset.h': AUTO_RESET}
            for path, text in headers.items():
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

    def test_the_answer_to_a_form_is_kept_through_every_order_of_navigations(self):
        with tempfile.TemporaryDirectory(prefix='ardia-posted-page-') as directory:
            include = pathlib.Path(directory) / 'include'
            for path, text in PAGE.items():
                (include / path).parent.mkdir(parents=True, exist_ok=True)
                (include / path).write_text(text)
            output = compile_and_run(self, 'posted-page', [
                DESKTOP / 'ac_desktop_page_in_use.cc',
                ROOT / 'tests/fixtures/posted_page_scenarios.cc',
            ], extra_includes=[include])
        self.assertIn('posted page scenarios passed', output)

    def test_every_tab_is_watched_for_posted_documents_from_the_moment_it_is_seen(self):
        observer = (DESKTOP / 'ac_desktop_tab_observer.cc').read_text()
        attach = observer[observer.index('DesktopTabObserver* DesktopTabObserver::Attach('):]
        self.assertIn('\n    WatchPostedDocuments(contents);\n', attach[:attach.index('\n}\n')])
        core = (DESKTOP / 'ac_desktop_host_core.cc').read_text()
        opened = core[core.index('DesktopOpenedTab DesktopHostCore::BuildOpenedTab('):]
        self.assertIn('\n  WatchPostedDocuments(contents);\n', opened[:opened.index('\n}\n')])
        host = (LINUX / 'ac_linux_host.cc').read_text()
        for start, contents in (('TabBinding::TabBinding(ShellHostView* owner', 'contents_'),
                                ('void TabBinding::Rebind(', 'contents_'),
                                ('void ShellHostView::NoteUnclaimedTab(', 'contents')):
            seen = host[host.index(start):]
            self.assertIn(f'\n  ardia::desktop::WatchPostedDocuments({contents});\n', seen[:seen.index('\n}\n') + 1])

    def test_windows_reports_typed_text_beside_its_own_reasons(self):
        stub = eligibility_that_asks_the_host(self)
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

    def test_memory_saver_comes_back_to_a_tab_windows_once_had_to_keep(self):
        with tempfile.TemporaryDirectory(prefix='ardia-windows-memory-saver-') as directory:
            include = pathlib.Path(directory) / 'include'
            for path, text in {'base/values.h': VALUES, **STUBS, **PAGE, 'base/auto_reset.h': AUTO_RESET, **WINDOWS_PAGE}.items():
                (include / path).parent.mkdir(parents=True, exist_ok=True)
                (include / path).write_text(text)
            output = compile_and_run(self, 'windows-memory-saver', [
                WINDOWS / 'ardia/win/kept_pages.cc',
                DESKTOP / 'ac_desktop_page_in_use.cc',
                ROOT / 'tests/fixtures/windows_memory_saver_scenarios.cc',
            ], extra_includes=[include, WINDOWS])
        self.assertIn('windows memory saver scenarios passed', output)

    def test_the_app_host_asks_for_the_reasons_whenever_the_app_puts_a_tab_to_sleep(self):
        app = (LINUX / 'ac_linux_app_host.cc').read_text()
        hooks = app[app.index('DesktopTabCallHooks TabCallHooks() {'):]
        hooks = hooks[:hooks.index('\n  }\n')]
        self.assertIn('hooks.kept_awake = base::BindRepeating(&LinuxTabKeptAwakeCodesNow);', hooks)
        for dispatch in ('DispatchDesktopTabCall(', 'DispatchDesktopTabOp('):
            call = app[app.index(f'ardia::desktop::{dispatch}'):]
            self.assertRegex(call[:call.index(';')], r'TabCallHooks\(\)\)\) \{')
        for name, dispatch in (('method', 'DispatchDesktopTabCall('), ('op', 'DispatchDesktopTabOp(')):
            self.assertRegex(app, r'LinuxKeepsPausedForSleepQuestion chrome_reasons_only\(\s*StringArg\(args, "' + name
                             + r'"\)\);\s+if \(!ardia::desktop::' + re.escape(dispatch))
        shared = (DESKTOP / 'ac_desktop_tab_calls.cc').read_text()
        for sleep in ('SleepDesktopTabIfHidden(', 'SleepDesktopTabIfUnused('):
            call = shared[shared.index(sleep):]
            self.assertIn('hooks.kept_awake.Run(contents)', call[:call.index(';')])

    def test_the_older_shell_asks_the_same_question(self):
        host = (LINUX / 'ac_linux_host.cc').read_text()
        asked = re.findall(r'SleepLinuxTabIf\w+\(contents, \*seconds, ([^;]*?)\)\)\);', host)
        self.assertEqual(asked, ['ardiacore::LinuxTabKeptAwakeNow(contents)'] * 2)
        self.assertNotIn('RunsDownload(', host)
        paused = re.findall(r'LinuxKeepsPausedForSleepQuestion chrome_reasons_only\(command\);\s+return [^;]*SleepLinuxTabIf', host)
        self.assertEqual(len(paused), 2)

    def test_chromes_own_discards_ask_from_startup(self):
        host = (LINUX / 'ac_linux_host.cc').read_text()
        start = host[host.index('void StartLinuxHost() {'):]
        self.assertLess(start.index('ardiacore::AskBeforeLinuxDiscards();'),
                        start.index('if (ardiacore::StartLinuxAppHost()) return;'))
        series = (ROOT.parent / 'patches/series').read_text().splitlines()
        self.assertIn('chromium chromium-embedder-discard-veto.patch', series)
        patch = (ROOT.parent / 'patches/chromium-embedder-discard-veto.patch').read_text()
        header = (LINUX / 'ac_linux_kept_awake.h').read_text()
        for hook in ('g_ardia_keeps_page', 'g_ardia_memory_saver_keeps_page'):
            self.assertIn(f'+bool (*{hook})(const PageNode* page_node) = nullptr;', patch)
            self.assertIn(f'extern bool (*{hook})(const PageNode* page_node);', header)

    def test_every_platform_sets_every_hook_that_keeps_a_page(self):
        patch = (ROOT.parent / 'patches/chromium-embedder-discard-veto.patch').read_text()
        hooks = set(re.findall(r'^\+bool \(\*(g_ardia_\w+)\)\(const PageNode\* page_node\) = nullptr;', patch, re.M))
        self.assertLessEqual({'g_ardia_keeps_page', 'g_ardia_memory_saver_keeps_page'}, hooks)
        mac = ROOT.parent / 'ardiacore/src/ardia/core'
        for name, source, install, caller, start in (
            ('Mac', mac / 'ac_discard_veto.mm', 'InstallDiscardVeto', mac / 'ac_seams.mm', 'void InstallChromeHooks() {'),
            ('Linux', LINUX / 'ac_linux_kept_awake.cc', 'AskBeforeLinuxDiscards', LINUX / 'ac_linux_host.cc', 'void StartLinuxHost() {'),
            ('Windows', WINDOWS / 'ardia/win/kept_pages.cc', 'AskBeforeDiscards', WINDOWS / 'ardia/win/main.cc', None),
        ):
            with self.subTest(name):
                text = source.read_text()
                body = text[text.index(f'\nvoid {install}() {{'):]
                body = body[:body.index('\n}\n')]
                self.assertEqual(set(re.findall(r'\bpolicies::(g_ardia_\w+)\s*=\s*&\w+;', body)), hooks)
                started = caller.read_text()
                self.assertRegex(started[started.index(start) if start else 0:], rf'\n  (\w+::)?{install}\(\);\n')

    def test_desktop_discard_vetoes_cover_the_same_work(self):
        mac = (ROOT.parent / 'ardiacore/src/ardia/core/ac_discard_veto.mm').read_text()
        linux = (LINUX / 'ac_linux_kept_awake.cc').read_text()
        windows = (WINDOWS / 'ardia/win/kept_pages.cc').read_text()
        for platform, source in [('Mac', mac), ('Linux', linux), ('Windows', windows)]:
            with self.subTest(platform=platform):
                for signal in ('HadUserActivation', 'GetMainFrameNodes', 'GetChildFrameNodes',
                               'UsesWebRTC', 'ArdiaFrameHasLiveConnection', 'ForEachRenderFrameHost',
                               'IsHoldingWebLock', 'IsHoldingBlockingIndexedDBLock'):
                    self.assertIn(signal + '(', source)
        common = {'PostedDocument', 'BeforeUnload', 'Download', 'LiveConnection', 'WebLock', 'IndexedDBLock'}
        self.assertEqual(set(re.findall(r'vetoes\.push_back\(DiscardVeto::k(\w+)\)', mac)),
                         common | {'CliHold', 'LiveWebRTC'})
        linux_codes = (LINUX / 'ac_linux_tab_sleep.cc').read_text()
        self.assertEqual(set(re.findall(r'codes\.push_back\(kLinuxKeptBy(\w+)\)', linux_codes)),
                         common | {'CliHold'})
        aliases = {'AnswersForm': 'PostedDocument', 'UnsavedAfterUse': 'BeforeUnload', 'RunsDownload': 'Download',
                   'HoldsWebLock': 'WebLock', 'HoldsBlockingIndexedDBLock': 'IndexedDBLock'}
        self.assertEqual({aliases.get(name, name) for name in re.findall(r'codes\.push_back\(k(\w+)\)', windows)},
                         common | {'OpensLivePage', 'InspectedByAnotherClient'})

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
