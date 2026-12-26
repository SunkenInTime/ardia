// Copyright 2026 Ardia. Apache-2.0.

#include <cassert>
#include <cstdint>
#include <deque>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <utility>

#include "base/functional/bind.h"
#include "base/timer/timer.h"
#include "base/values.h"
#include "chrome/browser/ardia/ac_cli_tab_interceptors_policy.h"

namespace base {
std::string UTF16ToUTF8(const std::u16string& text) {
  return std::string(text.begin(), text.end());
}
std::u16string UTF8ToUTF16(const std::string& text) {
  return std::u16string(text.begin(), text.end());
}
}

namespace content {
struct RenderFrameHost {};
struct WebContents {
  int clients = 0;
  RenderFrameHost* GetPrimaryMainFrame() { return &frame; }
  RenderFrameHost frame = {};
};
struct NavigationHandle {
  bool committed = true;
  bool same_document = false;
  bool main_frame = true;
  bool HasCommitted() const { return committed; }
  bool IsSameDocument() const { return same_document; }
  bool IsInPrimaryMainFrame() const { return main_frame; }
};
struct DevToolsAgentHost;
struct DevToolsAgentHostObserver {
  virtual ~DevToolsAgentHostObserver() = default;
  virtual void DevToolsAgentHostDetached(DevToolsAgentHost*) {}
};
struct DevToolsAgentHost {
  static inline std::set<DevToolsAgentHostObserver*> observers;
  static void AddObserver(DevToolsAgentHostObserver* one) { observers.insert(one); }
  static void RemoveObserver(DevToolsAgentHostObserver* one) { observers.erase(one); }
  static bool IsDebuggerAttached(WebContents* contents) {
    return contents->clients > 0;
  }
  static void Detach(WebContents& contents) {
    --contents.clients;
    const auto told = observers;
    for (auto* one : told) one->DevToolsAgentHostDetached(nullptr);
  }
};
struct WebContentsObserver {
  virtual ~WebContentsObserver() = default;
  virtual void WebContentsDestroyed() {}
  virtual void DidFinishNavigation(NavigationHandle*) {}
};
struct JavaScriptDialogManager {
  using DialogClosedCallback =
      base::OnceCallback<void(bool, const std::u16string&)>;
  virtual ~JavaScriptDialogManager() = default;
  virtual bool HandleJavaScriptDialog(WebContents*, bool, const std::u16string*) {
    return false;
  }
  virtual void CancelDialogs(WebContents*, bool) = 0;
};
}

namespace ardia {

ArmedFileChooserBinding CaptureFileChooserBinding(content::WebContents*, uint64_t) {
  return {};
}
bool FileChooserFrameAllowed(content::WebContents*, content::RenderFrameHost*,
                             const ArmedFileChooserBinding&, uint64_t) {
  return true;
}

class DialogHost : public content::WebContentsObserver,
                   public content::JavaScriptDialogManager,
                   public content::DevToolsAgentHostObserver {
 public:
  DialogHost(content::WebContents* contents, TabInterceptorPolicy policy)
      : contents_(contents), policy_(std::move(policy)) {
    content::DevToolsAgentHost::AddObserver(this);
  }
  content::WebContents* web_contents() { return contents_; }
  void EnsureDownloadNotifier() {}

#include "dialog_host_public.inc"
#include "dialog_host_private.inc"

  content::WebContents* contents_;
  TabInterceptorPolicy policy_;
  InterceptorPolicyGate policy_gate_;
  ArmedFileChooserBinding armed_chooser_;
  ArmedFileChooserBinding pending_chooser_binding_;
  uint64_t pending_chooser_seq_ = 0;
  uint64_t primary_nav_epoch_ = 1;
  std::unique_ptr<int> download_notifier_;
  int64_t next_dialog_id_ = 1;
  std::deque<CapturedDialog> dialogs_;
  std::map<int64_t, PendingDialog> pending_;
  base::WeakPtrFactory<DialogHost> weak_factory_{this};
};

struct PageAnswer {
  bool accepted;
  std::u16string text;
};

struct OpenDialog {
  std::optional<PageAnswer> page;
  int answers = 0;

