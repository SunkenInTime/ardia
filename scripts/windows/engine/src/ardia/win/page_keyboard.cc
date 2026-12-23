#include "ardia/win/page_keyboard.h"

#include "components/web_modal/web_contents_modal_dialog_manager.h"
#include "content/public/browser/render_process_host.h"
#include "content/public/browser/render_widget_host.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/web_contents.h"
#include "ui/aura/window.h"
#include "ui/aura/window_tree_host.h"
#include "ui/base/ime/input_method.h"

namespace ardia_win {

bool TellPageItHasTheKeyboard(content::WebContents* contents) {
  content::RenderWidgetHostView* view =
      contents ? contents->GetRenderWidgetHostView() : nullptr;
  if (!view || !view->HasFocus()) {
    return false;
  }
  auto* dialogs =
      web_modal::WebContentsModalDialogManager::FromWebContents(contents);
  if (dialogs && dialogs->IsDialogActive()) {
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
