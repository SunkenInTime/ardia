#include "ardia/win/page_keyboard.h"

#include "components/javascript_dialogs/app_modal_dialog_queue.h"
#include "components/web_modal/web_contents_modal_dialog_manager.h"
#include "content/public/browser/render_process_host.h"
#include "content/public/browser/render_widget_host.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/web_contents.h"
#include "ui/aura/window.h"
#include "ui/aura/window_tree_host.h"
#include "ui/base/ime/input_method.h"
#include "ui/views/focus/focus_manager.h"
#include "ui/views/widget/widget.h"

namespace ardia_win {

namespace {

bool HasDialog(content::WebContents* contents) {
  auto* dialogs =
      web_modal::WebContentsModalDialogManager::FromWebContents(contents);
  return dialogs && dialogs->IsDialogActive();
}

}

bool GivePageFocusNothingHas(content::WebContents* contents) {
  content::RenderWidgetHostView* view =
      contents ? contents->GetRenderWidgetHostView() : nullptr;
  if (!view || HasDialog(contents) ||
      javascript_dialogs::AppModalDialogQueue::GetInstance()
          ->HasActiveDialog()) {
    return false;
  }
  content::RenderWidgetHost* page = view->GetRenderWidgetHost();
  views::Widget* window =
      views::Widget::GetTopLevelWidgetForNativeView(view->GetNativeView());
  views::FocusManager* focus = window ? window->GetFocusManager() : nullptr;
  if (!page || page->GetProcess()->IsBlocked() || !focus ||
      focus->GetFocusedView()) {
    return false;
  }
  contents->Focus();
  return true;
}

bool TellPageItHasTheKeyboard(content::WebContents* contents) {
  content::RenderWidgetHostView* view =
      contents ? contents->GetRenderWidgetHostView() : nullptr;
  if (!view || !view->HasFocus() || HasDialog(contents)) {
    return false;
  }
  content::RenderWidgetHost* page = view->GetRenderWidgetHost();
  aura::WindowTreeHost* window = view->GetNativeView()->GetHost();
  ui::InputMethod* typing = window ? window->GetInputMethod() : nullptr;
  if (!page || page->GetProcess()->IsBlocked() || !typing ||
      typing->GetTextInputClient()) {
    return false;
  }
  page->Focus();
  typing->SetFocusedTextInputClient(view->GetTextInputClient());
  return true;
}

}
