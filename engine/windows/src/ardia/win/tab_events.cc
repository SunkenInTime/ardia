#include "ardia/win/tab_events.h"

#include <utility>

#include "content/public/browser/web_contents.h"

namespace ardia_win {

WEB_CONTENTS_USER_DATA_KEY_IMPL(TabEvents);

TabEvents::TabEvents(content::WebContents* contents)
    : content::WebContentsUserData<TabEvents>(*contents) {}

TabEvents::~TabEvents() = default;

void TabEvents::Attach(content::WebContents* contents) {
  if (contents) {
    CreateForWebContents(contents);
  }
}

double TabEvents::ZoomFactor(content::WebContents* contents) {
  return ardia::desktop::DesktopTabObserver::ZoomFactor(contents);
}

bool TabEvents::frozen() {
  ardia::desktop::DesktopTabObserver* current = observer();
  return current && current->frozen();
}

void TabEvents::set_frozen(bool frozen) {
  if (ardia::desktop::DesktopTabObserver* current = observer()) {
    current->set_frozen(frozen);
  }
}

void TabEvents::SendZoom(bool user) {
  if (auto* current = observer()) {
    current->SendZoom(user);
  }
}

ardia::desktop::DesktopTabObserver* TabEvents::observer() {
  return ardia::desktop::DesktopTabObserver::FromWebContents(&GetWebContents());
}

}
