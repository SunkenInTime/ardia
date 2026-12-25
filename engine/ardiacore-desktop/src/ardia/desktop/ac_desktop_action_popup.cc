#include "ardia/desktop/ac_desktop_action_popup.h"

#include <cstdint>
#include <optional>
#include <utility>

#include "ardia/core/ac_hooks.h"
#include "ardia/desktop/ac_desktop_action_popup_policy.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "base/values.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/web_contents.h"
#include "extensions/common/extension.h"

namespace ardia::desktop {

namespace {

constexpr base::TimeDelta kPopupOpensWithin = base::Seconds(10);

DesktopBridgeEventEmitter& Emitter() {
  static base::NoDestructor<DesktopBridgeEventEmitter> emitter;
  return *emitter;
}

PendingActionPopup<ShowPopupCallback>& Pending() {
  static base::NoDestructor<PendingActionPopup<ShowPopupCallback>> pending;
  return *pending;
}

void Fail(std::optional<ShowPopupCallback> shown) {
  if (shown && *shown) {
    std::move(*shown).Run(nullptr);
  }
}

std::optional<bool> OpenActionPopup(BrowserWindowInterface& browser,
                                    const extensions::Extension& extension,
                                    ShowPopupCallback& callback,
                                    std::string* error) {
  tabs::TabInterface* tab = browser.GetActiveTabInterface();
  content::WebContents* contents = tab ? tab->GetContents() : nullptr;
  DesktopTabObserver* observer =
      contents ? DesktopTabObserver::FromWebContents(contents) : nullptr;
  if (!Emitter() || !observer || observer->key().empty()) {
    return std::nullopt;
  }
  Fail(Pending().Expect(extension.id(), std::move(callback)));
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
      FROM_HERE,
      base::BindOnce([](uint64_t turn) { Fail(Pending().Expire(turn)); },
                     Pending().turn()),
      kPopupOpensWithin);
  base::DictValue popup;
  popup.Set("extensionId", extension.id());
  base::DictValue event;
  event.Set("event", "extensionActionPopup");
  event.Set("key", observer->key());
  event.Set("popup", std::move(popup));
  Emitter().Run(std::move(event));
  return true;
}

}

void InstallDesktopActionPopup(DesktopBridgeEventEmitter emit) {
  Emitter() = std::move(emit);
  g_ardia_open_action_popup = &OpenActionPopup;
}

void UninstallDesktopActionPopup() {
  g_ardia_open_action_popup = nullptr;
  Emitter().Reset();
  Fail(Pending().TakeAny());
}

ShowPopupCallback TakeDesktopActionPopup(const std::string& extension_id) {
  return Pending().Take(extension_id).value_or(ShowPopupCallback());
}

}
