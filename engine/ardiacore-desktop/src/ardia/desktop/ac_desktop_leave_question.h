#ifndef ARDIA_DESKTOP_AC_DESKTOP_LEAVE_QUESTION_H_
#define ARDIA_DESKTOP_AC_DESKTOP_LEAVE_QUESTION_H_

#include <string>

#include "base/functional/callback.h"
#include "base/memory/weak_ptr.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "content/public/browser/javascript_dialog_manager.h"
#include "content/public/browser/weak_document_ptr.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"

namespace ardia::desktop {

class DesktopLeaveQuestion
    : public content::WebContentsUserData<DesktopLeaveQuestion>,
      public content::WebContentsObserver,
      public content::JavaScriptDialogManager {
 public:
  DesktopLeaveQuestion(const DesktopLeaveQuestion&) = delete;
  DesktopLeaveQuestion& operator=(const DesktopLeaveQuestion&) = delete;
  ~DesktopLeaveQuestion() override;

  static bool PageWantsToAsk(content::WebContents* contents);
  static void Ask(content::WebContents* contents,
                  base::OnceCallback<void(bool leave)> answer);
  static bool Asking(content::WebContents* contents);
  static bool TakeApproval(content::WebContents* contents);
  static void CloseWhenAnswered(content::WebContents* contents,
                                base::OnceClosure close);
  static content::JavaScriptDialogManager* DialogManagerFor(
      content::WebContents* contents);
  static bool OnlyAnswered(content::WebContents* contents);
  static bool HoldsClose(content::WebContents* contents);

  void RunJavaScriptDialog(content::WebContents* contents,
                           content::RenderFrameHost* frame,
                           content::JavaScriptDialogType type,
                           const std::u16string& message,
                           const std::u16string& default_prompt,
                           DialogClosedCallback callback,
                           bool* did_suppress_message) override;
  void RunBeforeUnloadDialog(content::WebContents* contents,
                             content::RenderFrameHost* frame,
                             bool is_reload,
                             DialogClosedCallback callback) override;
  bool HandleJavaScriptDialog(content::WebContents* contents,
                              bool accept,
                              const std::u16string* prompt_override) override;
  void CancelDialogs(content::WebContents* contents, bool reset_state) override;

  void BeforeUnloadFired(bool proceed) override;
  void DidFinishNavigation(content::NavigationHandle* handle) override;
  void OnVisibilityChanged(content::Visibility visibility) override;
  void PrimaryMainFrameRenderProcessGone(
      base::TerminationStatus status) override;

 private:
  friend class content::WebContentsUserData<DesktopLeaveQuestion>;

  explicit DesktopLeaveQuestion(content::WebContents* contents);

  void Start(base::OnceCallback<void(bool)> answer);
  void Answer(bool leave);
  void Forget();
  void ShowWaitingDialog();
  void DropWaitingDialog();

  base::OnceCallback<void(bool)> answer_;
  base::OnceClosure close_when_answered_;
  bool only_answered_ = false;
  int generation_ = 0;
  base::TimeTicks approved_until_;
  content::WeakDocumentPtr waiting_frame_;
  bool waiting_is_reload_ = false;
  DialogClosedCallback waiting_callback_;
  base::OneShotTimer waiting_timer_;
  base::WeakPtrFactory<DesktopLeaveQuestion> weak_factory_{this};

  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

void InstallDesktopLeaveQuestion();

}

#endif
