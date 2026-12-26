// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_cli_tab_interceptors.h"

#include <cstdint>
#include <deque>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "ardia/core/ac_content_hooks.h"
#include "ardia/core/ac_hooks.h"
#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/location.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/thread_pool.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/ardia/ac_cli_ops.h"
#include "chrome/browser/ardia/ac_cli_owned_tabs.h"
#include "chrome/browser/ardia/ac_cli_tab_interceptors_policy.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "components/download/content/public/all_download_item_notifier.h"
#include "components/download/public/common/download_interrupt_reasons.h"
#include "components/download/public/common/download_item.h"
#include "content/public/browser/browser_context.h"
#include "content/public/browser/devtools_agent_host.h"
#include "content/public/browser/devtools_agent_host_observer.h"
#include "content/public/browser/download_item_utils.h"
#include "content/public/browser/download_manager.h"
#include "content/public/browser/file_select_listener.h"
#include "content/public/browser/javascript_dialog_manager.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"
#include "third_party/blink/public/mojom/choosers/file_chooser.mojom.h"

namespace ardia {
namespace {

const char* DialogTypeName(content::JavaScriptDialogType type) {
  switch (type) {
    case content::JAVASCRIPT_DIALOG_TYPE_ALERT: return "alert";
    case content::JAVASCRIPT_DIALOG_TYPE_CONFIRM: return "confirm";
    case content::JAVASCRIPT_DIALOG_TYPE_PROMPT: return "prompt";
  }
  return "alert";
}

const char* DownloadStateName(const download::DownloadItem& item) {
  switch (item.GetState()) {
    case download::DownloadItem::COMPLETE: return "complete";
    case download::DownloadItem::CANCELLED: return "cancelled";
    case download::DownloadItem::INTERRUPTED: return "interrupted";
    default: return "in_progress";
  }
}

class TabInterceptorHost
    : public content::WebContentsUserData<TabInterceptorHost>,
      public content::WebContentsObserver,
      public content::JavaScriptDialogManager,
      public content::DevToolsAgentHostObserver,
      public download::AllDownloadItemNotifier::Observer {
 public:
  ~TabInterceptorHost() override { content::DevToolsAgentHost::RemoveObserver(this); CancelAllPendingDialogs("closed"); }

  static TabInterceptorHost* MaybeFor(content::WebContents* contents) {
    if (!contents || contents->IsBeingDestroyed() ||
        CliTabRefusal(contents).has_value()) {
      return nullptr;
    }
    if (TabInterceptorHost* existing = FromWebContents(contents)) return existing;
    return IsCliOwnedTab(contents) ? GetOrCreateForPolicy(contents) : nullptr;
  }

  static TabInterceptorHost* GetOrCreateForPolicy(content::WebContents* contents) {
    if (TabInterceptorHost* existing = FromWebContents(contents)) return existing;
    CreateForWebContents(contents);
    TabInterceptorHost* created = FromWebContents(contents);
    if (IsCliOwnedTab(contents)) created->SetPolicy(OwnedTabDefaultInterceptorPolicy());
    return created;
  }

  const TabInterceptorPolicy& policy() const { return policy_; }
  uint64_t BeginPolicyUpdate(bool arming_files) {
    const uint64_t seq = policy_gate_.BeginUpdate();
    pending_chooser_seq_ = arming_files ? seq : 0;
    pending_chooser_binding_ =
        arming_files ? CaptureFileChooserBinding(web_contents(), primary_nav_epoch_)
                     : ArmedFileChooserBinding();
    return seq;
  }
  bool IsCurrentPolicySeq(uint64_t seq) const { return policy_gate_.IsCurrentRequest(seq); }
  bool PendingFileChooserOriginMatches(uint64_t seq) const {
    return pending_chooser_seq_ != seq ||
           FileChooserFrameAllowed(web_contents(), web_contents()->GetPrimaryMainFrame(),
                                   pending_chooser_binding_, primary_nav_epoch_);
  }
  uint64_t applied_policy_version() const { return policy_gate_.applied_version; }
  bool IsCurrentAppliedPolicyVersion(uint64_t v) const { return policy_gate_.IsCurrentApplied(v); }

  void SetPolicy(TabInterceptorPolicy policy) {
    const bool dialog_changed = !policy_.dialog.AnswersLike(policy.dialog);
    policy_ = std::move(policy);
    armed_chooser_ = policy_.file_chooser.mode == FileChooserPolicyMode::kFiles
                         ? CaptureFileChooserBinding(web_contents(), primary_nav_epoch_)
                         : ArmedFileChooserBinding();
    pending_chooser_seq_ = 0;
    pending_chooser_binding_ = {};
    policy_gate_.MarkApplied();
    if (policy_.dialog.mode != DialogPolicyMode::kQueue || dialog_changed)
      CancelAllPendingDialogs("policy_changed");
    EnsureDownloadNotifier();
  }

  bool DialogActive() const { return policy_.dialog.mode != DialogPolicyMode::kOff; }
  bool FileChooserActive() const { return policy_.file_chooser.mode != FileChooserPolicyMode::kOff; }
  bool PermissionActive() const { return policy_.permission.mode != PermissionPolicyMode::kOff; }

  bool AllowsPermissionKinds(const std::vector<std::string_view>& kinds) const {
    if (policy_.permission.mode != PermissionPolicyMode::kAllowlist || kinds.empty())
      return false;
    for (std::string_view kind : kinds) {
      if (kind.empty() || !IsNonSensitivePermissionKind(kind) ||
          !policy_.permission.allow.contains(std::string(kind))) {
        return false;
      }
    }
    return true;
  }

  bool AnswerDialog(int64_t id, bool accept, const std::string& prompt_text, std::string* error) {
    if (EndDialog(id, accept, prompt_text, prompt_text, "answered")) return true;
    if (error) *error = "no pending dialog with that id";
    return false;
  }

  bool HandleFileChooser(content::RenderFrameHost* frame,
                         scoped_refptr<content::FileSelectListener>* listener,
                         const blink::mojom::FileChooserParams& params) {
    if (!FileChooserActive() || !frame || !listener || !*listener) return false;
    using Mode = blink::mojom::FileChooserParams::Mode;
    if (!frame->IsActive() || CliFrameRefused(frame) ||
        !CanOpenSelectFileForContents(web_contents()) ||
        policy_.file_chooser.mode == FileChooserPolicyMode::kCancel ||
        params.mode == Mode::kSave || params.mode == Mode::kUploadFolder ||
        (params.mode != Mode::kOpen && params.mode != Mode::kOpenMultiple) ||
        !FileChooserFrameAllowed(web_contents(), frame, armed_chooser_,
                                 primary_nav_epoch_) ||
        EnterpriseFileAttachedScanActive(web_contents())) {
      (*listener)->FileSelectionCanceled();
      return true;
    }
    const uint64_t expected_version = applied_policy_version();
    const bool was_once = policy_.file_chooser.once;
    const ArmedFileChooserBinding armed_binding = armed_chooser_;
    std::vector<std::string> armed_files = policy_.file_chooser.files;
    std::vector<std::string> raw_files = armed_files;
    if (was_once) {
      policy_.file_chooser.mode = FileChooserPolicyMode::kCancel;
      policy_.file_chooser.files.clear();
      armed_chooser_ = {};
    }
    if (params.mode == Mode::kOpen && raw_files.size() > 1) raw_files.resize(1);
    scoped_refptr<content::FileSelectListener> taken = std::move(*listener);
    base::ThreadPool::PostTaskAndReplyWithResult(
        FROM_HERE, {base::MayBlock(), base::TaskPriority::USER_VISIBLE},
        base::BindOnce(&ResolveChooserPathsOnPool, std::move(raw_files)),
        base::BindOnce(&TabInterceptorHost::FinishFileChooser,
                       weak_factory_.GetWeakPtr(), frame->GetGlobalId(),
                       std::move(taken), params.mode, expected_version, was_once,
                       armed_binding, std::move(armed_files)));
    return true;
  }

  static void FinishFileChooser(
      base::WeakPtr<TabInterceptorHost> host,
      content::GlobalRenderFrameHostId frame_id,
      scoped_refptr<content::FileSelectListener> listener,
      blink::mojom::FileChooserParams::Mode mode,
      uint64_t expected_version,
      bool was_once,
      ArmedFileChooserBinding armed_binding,
      std::vector<std::string> armed_files,
      std::vector<std::string> canonical_paths) {
    if (!listener) return;
    content::RenderFrameHost* live = content::RenderFrameHost::FromID(frame_id);
    content::WebContents* contents = host ? host->web_contents() : nullptr;
    if (!host || !contents || contents->IsBeingDestroyed() || !live ||
        !live->IsActive() || CliFrameRefused(live) || canonical_paths.empty() ||
        !ShouldFinishFileChooser(
            CanOpenSelectFileForContents(contents),
            EnterpriseFileAttachedScanActive(contents),
            FileChooserFrameAllowed(contents, live, armed_binding,
                                    host->primary_nav_epoch_),
            host->IsCurrentAppliedPolicyVersion(expected_version), was_once,
            host->policy_.file_chooser, armed_files)) {
      listener->FileSelectionCanceled();
      return;
    }
    std::vector<blink::mojom::FileChooserFileInfoPtr> chosen;
    chosen.reserve(canonical_paths.size());
    for (const std::string& canonical : canonical_paths) {
      chosen.push_back(blink::mojom::FileChooserFileInfo::NewNativeFile(
          blink::mojom::NativeFileInfo::New(
              PathFromUTF8(canonical), std::u16string(),
              std::vector<std::u16string>())));
    }
    listener->FileSelected(std::move(chosen), base::FilePath(), mode);
  }

  base::DictValue Snapshot() const {
    base::DictValue out;
    out.Set("policy", SerializeInterceptorPolicy(policy_));
    base::ListValue dialog_list;
    for (const CapturedDialog& d : dialogs_) dialog_list.Append(SerializeCapturedDialog(d));
    out.Set("dialogs", std::move(dialog_list));
    base::ListValue download_list;
    for (const CapturedDownload& dl : downloads_) download_list.Append(SerializeCapturedDownload(dl));
    out.Set("downloads", std::move(download_list));
    out.Set("pendingDialogs", static_cast<int>(pending_.size()));
    return out;
  }

  void RunJavaScriptDialog(content::WebContents*,
                           content::RenderFrameHost* rfh,
                           content::JavaScriptDialogType type,
                           const std::u16string& msg,
                           const std::u16string& def_prompt,
                           DialogClosedCallback cb,
                           bool* suppress) override {
    if (suppress) *suppress = false;
    if (rfh && CliFrameRefused(rfh)) { std::move(cb).Run(false, {}); return; }
    HandleDialog(DialogTypeName(type), base::UTF16ToUTF8(msg),
                 base::UTF16ToUTF8(def_prompt),
                 rfh ? rfh->GetLastCommittedURL().spec() : std::string(),
                 std::move(cb));
  }

  void RunBeforeUnloadDialog(content::WebContents*,
                             content::RenderFrameHost* rfh,
                             bool,
                             DialogClosedCallback cb) override {
    if (rfh && CliFrameRefused(rfh)) { std::move(cb).Run(false, {}); return; }
    HandleDialog("beforeunload", {}, {},
                 rfh ? rfh->GetLastCommittedURL().spec() : std::string(),
                 std::move(cb));
  }

  bool HandleJavaScriptDialog(content::WebContents*, bool accept,
                              const std::u16string* prompt_override) override {
    const std::string text = prompt_override ? base::UTF16ToUTF8(*prompt_override) : std::string();
    return !pending_.empty() && EndDialog(pending_.rbegin()->first, accept, text, {}, "answered");
  }

  void DevToolsAgentHostDetached(content::DevToolsAgentHost*) override {
    if (!pending_.empty() && !QueuesDialogs()) CancelAllPendingDialogs("client_gone");
  }

  void CancelDialogs(content::WebContents*, bool) override { CancelAllPendingDialogs("cancelled"); }
  void WebContentsDestroyed() override { download_notifier_.reset(); CancelAllPendingDialogs("closed"); }

  void DidFinishNavigation(content::NavigationHandle* navigation) override {
    if (!navigation->HasCommitted() || navigation->IsSameDocument() ||
        !navigation->IsInPrimaryMainFrame()) {
      return;
    }
    ++primary_nav_epoch_;
    CancelAllPendingDialogs("navigated");
    if (policy_.file_chooser.mode == FileChooserPolicyMode::kFiles &&
        !FileChooserFrameAllowed(web_contents(),
                                 web_contents()->GetPrimaryMainFrame(),
                                 armed_chooser_, primary_nav_epoch_)) {
      policy_.file_chooser.mode = FileChooserPolicyMode::kCancel;
      policy_.file_chooser.files.clear();
      armed_chooser_ = {};
      policy_gate_.MarkApplied();
    }
    if (pending_chooser_seq_ != 0 &&
        !FileChooserFrameAllowed(web_contents(),
                                 web_contents()->GetPrimaryMainFrame(),
                                 pending_chooser_binding_, primary_nav_epoch_)) {
      pending_chooser_binding_ = {};
    }
  }

  void OnDownloadCreated(content::DownloadManager*, download::DownloadItem* item) override { TrackDownload(item, true); }
  void OnDownloadUpdated(content::DownloadManager*, download::DownloadItem* item) override { TrackDownload(item, false); }

 private:
  friend class content::WebContentsUserData<TabInterceptorHost>;

  struct PendingDialog {
    DialogClosedCallback callback;
    std::unique_ptr<base::OneShotTimer> timer;
  };

  explicit TabInterceptorHost(content::WebContents* contents)
      : content::WebContentsUserData<TabInterceptorHost>(*contents),
        content::WebContentsObserver(contents) { content::DevToolsAgentHost::AddObserver(this); }

  void EnsureDownloadNotifier() {
    if (policy_.download.mode == DownloadPolicyMode::kOff) {
      download_notifier_.reset();
      return;
    }
    if (!web_contents() || !web_contents()->GetBrowserContext()) return;
    if (policy_.download.mode == DownloadPolicyMode::kRedirect ||
        policy_.download.mode == DownloadPolicyMode::kCancel) {
      EnsureAgentDownloadDelegate(web_contents()->GetBrowserContext());
    }
    if (download_notifier_) return;
    if (auto* manager = web_contents()->GetBrowserContext()->GetDownloadManager()) {
      download_notifier_ =
          std::make_unique<download::AllDownloadItemNotifier>(manager, this);
    }
  }

  bool QueuesDialogs() {
    return policy_.dialog.Queues(content::DevToolsAgentHost::IsDebuggerAttached(web_contents()));
  }

  void EvictAnsweredDialogIfFull() {
    if (dialogs_.size() < kMaxCapturedDialogs) return;
    for (auto it = dialogs_.begin(); it != dialogs_.end(); ++it) {
      if (it->answered) { dialogs_.erase(it); return; }
    }
  }

  void HandleDialog(std::string kind,
                    std::string message,
                    std::string default_prompt,
                    std::string url,
                    DialogClosedCallback callback) {
    const int64_t id = next_dialog_id_++;
    CapturedDialog entry;
    entry.id = id;
    entry.kind = std::move(kind);
    entry.message = ClipUtf8Text(message, kMaxCapturedDialogTextBytes);
    entry.default_prompt =
        ClipUtf8Text(default_prompt, kMaxCapturedDialogTextBytes);
    entry.url = ClipUtf8Text(url, kMaxCapturedDialogTextBytes);
    EvictAnsweredDialogIfFull();
    if (!QueuesDialogs()) {
      entry.answered = true;
      entry.accepted = policy_.dialog.accept;
      entry.prompt_text =
          ClipUtf8Text(policy_.dialog.prompt_text, kMaxCapturedDialogTextBytes);
      entry.resolution = "auto";
      dialogs_.push_back(std::move(entry));
      std::move(callback).Run(policy_.dialog.accept,
                              base::UTF8ToUTF16(policy_.dialog.prompt_text));
      return;
    }
    if (pending_.size() >= kMaxPendingDialogs) {
      entry.answered = true;
      entry.accepted = false;
      entry.resolution = "queue_full";
      dialogs_.push_back(std::move(entry));
      std::move(callback).Run(false, std::u16string());
      return;
    }
    dialogs_.push_back(std::move(entry));
    auto timer = std::make_unique<base::OneShotTimer>();
    timer->Start(FROM_HERE, base::Milliseconds(policy_.dialog.timeout_ms),
                 base::BindOnce(&TabInterceptorHost::OnDialogTimeout,
                                weak_factory_.GetWeakPtr(), id));
    pending_[id] = PendingDialog{std::move(callback), std::move(timer)};
  }

  void OnDialogTimeout(int64_t id) { EndDialog(id, false, {}, {}, "timeout"); }

  bool EndDialog(int64_t id, bool accept, const std::string& page_text,
                 const std::string& kept_text, const char* resolution) {
    auto it = pending_.find(id);
    if (it == pending_.end()) return false;
    PendingDialog pending = std::move(it->second);
    pending_.erase(it);
    pending.timer->Stop();
    MarkAnswered(id, accept, ClipUtf8Text(kept_text, kMaxCapturedDialogTextBytes), resolution);
    if (pending.callback) std::move(pending.callback).Run(accept, base::UTF8ToUTF16(page_text));
    return true;
  }

  void CancelAllPendingDialogs(const char* reason) {
    auto pending = std::move(pending_);
    pending_.clear();
    for (auto& [id, entry] : pending) {
      if (entry.timer) entry.timer->Stop();
      MarkAnswered(id, false, std::string(), reason);
    }
    for (auto& [id, entry] : pending) {
      if (entry.callback) std::move(entry.callback).Run(false, std::u16string());
    }
  }

  void MarkAnswered(int64_t id, bool accepted, const std::string& prompt_text,
                    const char* resolution) {
    for (CapturedDialog& d : dialogs_) {
      if (d.id == id) {
        d.answered = true;
        d.accepted = accepted;
        d.prompt_text = prompt_text;
        d.resolution = resolution;
        return;
      }
    }
  }

  void TrackDownload(download::DownloadItem* item, bool created) {
    if (!item || policy_.download.mode == DownloadPolicyMode::kOff ||
        content::DownloadItemUtils::GetWebContents(item) != web_contents()) {
      return;
    }
    if (created && policy_.download.mode == DownloadPolicyMode::kCancel) {
      item->Cancel(false);
    }
    CapturedDownload record;
    record.guid = item->GetGuid();
    record.url = item->GetURL().spec();
    record.filename = item->GetSuggestedFilename().empty()
                          ? PathToUTF8(item->GetTargetFilePath().BaseName())
                          : item->GetSuggestedFilename();
    record.state = DownloadStateName(*item);
    record.path = PathToUTF8(item->GetTargetFilePath());
    record.bytes_received = item->GetReceivedBytes();
    if (item->GetLastReason() != download::DOWNLOAD_INTERRUPT_REASON_NONE) {
      record.error =
          download::DownloadInterruptReasonToString(item->GetLastReason());
    }
    for (CapturedDownload& existing : downloads_) {
      if (existing.guid == record.guid) {
        existing = std::move(record);
        return;
      }
    }
    if (downloads_.size() >= kMaxCapturedDownloads) downloads_.pop_front();
    downloads_.push_back(std::move(record));
  }

  TabInterceptorPolicy policy_;
  InterceptorPolicyGate policy_gate_;
  ArmedFileChooserBinding armed_chooser_;
  ArmedFileChooserBinding pending_chooser_binding_;
  uint64_t pending_chooser_seq_ = 0;
  uint64_t primary_nav_epoch_ = 1;
  int64_t next_dialog_id_ = 1;
  std::deque<CapturedDialog> dialogs_;
  std::map<int64_t, PendingDialog> pending_;
  std::deque<CapturedDownload> downloads_;
  std::unique_ptr<download::AllDownloadItemNotifier> download_notifier_;
  base::WeakPtrFactory<TabInterceptorHost> weak_factory_{this};
  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(TabInterceptorHost);

content::JavaScriptDialogManager* AgentJavaScriptDialogManagerHook(
    content::WebContents* source) {
  TabInterceptorHost* host = TabInterceptorHost::MaybeFor(source);
  return host && host->DialogActive() ? host : nullptr;
}

bool AgentFileChooserHook(content::RenderFrameHost* frame,
                          scoped_refptr<content::FileSelectListener>* listener,
                          const blink::mojom::FileChooserParams& params) {
  content::WebContents* contents =
      frame ? content::WebContents::FromRenderFrameHost(frame) : nullptr;
  TabInterceptorHost* host = TabInterceptorHost::MaybeFor(contents);
  return host && host->HandleFileChooser(frame, listener, params);
}

bool AgentAllowsBackgroundFileChooserHook(content::WebContents* contents) {
  TabInterceptorHost* host = TabInterceptorHost::MaybeFor(contents);
  return host && host->FileChooserActive();
}

thread_local content::WebContents* g_agent_ignoring_contents = nullptr;

bool AgentSuppressPermissionEmbargoHook(content::WebContents* contents) {
  return contents && contents == g_agent_ignoring_contents;
}

}

ScopedAgentPermissionIgnore::ScopedAgentPermissionIgnore(content::WebContents* contents)
    : previous_(g_agent_ignoring_contents) { g_agent_ignoring_contents = contents; }

ScopedAgentPermissionIgnore::~ScopedAgentPermissionIgnore() { g_agent_ignoring_contents = previous_; }

void InstallCliTabInterceptors() {
  g_ardia_agent_javascript_dialog_manager = &AgentJavaScriptDialogManagerHook;
  g_ardia_agent_file_chooser = &AgentFileChooserHook;
  g_ardia_agent_allows_background_file_chooser = &AgentAllowsBackgroundFileChooserHook;
  g_ardia_agent_suppress_permission_embargo = &AgentSuppressPermissionEmbargoHook;
}

void EnsureOwnedTabInterceptors(content::WebContents* contents) {
  TabInterceptorHost::MaybeFor(contents);
}

DownloadTargetResolution ResolveTabDownloadTarget(
    content::WebContents* contents) {
  TabInterceptorHost* host = TabInterceptorHost::MaybeFor(contents);
  return host ? ResolveAgentDownloadTarget(host->policy().download)
              : DownloadTargetResolution();
}

std::optional<bool> EvaluateAgentPermissionDecision(
    content::WebContents* contents,
    const std::vector<std::string_view>& kinds) {
  TabInterceptorHost* host = TabInterceptorHost::MaybeFor(contents);
  if (!host || !host->PermissionActive()) return std::nullopt;
  return host->AllowsPermissionKinds(kinds);
}

bool PrepareTabInterceptorsPatch(content::WebContents* contents,
                                 const base::DictValue& args,
                                 std::vector<std::string>* files_to_check,
                                 std::string* dir_to_check,
                                 uint64_t* request_seq,
                                 std::string* error) {
  TabInterceptorHost* existing = TabInterceptorHost::FromWebContents(contents);
  TabInterceptorPolicy next =
      existing ? existing->policy()
               : (IsCliOwnedTab(contents) ? OwnedTabDefaultInterceptorPolicy()
                                          : TabInterceptorPolicy());
  if (!ParseInterceptorPolicyPatch(args, &next, false, error)) return false;
  if (files_to_check) {
    if (const base::DictValue* fc = args.FindDict("fileChooser");
        fc && fc->FindList("files"))
      *files_to_check = next.file_chooser.files;
  }
  if (dir_to_check) {
    if (const base::DictValue* dl = args.FindDict("downloads");
        dl && dl->FindString("directory"))
      *dir_to_check = next.download.directory;
  }
  TabInterceptorHost* host = TabInterceptorHost::GetOrCreateForPolicy(contents);
  if (request_seq)
    *request_seq = host->BeginPolicyUpdate(next.file_chooser.mode == FileChooserPolicyMode::kFiles);
  return true;
}

bool IsCurrentTabInterceptorSeq(content::WebContents* contents, uint64_t request_seq) {
  TabInterceptorHost* host = TabInterceptorHost::FromWebContents(contents);
  return host && host->IsCurrentPolicySeq(request_seq);
}

base::expected<base::DictValue, std::string> CommitTabInterceptors(
    content::WebContents* contents, const base::DictValue& args, uint64_t expected_seq) {
  TabInterceptorHost* host = TabInterceptorHost::FromWebContents(contents);
  if (!host || !host->IsCurrentPolicySeq(expected_seq))
    return base::unexpected("superseded by newer interceptor update");
  TabInterceptorPolicy next = host->policy();
  std::string error;
  if (!ParseInterceptorPolicyPatch(args, &next, false, &error))
    return base::unexpected(std::move(error));
  if (next.file_chooser.mode == FileChooserPolicyMode::kFiles &&
      !host->PendingFileChooserOriginMatches(expected_seq))
    return base::unexpected("the page navigated before fileChooser.files could be armed");
  host->SetPolicy(std::move(next));
  return host->Snapshot();
}

base::expected<base::DictValue, std::string> GetTabInterceptors(
    content::WebContents* contents) {
  if (auto* host = TabInterceptorHost::MaybeFor(contents)) return host->Snapshot();
  base::DictValue empty;
  empty.Set("policy", SerializeInterceptorPolicy(TabInterceptorPolicy()));
  empty.Set("dialogs", base::ListValue());
  empty.Set("downloads", base::ListValue());
  empty.Set("pendingDialogs", 0);
  return empty;
}

base::expected<base::DictValue, std::string> AnswerTabDialog(
    content::WebContents* contents,
    int64_t id,
    bool accept,
    const std::string& prompt_text) {
  auto* host = TabInterceptorHost::MaybeFor(contents);
  if (!host) return base::unexpected("no pending dialog on this tab");
  std::string error;
  if (!host->AnswerDialog(id, accept, prompt_text, &error))
    return base::unexpected(std::move(error));
  return host->Snapshot();
}

}
