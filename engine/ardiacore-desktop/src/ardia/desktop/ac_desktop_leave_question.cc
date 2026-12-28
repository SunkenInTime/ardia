#include "ardia/desktop/ac_desktop_leave_question.h"

#include <utility>

#include "ardia/desktop/ac_desktop_host_core.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/functional/bind.h"
#include "base/location.h"
#include "base/values.h"
#include "base/task/single_thread_task_runner.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/ui/browser.h"
#include "chrome/browser/ui/unload_controller.h"
#include "components/javascript_dialogs/tab_modal_dialog_manager.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"

extern content::JavaScriptDialogManager* (*g_ardia_leave_dialog_manager)(
    content::WebContents* contents);
extern bool (*g_ardia_leave_only_answered)(content::WebContents* contents);
extern bool (*g_ardia_leave_holds_close)(content::WebContents* contents);

namespace ardia::desktop {

namespace {

constexpr base::TimeDelta kApprovalLifetime = base::Seconds(5);
constexpr base::TimeDelta kLongestWaitForThePage = base::Seconds(1);
constexpr base::TimeDelta kLongestWaitForOtherFrames = base::Seconds(1);

bool ClosesWithItsWindow(content::WebContents* contents) {
  Browser* browser = DesktopHostCore::BrowserOf(contents);
  return browser_shutdown::IsTryingToQuit() ||
         (browser &&
          UnloadController::From(browser)->is_attempting_to_close_browser());
}

bool AlreadyCloses(content::WebContents* contents) {
  DesktopTabObserver* tab = DesktopTabObserver::FromWebContents(contents);
  return tab && tab->closing_after_unload();
}

}

DesktopLeaveQuestion::DesktopLeaveQuestion(content::WebContents* contents)
    : content::WebContentsUserData<DesktopLeaveQuestion>(*contents),
      content::WebContentsObserver(contents) {}

DesktopLeaveQuestion::~DesktopLeaveQuestion() {
  Answer(true);
  DropWaitingDialog();
}

bool DesktopLeaveQuestion::PageWantsToAsk(content::WebContents* contents) {
  return contents && (Asking(contents) || (!AlreadyCloses(contents) &&
                                           contents->NeedToFireBeforeUnload()));
}

void DesktopLeaveQuestion::Ask(content::WebContents* contents,
                               base::OnceCallback<void(bool)> answer) {
  if (Asking(contents) || ClosesWithItsWindow(contents)) {
    std::move(answer).Run(false);
    return;
  }
  if (!PageWantsToAsk(contents)) {
    std::move(answer).Run(true);
    return;
  }
  GetOrCreateForWebContents(contents)->Start(std::move(answer));
}

bool DesktopLeaveQuestion::Asking(content::WebContents* contents) {
  DesktopLeaveQuestion* question = contents ? FromWebContents(contents) : nullptr;
  return question && question->answer_;
}

bool DesktopLeaveQuestion::TakeApproval(content::WebContents* contents) {
  DesktopLeaveQuestion* question = FromWebContents(contents);
  return question &&
         base::TimeTicks::Now() <
             std::exchange(question->approved_until_, base::TimeTicks());
}

void DesktopLeaveQuestion::CloseWhenAnswered(content::WebContents* contents,
                                             base::OnceClosure close) {
  FromWebContents(contents)->close_when_answered_ = std::move(close);
}

content::JavaScriptDialogManager* DesktopLeaveQuestion::DialogManagerFor(
    content::WebContents* contents) {
  return Asking(contents) ? FromWebContents(contents) : nullptr;
}

bool DesktopLeaveQuestion::OnlyAnswered(content::WebContents* contents) {
  DesktopLeaveQuestion* question = FromWebContents(contents);
  return question && std::exchange(question->only_answered_, false) &&
         !AlreadyCloses(contents) && !ClosesWithItsWindow(contents);
}

bool DesktopLeaveQuestion::HoldsClose(content::WebContents* contents) {
  return Asking(contents) && !ClosesWithItsWindow(contents);
}

void DesktopLeaveQuestion::Start(base::OnceCallback<void(bool)> answer) {
  waiting_timer_.Stop();
  answer_ = std::move(answer);
  only_answered_ = false;
  approved_until_ = base::TimeTicks();
  web_contents()->DispatchBeforeUnload(false);
}

void DesktopLeaveQuestion::BeforeUnloadFired(bool proceed) {
  if (!answer_) {
    return;
  }
  only_answered_ = true;
  approved_until_ = proceed ? base::TimeTicks::Now() + kApprovalLifetime
                            : base::TimeTicks();
  Answer(proceed);
}

void DesktopLeaveQuestion::Answer(bool leave) {
  if (!answer_) {
    return;
  }
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE,
      base::BindOnce(
          [](base::WeakPtr<DesktopLeaveQuestion> question, int generation,
             base::OnceCallback<void(bool)> answer, base::OnceClosure close,
             bool leave) {
            const bool stale = question && question->generation_ != generation;
            std::move(answer).Run(leave && !stale);
            if (close && leave && !stale) {
              std::move(close).Run();
            }
          },
          weak_factory_.GetWeakPtr(), generation_, std::move(answer_),
          std::move(close_when_answered_), leave));
}

