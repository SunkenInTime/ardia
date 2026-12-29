#include "ardia/desktop/ac_desktop_extension_requests.h"

#include <memory>
#include <optional>
#include <utility>

#include "ardia/core/ac_hooks.h"
#include "ardia/desktop/ac_desktop_extension_view_policy.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/callback_list.h"
#include "base/functional/bind.h"
#include "base/functional/callback.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/ui/browser_window/public/browser_collection_observer.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/global_browser_collection.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/web_contents.h"
#include "extensions/common/extension.h"

namespace ardia::desktop {

namespace {

constexpr base::TimeDelta kPopupWait = base::Seconds(10);

WindowOfBrowser g_window_of = nullptr;

DesktopBridgeEventEmitter& Emitter() {
  static base::NoDestructor<DesktopBridgeEventEmitter> emit;
  return *emit;
}

DesktopQuestion& Ask() {
  static base::NoDestructor<DesktopQuestion> ask;
  return *ask;
}

ExtensionPopupRequests<ShowPopupCallback>& Requests() {
  static base::NoDestructor<ExtensionPopupRequests<ShowPopupCallback>> requests;
  return *requests;
}

void EndExtensionPopup(int request);

class PopupWait : public BrowserCollectionObserver {
 public:
  PopupWait(int request, tabs::TabInterface* tab)
      : request_(request),
        tab_inserted_(tab->RegisterDidInsert(
            base::BindRepeating([](tabs::TabInterface* inserted) {
              EndExtensionPopupOfMovedTab(
                  inserted->GetBrowserWindowInterface());
            }))),
        tab_deleted_(tab->RegisterWillDetach(base::BindRepeating(
            [](int ended, tabs::TabInterface*,
               tabs::TabInterface::DetachReason reason) {
              if (reason == tabs::TabInterface::DetachReason::kDelete) {
                EndExtensionPopup(ended);
              }
            },
            request))) {
    observation_.Observe(GlobalBrowserCollection::GetInstance());
    timeout_.Start(FROM_HERE, kPopupWait,
                   base::BindOnce(&AnswerExtensionPopup, request, nullptr));
  }

  void OnBrowserClosed(BrowserWindowInterface* browser) override {
    if (browser == Requests().browser()) {
      EndExtensionPopup(request_);
    }
  }

  base::OnceClosure close_popup;

 private:
  const int request_;
  base::CallbackListSubscription tab_inserted_;
  base::CallbackListSubscription tab_deleted_;
  base::OneShotTimer timeout_;
  base::ScopedObservation<GlobalBrowserCollection, BrowserCollectionObserver>
      observation_{this};
};

std::unique_ptr<PopupWait>& Wait() {
  static base::NoDestructor<std::unique_ptr<PopupWait>> wait;
  return *wait;
}

void EndExtensionPopup(int request) {
  base::OnceClosure close = std::move(Wait()->close_popup);
  AnswerExtensionPopup(request, nullptr);
  if (close) {
    std::move(close).Run();
  }
}

std::optional<bool> OpenActionPopup(BrowserWindowInterface& browser,
                                    const extensions::Extension& extension,
                                    ShowPopupCallback& callback,
                                    std::string* error) {
  tabs::TabInterface* tab = browser.GetActiveTabInterface();
  content::WebContents* contents = tab ? tab->GetContents() : nullptr;
  DesktopTabObserver* page =
      contents ? DesktopTabObserver::FromWebContents(contents) : nullptr;
  const std::string key = page ? page->key() : std::string();
  const std::optional<std::string> taken = Ask().Run(
      base::DictValue()
          .Set("question", "extensionActionPopup")
          .Set("tab", key)
          .Set("payload",
               base::DictValue().Set("extensionId", extension.id())));
  if (taken != "true") {
    return std::nullopt;
  }
  ShowPopupCallback replaced;
  const std::optional<int> request =
      Requests().Begin(key, &browser, g_window_of(&browser), extension.id(),
                       callback, replaced);
  if (!request) {
    return std::nullopt;
  }
  base::OnceClosure close =
      Wait() ? std::move(Wait()->close_popup) : base::OnceClosure();
  Wait() = std::make_unique<PopupWait>(*request, tab);
  Emitter().Run(base::DictValue()
                    .Set("event", "extensionActionPopup")
                    .Set("key", key)
                    .Set("popup", base::DictValue()
                                      .Set("extensionId", extension.id())
                                      .Set("request", *request)));
  if (replaced) {
    std::move(replaced).Run(nullptr);
  }
  if (close) {
    std::move(close).Run();
  }
  return true;
}

}

void InstallDesktopExtensionRequests(DesktopBridgeEventEmitter emit,
                                     DesktopQuestion ask,
                                     WindowOfBrowser window_of) {
  Emitter() = std::move(emit);
  Ask() = std::move(ask);
  g_window_of = window_of;
  g_ardia_open_action_popup = &OpenActionPopup;
}

void UninstallDesktopExtensionRequests() {
  if (g_ardia_open_action_popup == &OpenActionPopup) {
    g_ardia_open_action_popup = nullptr;
  }
  Emitter().Reset();
  Ask().Reset();
  AnswerExtensionPopup(Requests().current(), nullptr);
}

bool IsExtensionPopupWaiting(int request,
                             const BrowserWindowInterface* browser,
                             const std::string& extension_id) {
  return Requests().IsWaiting(request, browser, g_window_of(browser),
                              extension_id);
}

void CloseExtensionPopupIfTabMoves(int request, base::OnceClosure close) {
  if (request != 0 && request == Requests().current()) {
    Wait()->close_popup = std::move(close);
  }
}

void EndExtensionPopupOfMovedTab(BrowserWindowInterface* browser) {
  if (Requests().current() == 0) {
    return;
  }
  const TabStripModel* tabs = browser->GetTabStripModel();
  for (int index = 0; index < tabs->count(); ++index) {
    const DesktopTabObserver* page =
        DesktopTabObserver::FromWebContents(tabs->GetWebContentsAt(index));
    const int moved =
        page ? Requests().Move(page->key(), browser, g_window_of(browser)) : 0;
    if (moved != 0) {
      EndExtensionPopup(moved);
      return;
    }
  }
}

void EndExtensionPopupOfClosedTab(const std::string& key) {
  if (const int closed = Requests().RequestOf(key)) {
    EndExtensionPopup(closed);
  }
}

void AnswerExtensionPopup(int request, extensions::ExtensionHost* shown) {
  std::optional<ShowPopupCallback> answer = Requests().Finish(request);
  if (!answer) {
    return;
  }
  Wait().reset();
  if (*answer) {
    std::move(*answer).Run(shown);
  }
}

}
