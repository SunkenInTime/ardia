#include "ardia/core/ac_external_apps.h"

#import <AppKit/AppKit.h>

#include <map>
#include <optional>
#include <string>

#include "base/memory/weak_ptr.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/task/single_thread_task_runner.h"
#include "base/strings/sys_string_conversions.h"
#include "chrome/browser/ardia/ac_external_apps.h"
#include "chrome/browser/external_protocol/external_protocol_handler.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/common/pref_names.h"
#include "components/prefs/pref_service.h"
#include "content/public/browser/weak_document_ptr.h"
#include "content/public/browser/web_contents.h"
#include "extensions/common/constants.h"
#include "ardia/core/ac_hooks.h"
#include "ardia/core/ac_browser.h"
#include "ardia/core/ac_launch_switches.h"
#import "ardia/core/ardiacore_internal.h"
#include "url/gurl.h"
#include "url/origin.h"
#include "services/network/public/cpp/is_potentially_trustworthy.h"
#include "content/public/browser/render_frame_host.h"

namespace ardiacore {

namespace {

struct Pending {
  GURL url;
  base::WeakPtr<content::WebContents> contents;
  std::optional<url::Origin> origin;
  content::WeakDocumentPtr initiator;
  content::WeakDocumentPtr primary_document;
  bool had_primary_document = false;
  int document_commits = 0;
  bool can_remember = false;
};

std::map<std::string, Pending>& PendingRequests() {
  static base::NoDestructor<std::map<std::string, Pending>> pending;
  return *pending;
}

int DocumentCommitsForExternalApp(content::WebContents* contents) {
  if (!contents || !WindowHost::ForContents(contents)) {
    return -1;
  }
  return TabBridge::GetOrCreate(contents)->document_commits();
}

bool AskStillOnSameDocument(content::WebContents* contents,
                            int asked_document_commits,
                            const content::WeakDocumentPtr& primary_document,
                            bool had_primary_document,
                            const std::optional<url::Origin>& origin,
                            const content::WeakDocumentPtr& initiator) {
  if (!contents) {
    return false;
  }
  if (TabBridge::GetOrCreate(contents)->document_commits() != asked_document_commits) {
    return false;
  }
  if (had_primary_document) {
    content::RenderFrameHost* primary = primary_document.AsRenderFrameHostIfValid();
    if (!primary || !primary->IsActive() || primary != contents->GetPrimaryMainFrame()) {
      return false;
    }
  }
  const bool asked_by_browser_or_extension =
      !origin || origin->scheme() == extensions::kExtensionScheme;
  if (asked_by_browser_or_extension) {
    return true;
  }
  content::RenderFrameHost* frame = initiator.AsRenderFrameHostIfValid();
  return frame && frame->IsActive();
}

NSURL* StandInAppForTests() {
  const std::optional<std::string> path = TestValue("externalProtocolApp");
  if (!path || !TestFlag("externalProtocolNoLaunch")) {
    return nil;
  }
  return [NSURL fileURLWithPath:base::SysUTF8ToNSString(*path)];
}

bool AskHost(const GURL& url,
             content::WebContents* contents,
             bool has_user_gesture,
             const std::optional<url::Origin>& initiating_origin,
             content::WeakDocumentPtr initiator_document,
             const std::u16string& program_name) {
  if (!WindowHost::ForContents(contents)) {
    return false;
  }
  TabBridge* bridge = TabBridge::GetOrCreate(contents);
  ArdiaCoreTab* tab = bridge->tab();
  id<ArdiaCoreTabDelegate> delegate = tab.delegate;
  if (![delegate respondsToSelector:@selector(tab:externalAppRequest:)]) {
    return false;
  }
  const int asked_document_commits = bridge->document_commits();
  content::WeakDocumentPtr primary_document =
      contents->GetPrimaryMainFrame()
          ? contents->GetPrimaryMainFrame()->GetWeakDocumentPtr()
          : content::WeakDocumentPtr();
  const bool had_primary_document =
      primary_document.AsRenderFrameHostIfValid() != nullptr;
  if (!AskStillOnSameDocument(contents, asked_document_commits, primary_document,
                              had_primary_document, initiating_origin, initiator_document)) {
    return true;
  }
  NSURL* ns_url = [NSURL URLWithString:base::SysUTF8ToNSString(url.spec())];
  NSURL* app = ns_url ? [NSWorkspace.sharedWorkspace URLForApplicationToOpenURL:ns_url]
                      : nil;
  if (!app) {
    app = StandInAppForTests();
  }
  const std::optional<ardia::ExternalApp> described =
      app ? std::optional<ardia::ExternalApp>(ardia::DescribeExternalApp(app))
          : std::nullopt;
  NSString* name = described ? described->name : nil;
  if (!name.length && !program_name.empty()) {
    name = base::SysUTF16ToNSString(program_name);
  }
  const bool has_origin = initiating_origin && !initiating_origin->opaque();
  NSString* origin =
      has_origin ? base::SysUTF8ToNSString(initiating_origin->Serialize()) : nil;
  NSString* scheme = base::SysUTF8ToNSString(std::string(url.scheme()));
  Profile* profile = Profile::FromBrowserContext(contents->GetBrowserContext());
  const bool can_remember = app && has_origin && !profile->IsOffTheRecord() &&
                            network::IsOriginPotentiallyTrustworthy(*initiating_origin);

  static int last_id = 0;
  const std::string request_id = "x" + std::to_string(++last_id);
  if (app) {
    PendingRequests()[request_id] = {url, contents->GetWeakPtr(), initiating_origin,
                                     initiator_document, primary_document, had_primary_document,
                                     asked_document_commits, can_remember};
  }
  NSString* title = app ? [NSString stringWithFormat:@"Open “%@”?", name]
                        : @"No application is set to open this link";
  NSString* message =
      app ? (origin ? [NSString stringWithFormat:@"%@ wants to open this application.",
                                                 origin]
                    : @"This page wants to open this application.")
          : [NSString stringWithFormat:@"Your Mac doesn’t have an app for “%@:” links.",
                                       scheme];
  NSString* remember =
      can_remember
          ? [NSString stringWithFormat:@"Always allow %@ to open links of this type in %@",
                                       origin, name]
          : nil;
  NSDictionary* request = @{
        @"id" : base::SysUTF8ToNSString(request_id),
        @"url" : base::SysUTF8ToNSString(url.spec()),
        @"scheme" : scheme,
        @"origin" : origin ?: NSNull.null,
        @"app" : app ? name : NSNull.null,
        @"appPath" : app.path ?: NSNull.null,
        @"icon" : (described ? described->icon : nil) ?: NSNull.null,
        @"title" : title,
        @"message" : message ?: NSNull.null,
        @"remember" : remember ?: NSNull.null,
        @"documentCommits" : @(asked_document_commits),
  };
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(
                     [](base::WeakPtr<content::WebContents> contents,
                        std::string request_id,
                        int asked_document_commits,
                        content::WeakDocumentPtr primary_document,
                        bool had_primary_document,
                        std::optional<url::Origin> initiating_origin,
                        content::WeakDocumentPtr initiator_document,
                        NSDictionary* request) {
                       if (!AskStillOnSameDocument(contents.get(), asked_document_commits,
                                                   primary_document, had_primary_document,
                                                   initiating_origin, initiator_document)) {
                         PendingRequests().erase(request_id);
                         return;
                       }
                       ArdiaCoreTab* tab = TabBridge::GetOrCreate(contents.get())->tab();
                       id<ArdiaCoreTabDelegate> delegate = tab.delegate;
                       if ([delegate respondsToSelector:@selector(tab:externalAppRequest:)]) {
                         [delegate tab:tab externalAppRequest:request];
                       } else {
                         PendingRequests().erase(request_id);
                       }
                     },
                     contents->GetWeakPtr(), request_id, asked_document_commits,
                     primary_document, had_primary_document, initiating_origin,
                     initiator_document, request));
  return true;
}

}

