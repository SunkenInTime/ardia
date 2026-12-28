#include "ardia/desktop/ac_desktop_app_links.h"

#include <algorithm>
#include <map>
#include <optional>
#include <string>
#include <utility>

#include "ardia/core/ac_hooks.h"
#include "ardia/core/ac_launch_switches.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/functional/bind.h"
#include "base/location.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/thread_pool.h"
#include "base/values.h"
#include "chrome/browser/external_protocol/external_protocol_handler.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/common/pref_names.h"
#include "components/prefs/pref_service.h"
#include "content/public/browser/page.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/weak_document_ptr.h"
#include "content/public/browser/web_contents.h"
#include "extensions/common/constants.h"
#include "url/gurl.h"
#include "url/origin.h"

namespace ardia::desktop {

namespace {

constexpr int kMostAsksPerPage = 8;

struct Pending {
  base::WeakPtr<content::WebContents> contents;
  content::WeakDocumentPtr initiator;
  content::WeakDocumentPtr shown_page;
  GURL url;
  std::optional<url::Origin> origin;
  bool asked_by_page = false;
  bool can_remember = false;
};

std::map<std::string, Pending>& PendingAsks() {
  static base::NoDestructor<std::map<std::string, Pending>> pending;
  return *pending;
}

struct Installed {
  DesktopBridgeEventEmitter emit;
  DesktopProgramLookup lookup = nullptr;
};

Installed& Host() {
  static base::NoDestructor<Installed> host;
  return *host;
}

base::ListValue& TestLaunches() {
  static base::NoDestructor<base::ListValue> launches;
  return *launches;
}

bool AskingDocumentShown(const content::WeakDocumentPtr& initiator) {
  content::RenderFrameHost* document = initiator.AsRenderFrameHostIfValid();
  return document && document->IsActive() && document->GetPage().IsPrimary();
}

bool StillAsked(const Pending& pending) {
  return pending.contents && AskingDocumentShown(pending.shown_page) &&
         (!pending.asked_by_page || AskingDocumentShown(pending.initiator));
}

base::DictValue Describe(const std::string& id,
                         const Pending& pending,
                         const DesktopProgram& program) {
  const std::string origin = pending.origin && !pending.origin->opaque()
                                 ? pending.origin->Serialize()
                                 : std::string();
  base::DictValue request;
  request.Set("id", id);
  request.Set("url", pending.url.spec());
  request.Set("scheme", pending.url.scheme());
  request.Set("origin", origin.empty() ? base::Value() : base::Value(origin));
  request.Set("app", program.name);
  request.Set("title", "Open “" + program.name + "”?");
  request.Set("message", (origin.empty() ? std::string("This page") : origin) +
                             " wants to open this application.");
  request.Set("remember",
              pending.can_remember
                  ? base::Value("Always allow " + origin +
                                " to open links of this type in " +
                                program.name)
                  : base::Value());
  if (!program.path.empty()) {
    request.Set("appPath", program.path);
  }
  return request;
}

void SendAsk(std::string id,
             std::string chromium_name,
             DesktopProgram program) {
  auto found = PendingAsks().find(id);
  if (found == PendingAsks().end()) {
    return;
  }
  DesktopTabObserver* observer =
      StillAsked(found->second)
          ? DesktopTabObserver::FromWebContents(found->second.contents.get())
          : nullptr;
  if (!Host().emit || !observer || observer->key().empty()) {
    PendingAsks().erase(found);
    return;
  }
  if (program.name.empty()) {
    program.name = std::move(chromium_name);
  }
  base::DictValue event;
  event.Set("event", "externalApp");
  event.Set("key", observer->key());
  event.Set("request", Describe(id, found->second, program));
  Host().emit.Run(std::move(event));
}

bool AskApp(const GURL& url,
            content::WebContents* web_contents,
            bool has_user_gesture,
            const std::optional<url::Origin>& initiating_origin,
            content::WeakDocumentPtr initiator_document,
            const std::u16string& program_name) {
  DesktopTabObserver* observer =
      web_contents ? DesktopTabObserver::FromWebContents(web_contents)
                   : nullptr;
  if (!Host().emit || !observer || observer->key().empty() ||
      program_name.empty()) {
    return false;
  }
  std::erase_if(PendingAsks(),
                [](const auto& entry) { return !StillAsked(entry.second); });
  const auto waiting =
      std::ranges::count_if(PendingAsks(), [web_contents](const auto& entry) {
        return entry.second.contents.get() == web_contents;
      });
  if (waiting >= kMostAsksPerPage) {
    return true;
  }
  static int last_id = 0;
  const std::string id = "x" + base::NumberToString(++last_id);
  const bool has_origin = initiating_origin && !initiating_origin->opaque();
  const bool asked_by_page =
      initiating_origin &&
      initiating_origin->scheme() != extensions::kExtensionScheme;
  const bool can_remember =
      has_origin && !web_contents->GetBrowserContext()->IsOffTheRecord() &&
      Profile::FromBrowserContext(web_contents->GetBrowserContext())
          ->GetPrefs()
          ->GetBoolean(prefs::kExternalProtocolDialogShowAlwaysOpenCheckbox) &&
      ExternalProtocolHandler::MayRememberAllowDecisionsForThisOrigin(
          &*initiating_origin);
  Pending pending{
      .contents = web_contents->GetWeakPtr(),
      .initiator = initiator_document,
      .shown_page = web_contents->GetPrimaryMainFrame()->GetWeakDocumentPtr(),
      .url = url,
      .origin = initiating_origin,
      .asked_by_page = asked_by_page,
      .can_remember = can_remember};
  if (!StillAsked(pending)) {
    return true;
  }
  PendingAsks()[id] = std::move(pending);
  base::ThreadPool::PostTaskAndReplyWithResult(
      FROM_HERE,
      {base::MayBlock(), base::TaskPriority::USER_VISIBLE,
       base::TaskShutdownBehavior::CONTINUE_ON_SHUTDOWN},
      base::BindOnce(Host().lookup, std::string(url.scheme()),
                     base::UTF16ToUTF8(program_name)),
      base::BindOnce(&SendAsk, id, base::UTF16ToUTF8(program_name)));
  return true;
}

}

void InstallDesktopExternalApps(DesktopBridgeEventEmitter emit,
                                DesktopProgramLookup lookup) {
  Host() = {.emit = std::move(emit), .lookup = lookup};
  g_ardia_external_protocol_dialog = &AskApp;
}

void UninstallDesktopExternalApps() {
  g_ardia_external_protocol_dialog = nullptr;
  Host() = Installed();
  PendingAsks().clear();
}

void ResolveDesktopExternalApp(const std::string& id,
                               bool open,
                               bool remember) {
  auto found = PendingAsks().find(id);
  if (found == PendingAsks().end()) {
    return;
  }
  const Pending pending = std::move(found->second);
  PendingAsks().erase(found);
  if (!open || !StillAsked(pending)) {
    return;
  }
  content::WebContents* contents = pending.contents.get();
  if (remember && pending.can_remember) {
    ExternalProtocolHandler::SetBlockState(
        std::string(pending.url.scheme()), *pending.origin,
        ExternalProtocolHandler::DONT_BLOCK,
        Profile::FromBrowserContext(contents->GetBrowserContext()));
  }
  if (ardiacore::TestFlag("externalProtocolNoLaunch")) {
    TestLaunches().Append(base::DictValue()
                              .Set("url", pending.url.spec())
                              .Set("remembered", remember && pending.can_remember));
    return;
  }
  ExternalProtocolHandler::LaunchUrlWithoutSecurityCheck(
      pending.url, contents, pending.initiator);
}

base::ListValue DesktopExternalLaunchesForTest() {
  return TestLaunches().Clone();
}

}