  void Answer(bool accepted, const std::u16string& text) {
    if (page) return;
    page = PageAnswer{accepted, text};
    ++answers;
  }
};

void Open(DialogHost& host, OpenDialog& dialog, const std::string& kind) {
  host.HandleDialog(kind, "Proceed?", "guest", "https://a.example/",
                    [&dialog](bool accepted, const std::u16string& text) {
                      dialog.Answer(accepted, text);
                    });
}

void AnswerThroughDevTools(DialogHost& host, OpenDialog& dialog, bool accept,
                           const std::u16string* text) {
  dialog.Answer(accept, text ? *text : std::u16string());
  assert(host.HandleJavaScriptDialog(host.web_contents(), accept, text));
}

enum class End { kDevToolsAccept, kDevToolsDismiss, kSocketAccept, kTimeout, kNavigated,
                 kTabClosed, kRuleChanged, kCancelled };

TabInterceptorPolicy Explicit(const char* mode) {
  TabInterceptorPolicy policy = OwnedTabDefaultInterceptorPolicy();
  base::DictValue patch;
  patch.Set("dialogs", base::DictValue().Set("mode", mode));
  std::string error;
  assert(ParseInterceptorPolicyPatch(patch, &policy, false, &error));
  return policy;
}

void TestEveryWayADialogEnds() {
  const std::u16string text = u"Ada";
  for (const char* rule : {"default", "queue", "auto"}) {
    for (bool attached : {false, true}) {
      for (const char* kind : {"alert", "confirm", "prompt", "beforeunload"}) {
        for (End end : {End::kDevToolsAccept, End::kDevToolsDismiss,
                        End::kSocketAccept, End::kTimeout, End::kNavigated,
                        End::kTabClosed, End::kRuleChanged, End::kCancelled}) {
          base::OneShotTimer::ClearAll();
          content::WebContents contents{attached ? 1 : 0};
          const bool is_default = rule == std::string("default");
          OpenDialog dialog;
          DialogHost host(&contents, is_default ? OwnedTabDefaultInterceptorPolicy()
                                                : Explicit(rule));
          Open(host, dialog, kind);
          const bool waits =
              rule == std::string("queue") || (is_default && attached);
          assert(host.pending_.size() == (waits ? 1u : 0u));
          assert(dialog.page.has_value() == !waits);
          if (!waits) {
            assert(!dialog.page->accepted);
            assert(host.dialogs_.back().resolution == "auto");
            assert(!host.HandleJavaScriptDialog(&contents, true, nullptr));
            continue;
          }
          base::OneShotTimer::AdvanceAndRun(
              base::Milliseconds(kDefaultDialogTimeoutMs - 1));
          assert(!dialog.page && !host.dialogs_.back().answered);
          bool accepted = false;
          std::u16string given;
          std::string resolution = "answered";
          switch (end) {
            case End::kDevToolsAccept:
              accepted = true;
              given = text;
              AnswerThroughDevTools(host, dialog, true, &text);
              break;
            case End::kDevToolsDismiss:
              AnswerThroughDevTools(host, dialog, false, nullptr);
              break;
            case End::kSocketAccept:
              accepted = true;
              given = text;
              assert(host.AnswerDialog(host.dialogs_.back().id, true, "Ada", nullptr));
              break;
            case End::kTimeout:
              resolution = "timeout";
              base::OneShotTimer::AdvanceAndRun(base::Milliseconds(1));
              break;
            case End::kNavigated: {
              resolution = "navigated";
              content::NavigationHandle within{.same_document = true};
              content::NavigationHandle frame{.main_frame = false};
              content::NavigationHandle failed{.committed = false};
              for (auto* other : {&within, &frame, &failed}) host.DidFinishNavigation(other);
              assert(!dialog.page);
              content::NavigationHandle away;
              host.DidFinishNavigation(&away);
              break;
            }
            case End::kTabClosed:
              resolution = "closed";
              host.WebContentsDestroyed();
              break;
            case End::kRuleChanged:
              resolution = "policy_changed";
              host.SetPolicy(Explicit("auto"));
              break;
            case End::kCancelled:
              resolution = "cancelled";
              host.CancelDialogs(&contents, false);
              break;
          }
          assert(host.pending_.empty() && dialog.answers == 1);
          assert(dialog.page->accepted == accepted && dialog.page->text == given);
          const CapturedDialog& kept = host.dialogs_.back();
          assert(kept.kind == kind && kept.answered);
          assert(kept.accepted == accepted && kept.resolution == resolution);
          assert(kept.prompt_text == (end == End::kSocketAccept ? "Ada" : ""));
          base::OneShotTimer::AdvanceAndRun(
              base::Milliseconds(kDefaultDialogTimeoutMs));
          assert(host.dialogs_.back().resolution == resolution);
        }
      }
    }
  }
}

void TestAnAnswerEndsOnlyTheNewestDialog() {
  base::OneShotTimer::ClearAll();
  content::WebContents contents{1};
  OpenDialog first, second;
  DialogHost host(&contents, OwnedTabDefaultInterceptorPolicy());
  Open(host, first, "confirm");
  Open(host, second, "confirm");
  AnswerThroughDevTools(host, second, true, nullptr);
  assert(!first.page && host.pending_.size() == 1);
  assert(!host.dialogs_.front().answered && host.dialogs_.back().accepted);
}

void TestTheLastClientTakesItsDialogsAlong() {
  for (bool is_default : {true, false}) {
    for (int clients : {1, 2, 3}) {
      base::OneShotTimer::ClearAll();
      content::WebContents contents{clients};
      OpenDialog first, second;
      DialogHost host(&contents, is_default ? OwnedTabDefaultInterceptorPolicy()
                                            : Explicit("queue"));
      Open(host, first, "beforeunload");
      Open(host, second, "confirm");
      while (contents.clients > 0) {
        assert(!first.page && !second.page && host.pending_.size() == 2);
        content::DevToolsAgentHost::Detach(contents);
      }
      assert(first.page.has_value() == is_default && second.page.has_value() == is_default);
      if (is_default) {
        assert(!first.page->accepted && !second.page->accepted && host.pending_.empty());
        assert(host.dialogs_.front().resolution == "client_gone");
        assert(host.dialogs_.back().resolution == "client_gone");
      }
      base::OneShotTimer::AdvanceAndRun(base::Milliseconds(kDefaultDialogTimeoutMs));
      assert(first.answers == 1 && second.answers == 1);
      assert(host.dialogs_.back().resolution == (is_default ? "client_gone" : "timeout"));
    }
  }
}

void TestARuleSentBackUnchangedKeepsTheDialogOpen() {
  base::OneShotTimer::ClearAll();
  content::WebContents contents{1};
  OpenDialog dialog;
  DialogHost host(&contents, OwnedTabDefaultInterceptorPolicy());
  Open(host, dialog, "confirm");
  TabInterceptorPolicy next = host.policy_;
  std::string error;
  assert(ParseInterceptorPolicyPatch(SerializeInterceptorPolicy(host.policy_), &next, false, &error));
  host.SetPolicy(std::move(next));
  assert(!dialog.page && host.pending_.size() == 1);
  assert(host.AnswerDialog(1, true, "", nullptr) && dialog.page->accepted);
}

void TestATabThatGoesAwayEndsItsDialogsAndStopsWatching() {
  base::OneShotTimer::ClearAll();
  content::WebContents contents{1};
  OpenDialog dialog;
  {
    DialogHost host(&contents, OwnedTabDefaultInterceptorPolicy());
    Open(host, dialog, "confirm");
  }
  assert(dialog.answers == 1 && !dialog.page->accepted);
  assert(content::DevToolsAgentHost::observers.empty());
}

void TestAPageThatClosesItsTabWhenAnsweredLeavesNothingToTouch() {
  base::OneShotTimer::ClearAll();
  content::WebContents contents{1};
  auto host = std::make_unique<DialogHost>(&contents, OwnedTabDefaultInterceptorPolicy());
  int answers = 0;
  auto answered = [&host, &answers](bool accepted, const std::u16string&) {
    assert(!accepted);
    if (++answers > 1) return;
    for (const CapturedDialog& kept : host->dialogs_) {
      assert(kept.answered && kept.resolution == "client_gone");
    }
    host.reset();
  };
  for (int i = 0; i < 3; ++i) {
    host->HandleDialog("confirm", "Proceed?", "", "https://a.example/",
                       [&answered](bool accepted, const std::u16string& text) {
                         answered(accepted, text);
                       });
  }
  content::DevToolsAgentHost::Detach(contents);
  assert(!host && answers == 3);
  base::OneShotTimer::AdvanceAndRun(base::Milliseconds(kDefaultDialogTimeoutMs));
  assert(answers == 3 && content::DevToolsAgentHost::observers.empty());
}

}

int main() {
  ardia::TestEveryWayADialogEnds();
  ardia::TestTheLastClientTakesItsDialogsAlong();
  ardia::TestARuleSentBackUnchangedKeepsTheDialogOpen();
  ardia::TestATabThatGoesAwayEndsItsDialogsAndStopsWatching();
  ardia::TestAPageThatClosesItsTabWhenAnsweredLeavesNothingToTouch();
  ardia::TestAnAnswerEndsOnlyTheNewestDialog();
  std::cout << "track c dialog queue scenarios passed\n";
  return 0;
}
