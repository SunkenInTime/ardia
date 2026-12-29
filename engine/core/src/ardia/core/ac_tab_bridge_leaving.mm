#include "ardia/core/ac_browser.h"

#include "content/public/browser/browser_thread.h"
#include "content/public/browser/dedicated_worker_service.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/render_process_host.h"
#include "content/public/browser/storage_partition.h"

namespace ardiacore {

namespace {

class DedicatedWorkers final : public content::DedicatedWorkerService::Observer {
 public:
  explicit DedicatedWorkers(content::ChildProcessId host) : host_(host) {}

  void OnWorkerCreated(const blink::DedicatedWorkerToken&,
                       content::ChildProcessId host,
                       const url::Origin&,
                       content::DedicatedWorkerCreator) override {
    found_ |= host == host_;
  }
  void OnBeforeWorkerDestroyed(const blink::DedicatedWorkerToken&,
                               content::DedicatedWorkerCreator) override {}
  void OnFinalResponseURLDetermined(const blink::DedicatedWorkerToken&,
                                    const GURL&) override {}

  bool found() const { return found_; }

 private:
  const content::ChildProcessId host_;
  bool found_ = false;
};

bool OwnsOnlyPage(content::RenderProcessHost* host,
                  content::RenderFrameHost* main) {
  if (!host->IsReady() || host->IsBlocked() || host->AreRefCountsDisabled()) {
    return false;
  }
  int owned = 0;
  host->ForEachRenderFrameHost([&](content::RenderFrameHost* frame) {
    if (frame->IsActive() && frame->GetMainFrame() == main) {
      ++owned;
    }
  });
  if (!owned || owned != host->GetRenderFrameHostCount()) {
    return false;
  }
  auto* partition = host->GetStoragePartition();
  auto* service = partition ? partition->GetDedicatedWorkerService() : nullptr;
  if (!service) {
    return false;
  }
  DedicatedWorkers workers(host->GetID());
  service->AddObserver(&workers);
  service->EnumerateDedicatedWorkers(&workers);
  service->RemoveObserver(&workers);
  return !workers.found();
}

}

void TabBridge::EndSilentPage(int document) {
  DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
  auto* main = leave_document_.AsRenderFrameHostIfValid();
  if (!leave_answer_ || document != document_commits_ ||
      base::TimeTicks::Now() < leave_deadline_ || !main ||
      main != web_contents()->GetPrimaryMainFrame() || !main->IsActive() ||
      !main->IsRenderFrameLive()) {
    return;
  }
  auto* host = main->GetProcess();
  if (OwnsOnlyPage(host, main) && host->FastShutdownIfPossible(1, true)) {
    return;
  }
  silent_close_document_ = document;
  if (close_after_leave_ask_) {
    CloseAfterLeaveAsk();
  }
}

void TabBridge::CloseAfterLeaveAsk() {
  close_after_leave_ask_ = true;
  if (silent_close_document_ && !silent_close_timer_.IsRunning()) {
    silent_close_timer_.Start(FROM_HERE, kCloseStepDeadline, this,
                              &TabBridge::FinishSilentClose);
  }
}

void TabBridge::FinishSilentClose() {
  auto* main = leave_document_.AsRenderFrameHostIfValid();
  if (!close_after_leave_ask_ || !leave_answer_ ||
      silent_close_document_ != document_commits_ || !main ||
      main != web_contents()->GetPrimaryMainFrame() || !main->IsActive()) {
    return;
  }
  close_after_leave_ask_ = false;
  AnswerLeaveAsk(false);
  EnforceCloseDeadline(false);
}

}
