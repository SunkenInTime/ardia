#include "ardia/desktop/ac_desktop_swipe_back.h"

#include <utility>

#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/no_destructor.h"
#include "content/public/browser/web_contents.h"

extern bool (*g_ardia_swipe_back)(content::WebContents* contents, bool go);

namespace ardia::desktop {

namespace {

DesktopQuestion& Ask() {
  static base::NoDestructor<DesktopQuestion> ask;
  return *ask;
}

bool SwipeBack(content::WebContents* contents, bool go) {
  DesktopTabObserver* tab =
      contents ? DesktopTabObserver::FromWebContents(contents) : nullptr;
  if (!tab || tab->key().empty()) {
    return false;
  }
  base::DictValue question;
  question.Set("question", "swipeBack");
  question.Set("tab", tab->key());
  question.Set("go", go);
  return Ask().Run(question) == "true";
}

}

void InstallDesktopSwipeBack(DesktopQuestion ask) {
  Ask() = std::move(ask);
  g_ardia_swipe_back = &SwipeBack;
}

}