namespace {

NSMutableArray<NSDictionary*>* TestLaunches() {
  static NSMutableArray<NSDictionary*>* launches = [NSMutableArray array];
  return launches;
}

}

void InstallExternalAppPrompts() {
  g_ardia_external_protocol_dialog = &AskHost;
  g_ardia_external_protocol_document_commits = &DocumentCommitsForExternalApp;
}

void ResolveExternalApp(const std::string& request_id, bool open, bool remember) {
  auto it = PendingRequests().find(request_id);
  if (it == PendingRequests().end()) {
    return;
  }
  Pending pending = std::move(it->second);
  PendingRequests().erase(it);
  content::WebContents* contents = pending.contents.get();
  if (!open || !AskStillOnSameDocument(contents, pending.document_commits,
                                       pending.primary_document, pending.had_primary_document,
                                       pending.origin, pending.initiator)) {
    return;
  }
  Profile* profile = Profile::FromBrowserContext(contents->GetBrowserContext());
  const std::string scheme(pending.url.scheme());
  if (remember && pending.can_remember && pending.origin) {
    ExternalProtocolHandler::SetBlockState(scheme, *pending.origin,
                                           ExternalProtocolHandler::DONT_BLOCK, profile);
  }
  if (TestFlag("externalProtocolNoLaunch")) {
    const base::DictValue* allowed =
        pending.origin ? profile->GetPrefs()
                             ->GetDict(prefs::kProtocolHandlerPerOriginAllowedProtocols)
                             .FindDict(pending.origin->Serialize())
                       : nullptr;
    const bool remembered = allowed && allowed->FindBool(scheme).value_or(false);
    [TestLaunches() addObject:@{
      @"url" : base::SysUTF8ToNSString(pending.url.spec()),
      @"remembered" : @(remembered),
    }];
    return;
  }
  ExternalProtocolHandler::LaunchUrlWithoutSecurityCheck(pending.url, contents,
                                                         pending.initiator);
}

void DropExternalAppRequestsForTab(content::WebContents* contents) {
  auto& pending = PendingRequests();
  for (auto it = pending.begin(); it != pending.end();) {
    content::WebContents* owner = it->second.contents.get();
    if (!owner || owner == contents) {
      it = pending.erase(it);
    } else {
      ++it;
    }
  }
}

NSArray<NSDictionary*>* TestExternalLaunches() {
  return [TestLaunches() copy];
}

bool TestNoLaunch() {
  return TestFlag("externalProtocolNoLaunch");
}

void RecordTestLaunch(NSDictionary* launch) {
  [TestLaunches() addObject:launch];
}

}
