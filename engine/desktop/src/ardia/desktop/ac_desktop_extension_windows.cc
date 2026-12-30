#include "ardia/desktop/ac_desktop_extension_windows.h"

#include <algorithm>
#include <utility>

#include "ardia/desktop/ac_desktop_extension_windows_policy.h"
#include "base/functional/bind.h"
#include "base/location.h"
#include "base/strings/string_number_conversions.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/extensions/browser_extension_window_controller.h"
#include "chrome/browser/extensions/extension_tab_util.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/web_contents.h"

extern bool (*g_ardia_show_tab_for_extension)(content::WebContents*,
                                              base::OnceClosure);

namespace ardia::desktop {

namespace {

DesktopExtensionWindows* g_activations = nullptr;

namespace app_windows = extensions::ardia_app_windows;

constexpr const char* kWindowStates[] = {"normal", "maximized", "minimized",
                                         "fullscreen"};

std::string HandleText(uint64_t app_window) {
  return base::NumberToString(app_window);
}

std::string KnownState(const std::string* state) {
  if (state && std::find(std::begin(kWindowStates), std::end(kWindowStates),
                         *state) != std::end(kWindowStates)) {
    return *state;
  }
  return kWindowStates[0];
}

base::DictValue Ok() {
  base::DictValue result;
  result.Set("ok", true);
  return result;
}

}

DesktopExtensionWindows::DesktopExtensionWindows(
    DesktopExtensionWindowsDelegate& delegate)
    : delegate_(delegate) {}

DesktopExtensionWindows::~DesktopExtensionWindows() = default;

void DesktopExtensionWindows::Enable() {
  app_windows::Enable(this);
}

std::optional<base::DictValue> DesktopExtensionWindows::HandleWindowOp(
    const std::string& op,
    const base::DictValue& args,
    uint64_t app_window) {
  if (op == "extensionRequestFailed") {
    const std::string* request = args.FindString("request");
    const std::string* error = args.FindString("error");
    if (!request) {
      base::DictValue failure;
      failure.Set("error", "bad arguments");
      return failure;
    }
    app_windows::RequestFailed(*request, error ? *error : std::string());
    return Ok();
  }
  if (op == "extensionWindowClosing") {
    if (app_window == 0) {
      base::DictValue error;
      error.Set("error", "no window");
      return error;
    }
    app_windows::SetAppWindowClosing(app_window);
    return Ok();
  }
  if (op == "extensionWindow") {
    return Describe(args, app_window);
  }
  return std::nullopt;
}

base::DictValue DesktopExtensionWindows::Describe(const base::DictValue& args,
                                                  uint64_t app_window) {
  const base::ListValue* tabs = args.FindList("tabs");
  if (app_window == 0 || !tabs) {
    base::DictValue error;
    error.Set("error", "bad arguments");
    return error;
  }
  Report report;
  for (const base::Value& key : *tabs) {
    if (key.is_string()) {
      report.keys.push_back(key.GetString());
    }
  }
  report.focused = args.FindBool("focused").value_or(false);
  report.state = KnownState(args.FindString("state"));
  if (const std::string* active = args.FindString("active")) {
    report.active = *active;
  }
  report.pinned = static_cast<size_t>(
      std::max(0, args.FindInt("pinned").value_or(0)));
  report.size = gfx::Size(args.FindInt("widthDip").value_or(0),
                          args.FindInt("heightDip").value_or(0));
  if (report.focused) {
    ClearOtherFocus(app_window);
  }
  reports_[app_window] = std::move(report);
  std::vector<std::string> done;
  if (const base::ListValue* requests = args.FindList("done")) {
    for (const base::Value& request : *requests) {
      if (request.is_string()) {
        done.push_back(request.GetString());
      }
    }
  }
  Push(app_window, std::move(done));
  return Ok();
}

void DesktopExtensionWindows::Hosted(BrowserWindowInterface* browser) {
  app_windows::QuietWindow(
      extensions::BrowserExtensionWindowController::From(browser), false);
}

void DesktopExtensionWindows::TabShown(uint64_t app_window,
                                       content::WebContents* contents) {
  if (contents) {
    app_windows::TabShown(app_window,
                          extensions::ExtensionTabUtil::GetTabId(contents));
  }
}

void DesktopExtensionWindows::TabHidden(content::WebContents* contents) {
  if (contents) {
    app_windows::TabHidden(extensions::ExtensionTabUtil::GetTabId(contents));
  }
}

void DesktopExtensionWindows::KeyBound(const std::string& key) {
  for (const auto& [app_window, report] : reports_) {
    if (report.active == key ||
        std::find(report.keys.begin(), report.keys.end(), key) !=
            report.keys.end()) {
      Push(app_window);
    }
  }
  app_windows::MembershipChanged();
}

void DesktopExtensionWindows::WindowDetached(uint64_t app_window) {
  reports_.erase(app_window);
  app_windows::ForgetAppWindow(app_window);
}

void DesktopExtensionWindows::MembershipChanged() {
  app_windows::MembershipChanged();
}

void DesktopExtensionWindows::ClearOtherFocus(uint64_t app_window) {
  for (auto& [other, earlier] : reports_) {
    if (other != app_window) {
      earlier.focused = false;
    }
  }
}

void DesktopExtensionWindows::WindowActivated(uint64_t app_window) {
  ClearOtherFocus(app_window);
  app_windows::RememberActivation(app_window);
}

void DesktopExtensionWindows::FocusMoved() {
  std::vector<uint64_t> described;
  for (const auto& [app_window, report] : reports_) {
    described.push_back(app_window);
  }
  for (uint64_t app_window : described) {
    Push(app_window);
  }
}

void DesktopExtensionWindows::TakeActivations() {
  g_activations = this;
  g_ardia_show_tab_for_extension = [](content::WebContents* contents,
                                      base::OnceClosure shown) {
    return g_activations && g_activations->Activate(contents, std::move(shown));
  };
}

void DesktopExtensionWindows::TabPlaced(const std::string& key) {
  Answer(shows_.Shown(key));
}

void DesktopExtensionWindows::StopActivations() {
  g_ardia_show_tab_for_extension = nullptr;
  g_activations = nullptr;
  Answer(shows_.Stop());
}

bool DesktopExtensionWindows::Activate(content::WebContents* contents,
                                       base::OnceClosure shown) {
  ::tabs::TabInterface* tab =
      contents ? ::tabs::TabInterface::MaybeGetFromContents(contents) : nullptr;
  BrowserWindowInterface* browser =
      tab ? tab->GetBrowserWindowInterface() : nullptr;
  if (!browser || !delegate_->HostsBrowser(browser)) {
    return false;
  }
  const std::string key =
      delegate_->KeyOfTab(extensions::ExtensionTabUtil::GetTabId(contents));
  if (key.empty()) {
    return false;
  }
  const auto asked =
      shows_.Ask(delegate_->ParentOfBrowser(browser), key,
                 delegate_->KeyShownIn(browser), std::move(shown));
  if (!asked) {
    return false;
  }
  delegate_->EmitToApp("bridge", base::DictValue()
                                     .Set("event", "activation")
                                     .Set("key", key)
                                     .Set("reason", "extension"));
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
      FROM_HERE,
      base::BindOnce(&DesktopExtensionWindows::ExpireActivation,
                     weak_factory_.GetWeakPtr(), *asked),
      base::Seconds(1));
  return true;
}

