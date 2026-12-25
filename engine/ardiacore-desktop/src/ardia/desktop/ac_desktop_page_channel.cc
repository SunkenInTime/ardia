#include "ardia/desktop/ac_desktop_page_channel.h"

#include <utility>

#include "ardia/core/ac_content_hooks.h"
#include "ardia/desktop/ac_desktop_pip_captions.h"
#include "ardia/desktop/ac_desktop_tab_observer.h"
#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/memory/read_only_shared_memory_region.h"
#include "base/no_destructor.h"
#include "base/strings/strcat.h"
#include "base/strings/string_number_conversions.h"
#include "base/time/time.h"
#include "chrome/browser/ardia/ac_cli_page_signals.h"
#include "content/public/browser/global_routing_id.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/page.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "mojo/public/cpp/bindings/associated_remote.h"
#include "third_party/blink/public/common/associated_interfaces/associated_interface_provider.h"
#include "third_party/blink/public/common/associated_interfaces/associated_interface_registry.h"
#include "third_party/blink/public/mojom/frame/user_activation_notification_type.mojom.h"
#include "url/gurl.h"
#include "url/origin.h"

namespace ardia::desktop {

namespace {

using PageAgentRemote =
    mojo::AssociatedRemote<desktop_page::mojom::PageAgent>;

struct PageScript {
  base::ReadOnlySharedMemoryRegion region;
  uint32_t version = 0;
};

PageScript& Script() {
  static base::NoDestructor<PageScript> script;
  return *script;
}

std::string PlaceOf(content::RenderFrameHost* frame) {
  const content::GlobalRenderFrameHostId id = frame->GetGlobalId();
  return base::StrCat({base::NumberToString(id.child_id.GetUnsafeValue()), ":",
                       base::NumberToString(id.frame_routing_id)});
}

std::string NextDocumentId(content::RenderFrameHost* frame) {
  static uint64_t serial = 0;
  return base::StrCat({PlaceOf(frame), ":", base::NumberToString(++serial)});
}

PageAgentRemote AgentOf(content::RenderFrameHost* frame) {
  PageAgentRemote agent;
  frame->GetRemoteAssociatedInterfaces()->GetInterface(&agent);
  return agent;
}

}

DesktopPageDocument::DesktopPageDocument(content::RenderFrameHost* frame)
    : content::DocumentUserData<DesktopPageDocument>(frame),
      id(NextDocumentId(frame)) {}

DesktopPageDocument::~DesktopPageDocument() {
  content::WebContents* contents =
      content::WebContents::FromRenderFrameHost(&render_frame_host());
  if (auto* channel =
          contents ? DesktopPageChannel::FromWebContents(contents) : nullptr) {
    channel->ForgetDocument(id);
  }
}

DOCUMENT_USER_DATA_KEY_IMPL(DesktopPageDocument);

DesktopPageChannel::DesktopPageChannel(content::WebContents* contents)
    : content::WebContentsObserver(contents),
      content::WebContentsUserData<DesktopPageChannel>(*contents),
      receivers_(contents, this) {}

DesktopPageChannel::~DesktopPageChannel() = default;

void DesktopPageChannel::RegisterBinder(
    content::RenderFrameHost& frame,
    blink::AssociatedInterfaceRegistry& registry) {
  registry.AddInterface<desktop_page::mojom::PageHost>(
      base::BindRepeating(&DesktopPageChannel::Bind, &frame));
}

void DesktopPageChannel::Bind(
    content::RenderFrameHost* frame,
    mojo::PendingAssociatedReceiver<desktop_page::mojom::PageHost> receiver) {
  content::WebContents* contents =
      content::WebContents::FromRenderFrameHost(frame);
  if (auto* channel = contents ? FromWebContents(contents) : nullptr) {
    channel->receivers_.Bind(frame, std::move(receiver));
  }
}

bool DesktopPageChannel::SetPageScript(std::string_view script) {
  if (script.size() > desktop_page::kMaxScriptBytes) {
    return false;
  }
  base::ReadOnlySharedMemoryRegion region;
  if (!script.empty()) {
    base::MappedReadOnlyRegion mapped =
        base::ReadOnlySharedMemoryRegion::Create(script.size());
    if (!mapped.IsValid()) {
      return false;
    }
    base::span(mapped.mapping).copy_from(base::as_byte_span(script));
    region = std::move(mapped.region);
  }
  Script().region = std::move(region);
  ++Script().version;
  return true;
}

std::string DesktopPageChannel::FrameId(content::RenderFrameHost* frame) {
  const auto* document = DesktopPageDocument::GetForCurrentDocument(frame);
  return document ? document->id : PlaceOf(frame);
}

desktop_page::FrameFacts DesktopPageChannel::FactsOf(
    content::RenderFrameHost* frame) {
  if (!frame) {
    return {};
  }
  const GURL& url = frame->GetLastCommittedURL();
  return {
      .in_this_tab = content::WebContents::FromRenderFrameHost(frame) ==
                     &GetWebContents(),
      .live = frame->IsRenderFrameLive(),
      .active = frame->IsActive(),
      .in_primary_page = frame->GetPage().IsPrimary(),
      .web_document = url.SchemeIsHTTPOrHTTPS() || url.SchemeIsFile(),
      .main = frame->IsInPrimaryMainFrame(),
  };
}

content::RenderFrameHost* DesktopPageChannel::FindFrame(
    std::string_view frame_id) {
  content::RenderFrameHost* target = nullptr;
  GetWebContents().GetPrimaryMainFrame()->ForEachRenderFrameHost(
      [&](content::RenderFrameHost* frame) {
        if (!target && desktop_page::MayTalk(FactsOf(frame)) &&
            DesktopPageDocument::GetForCurrentDocument(frame) &&
            FrameId(frame) == frame_id) {
          target = frame;
        }
      });
  return target;
}

bool DesktopPageChannel::Call(content::RenderFrameHost* frame,
                              const std::string& kind,
                              const std::string& json) {
  if (!desktop_page::EnvelopeFits(kind, json) ||
      !desktop_page::MayTalk(FactsOf(frame))) {
    return false;
  }
  AgentOf(frame)->Call(kind, json);
  return true;
}

bool DesktopPageChannel::CallPage(const std::string& kind,
                                  const std::string& json) {
  return Call(GetWebContents().GetPrimaryMainFrame(), kind, json);
}

bool DesktopPageChannel::CallFrame(std::string_view frame_id,
                                   const std::string& kind,
                                   const std::string& json) {
  return Call(FindFrame(frame_id), kind, json);
}

void DesktopPageChannel::CallEveryFrame(const std::string& kind,
                                        const std::string& json) {
  GetWebContents().GetPrimaryMainFrame()->ForEachRenderFrameHost(
      [&](content::RenderFrameHost* frame) { Call(frame, kind, json); });
}

bool DesktopPageChannel::GrantUserActivation(std::string_view frame_id) {
  content::RenderFrameHost* frame =
      frame_id.empty() ? GetWebContents().GetPrimaryMainFrame()
                       : FindFrame(frame_id);
  if (!desktop_page::MayTalk(FactsOf(frame))) {
    return false;
  }
  frame->NotifyUserActivation(
      blink::mojom::UserActivationNotificationType::kInteraction);
  return true;
}

void DesktopPageChannel::Post(const std::string& kind,
                              const std::string& json) {
  const desktop_page::MessageRule* rule = desktop_page::RuleFor(kind);
  content::RenderFrameHost& frame = receivers_.CurrentTargetFrame();
  if (!rule || !desktop_page::EnvelopeFits(kind, json) ||
      !desktop_page::MaySend(*rule, FactsOf(&frame))) {
    return;
  }
  auto* document = DesktopPageDocument::GetOrCreateForCurrentDocument(&frame);
  if (!document->budget.Admit(
          (base::TimeTicks::Now() - base::TimeTicks()).InSecondsF(),
          kind.size() + json.size())) {
    return;
  }
  if (kind == kPipCaptionsMessage) {
    DesktopPipCaptions::Receive(&GetWebContents(), document->id, json);
    return;
  }
  if (Deliver(frame, kind, json)) {
    held_.Settle(*rule, document->id);
  } else {
    held_.Hold(*rule, document->id, json);
  }
}

void DesktopPageChannel::NotePageScript(const blink::DocumentToken& document,
                                        int32_t script_id) {
  content::RenderFrameHost& frame = receivers_.CurrentTargetFrame();
  if (frame.GetParentOrOuterDocument() || !frame.IsActive() ||
      !content::ArdiaIsCurrentDocument(&frame, document.value())) {
    return;
  }
  ardia::SetDocumentPageScriptId(&frame, script_id);
}

bool DesktopPageChannel::Deliver(content::RenderFrameHost& frame,
                                 const std::string& kind,
                                 const std::string& json) {
  auto* tab = DesktopTabObserver::FromWebContents(&GetWebContents());
  return tab && tab->SendPageMessage(
                    kind, json, FrameId(&frame), frame.IsInPrimaryMainFrame(),
                    frame.GetLastCommittedOrigin().Serialize());
}

void DesktopPageChannel::DeliverHeld() {
  for (const desktop_page::HeldMessages::Message& message : held_.Take()) {
    content::RenderFrameHost* frame = FindFrame(message.frame);
    if (frame && !Deliver(*frame, message.kind, message.json)) {
      held_.Hold(*desktop_page::RuleFor(message.kind), message.frame,
                 message.json);
    }
  }
  if (auto* tab = DesktopTabObserver::FromWebContents(&GetWebContents())) {
    tab->ResendNowPlaying();
  }
}

void DesktopPageChannel::ReadyToCommitNavigation(
    content::NavigationHandle* navigation) {
  content::RenderFrameHost* frame = navigation->GetRenderFrameHost();
  if (!frame || navigation->IsSameDocument() || !Script().version) {
    return;
  }
  content::RenderFrameHost* parent = frame->GetParent();
  if (!parent || parent->GetProcess() != frame->GetProcess()) {
    AgentOf(frame)->SetPageScript(Script().region.Duplicate(),
                                  Script().version);
  }
}

void DesktopPageChannel::ForgetDocument(std::string_view frame_id) {
  held_.Forget(frame_id);
}

WEB_CONTENTS_USER_DATA_KEY_IMPL(DesktopPageChannel);

}