void DesktopLeaveQuestion::Forget() {
  only_answered_ = false;
  approved_until_ = base::TimeTicks();
  Answer(false);
  ++generation_;
}

void DesktopLeaveQuestion::DidFinishNavigation(
    content::NavigationHandle* handle) {
  if (handle->IsInPrimaryMainFrame() && handle->HasCommitted() &&
      !handle->IsSameDocument()) {
    Forget();
  }
}

void DesktopLeaveQuestion::PrimaryMainFrameRenderProcessGone(
    base::TerminationStatus) {
  Answer(true);
  DropWaitingDialog();
}

void DesktopLeaveQuestion::RunJavaScriptDialog(
    content::WebContents* contents,
    content::RenderFrameHost* frame,
    content::JavaScriptDialogType type,
    const std::u16string& message,
    const std::u16string& default_prompt,
    DialogClosedCallback callback,
    bool* did_suppress_message) {
  javascript_dialogs::TabModalDialogManager::FromWebContents(contents)
      ->RunJavaScriptDialog(contents, frame, type, message, default_prompt,
                            std::move(callback), did_suppress_message);
}

void DesktopLeaveQuestion::RunBeforeUnloadDialog(
    content::WebContents* contents,
    content::RenderFrameHost* frame,
    bool is_reload,
    DialogClosedCallback callback) {
  DropWaitingDialog();
  waiting_frame_ = frame->GetWeakDocumentPtr();
  waiting_is_reload_ = is_reload;
  waiting_callback_ = std::move(callback);
  if (contents->GetVisibility() == content::Visibility::VISIBLE) {
    if (DesktopTabObserver* tab = DesktopTabObserver::FromWebContents(contents);
        tab && Asking(contents)) {
      tab->Send("asksToLeave", base::DictValue());
    }
    ShowWaitingDialog();
    return;
  }
  waiting_timer_.Start(FROM_HERE, kLongestWaitForThePage,
                       base::BindOnce(&DesktopLeaveQuestion::ShowWaitingDialog,
                                      base::Unretained(this)));
  if (DesktopTabObserver* tab = DesktopTabObserver::FromWebContents(contents)) {
    tab->Send("asksToLeave", base::DictValue());
  }
}

void DesktopLeaveQuestion::OnVisibilityChanged(content::Visibility visibility) {
  if (waiting_callback_ && visibility == content::Visibility::VISIBLE) {
    waiting_timer_.Start(
        FROM_HERE, base::TimeDelta(),
        base::BindOnce(&DesktopLeaveQuestion::ShowWaitingDialog,
                       base::Unretained(this)));
  }
}

void DesktopLeaveQuestion::ShowWaitingDialog() {
  waiting_timer_.Stop();
  if (!waiting_callback_) {
    return;
  }
  content::RenderFrameHost* frame = waiting_frame_.AsRenderFrameHostIfValid();
  if (!frame) {
    DropWaitingDialog();
    waiting_timer_.Start(FROM_HERE, kLongestWaitForOtherFrames,
                         base::BindOnce(&DesktopLeaveQuestion::Answer,
                                        base::Unretained(this), true));
    return;
  }
  javascript_dialogs::TabModalDialogManager::FromWebContents(web_contents())
      ->RunBeforeUnloadDialog(web_contents(), frame, waiting_is_reload_,
                              std::move(waiting_callback_));
}

void DesktopLeaveQuestion::DropWaitingDialog() {
  waiting_timer_.Stop();
  if (waiting_callback_) {
    std::move(waiting_callback_).Run(false, std::u16string());
  }
}

bool DesktopLeaveQuestion::HandleJavaScriptDialog(
    content::WebContents* contents,
    bool accept,
    const std::u16string* prompt_override) {
  if (waiting_callback_) {
    waiting_timer_.Stop();
    std::move(waiting_callback_).Run(accept, std::u16string());
    return true;
  }
  return javascript_dialogs::TabModalDialogManager::FromWebContents(contents)
      ->HandleJavaScriptDialog(contents, accept, prompt_override);
}

void DesktopLeaveQuestion::CancelDialogs(content::WebContents* contents,
                                         bool reset_state) {
  DropWaitingDialog();
  javascript_dialogs::TabModalDialogManager::FromWebContents(contents)
      ->CancelDialogs(contents, reset_state);
}

WEB_CONTENTS_USER_DATA_KEY_IMPL(DesktopLeaveQuestion);

void InstallDesktopLeaveQuestion() {
  g_ardia_leave_dialog_manager = &DesktopLeaveQuestion::DialogManagerFor;
  g_ardia_leave_only_answered = &DesktopLeaveQuestion::OnlyAnswered;
  g_ardia_leave_holds_close = &DesktopLeaveQuestion::HoldsClose;
}

}