void DesktopExtensionWindows::ExpireActivation(uint64_t id) {
  Answer(shows_.Expire(id));
}

void DesktopExtensionWindows::Answer(Waiting waiting) {
  for (base::OnceClosure& shown : waiting) {
    if (shown) {
      std::move(shown).Run();
    }
  }
}

bool DesktopExtensionWindows::Hosts(
    const BrowserWindowInterface* browser) const {
  return delegate_->HostsBrowser(browser);
}

uint64_t DesktopExtensionWindows::ParentOf(
    const BrowserWindowInterface* browser) const {
  return delegate_->ParentOfBrowser(browser);
}

gfx::Rect DesktopExtensionWindows::BoundsOf(uint64_t app_window) const {
  auto found = reports_.find(app_window);
  return delegate_->WindowBounds(
      app_window, found == reports_.end() ? gfx::Size() : found->second.size);
}

void DesktopExtensionWindows::DescribeOffer(base::DictValue& offer,
                                            content::WebContents* contents) {
  std::optional<app_windows::Placement> placement =
      app_windows::TakePlacement(contents);
  if (!placement) {
    return;
  }
  offer.Set("targetWindow", HandleText(placement->app_window));
  const std::string before = placement->before_tab >= 0
                                 ? delegate_->KeyOfTab(placement->before_tab)
                                 : std::string();
  offer.Set("before", before.empty() ? base::Value() : base::Value(before));
}

std::optional<base::ListValue> DesktopExtensionWindows::KeysOf(
    const std::vector<int>& tabs) const {
  base::ListValue keys;
  for (int tab : tabs) {
    std::string key = delegate_->KeyOfTab(tab);
    if (key.empty()) {
      return std::nullopt;
    }
    keys.Append(std::move(key));
  }
  return keys;
}

bool DesktopExtensionWindows::SendMoveTabs(const std::string& request,
                                           const std::vector<int>& tabs,
                                           uint64_t app_window,
                                           int before_tab) {
  std::optional<base::ListValue> keys = KeysOf(tabs);
  std::string before;
  if (before_tab >= 0) {
    before = delegate_->KeyOfTab(before_tab);
  }
  if (!keys || keys->empty() || (before_tab >= 0 && before.empty())) {
    return false;
  }
  base::DictValue payload;
  payload.Set("request", request);
  payload.Set("tabs", std::move(*keys));
  payload.Set("window", HandleText(app_window));
  payload.Set("before", before.empty() ? base::Value() : base::Value(before));
  delegate_->EmitToApp("extensionMoveTabs", std::move(payload));
  return true;
}

bool DesktopExtensionWindows::SendCreateWindow(
    const std::string& request,
    const std::vector<int>& tabs,
    const std::vector<std::string>& urls,
    bool focused,
    const std::string& state,
    const std::optional<gfx::Rect>& bounds,
    Profile* profile) {
  std::optional<base::ListValue> keys = KeysOf(tabs);
  const std::optional<std::string> profile_name =
      profile ? delegate_->DesktopNameOf(profile) : std::nullopt;
  if (!keys || !profile_name) {
    return false;
  }
  base::ListValue url_list;
  for (const std::string& url : urls) {
    url_list.Append(url);
  }
  base::DictValue payload;
  payload.Set("request", request);
  payload.Set("tabs", std::move(*keys));
  payload.Set("urls", std::move(url_list));
  payload.Set("focused", focused);
  payload.Set("state", state);
  payload.Set("type", "normal");
  payload.Set("profile", *profile_name);
  payload.Set("incognito", profile->IsOffTheRecord());
  if (bounds) {
    const AppPlace place = delegate_->PlaceInApp(*bounds);
    const gfx::Rect& frame = place.frame;
    base::DictValue sides;
    sides.Set("x", frame.x());
    sides.Set("y", frame.y());
    sides.Set("width", frame.width());
    sides.Set("height", frame.height());
    payload.Set("bounds", std::move(sides));
    if (place.display) {
      payload.Set("display", HandleText(place.display));
    }
  }
  delegate_->EmitToApp("extensionCreateWindow", std::move(payload));
  return true;
}

bool DesktopExtensionWindows::SendUpdateWindow(
    const std::string& request,
    uint64_t app_window,
    std::optional<bool> focused,
    std::optional<std::string> state) {
  base::DictValue payload;
  payload.Set("request", request);
  payload.Set("window", HandleText(app_window));
  if (focused) {
    payload.Set("focused", *focused);
  }
  if (state) {
    payload.Set("state", *state);
  }
  delegate_->EmitToApp("extensionUpdateWindow", std::move(payload));
  return true;
}

bool DesktopExtensionWindows::SendRemoveWindow(const std::string& request,
                                               uint64_t app_window,
                                               Profile* profile) {
  const std::optional<std::string> profile_name =
      profile ? delegate_->DesktopNameOf(profile) : std::nullopt;
  if (!profile_name) {
    return false;
  }
  base::DictValue payload;
  payload.Set("request", request);
  payload.Set("window", HandleText(app_window));
  payload.Set("profile", *profile_name);
  delegate_->EmitToApp("extensionRemoveWindow", std::move(payload));
  return true;
}

BrowserWindowInterface* DesktopExtensionWindows::OpenEmptyPage(
    uint64_t app_window,
    Profile* profile) {
  return delegate_->OpenEmptyPage(app_window, profile);
}

void DesktopExtensionWindows::Push(uint64_t app_window,
                                   std::vector<std::string> done) {
  auto found = reports_.find(app_window);
  if (found == reports_.end()) {
    return;
  }
  std::vector<int> ids;
  size_t pinned = 0;
  for (size_t index = 0; index < found->second.keys.size(); ++index) {
    if (content::WebContents* contents =
            delegate_->TabWithKey(found->second.keys[index])) {
      ids.push_back(extensions::ExtensionTabUtil::GetTabId(contents));
      pinned += index < found->second.pinned ? 1 : 0;
    }
  }
  int active = desktop_extension_windows::kNoTab;
  if (!found->second.active.empty()) {
    if (content::WebContents* contents =
            delegate_->TabWithKey(found->second.active)) {
      active = extensions::ExtensionTabUtil::GetTabId(contents);
    }
  }
  const uint64_t holder = delegate_->WindowWithFocus();
  const bool focused = desktop_extension_windows::HasFocus(
      app_window, reports_.contains(holder) ? holder : 0,
      found->second.focused);
  app_windows::SetAppWindow(app_window, std::move(ids), focused,
                            found->second.state, active, pinned,
                            std::move(done));
}

}
