#include "ardia/desktop/renderer/ac_desktop_page_agent.h"

#include <cstdint>
#include <map>
#include <string>
#include <tuple>
#include <utility>

#include "ardia/core/ac_page_script_report.h"
#include "ardia/desktop/ac_desktop_page_policy.h"
#include "ardia/desktop/mojom/page.mojom.h"
#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/read_only_shared_memory_region.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/strings/string_view_util.h"
#include "chrome/common/chrome_isolated_world_ids.h"
#include "content/public/renderer/render_frame.h"
#include "content/public/renderer/render_frame_observer.h"
#include "gin/arguments.h"
#include "gin/converter.h"
#include "gin/function_template.h"
#include "mojo/public/cpp/bindings/associated_receiver_set.h"
#include "mojo/public/cpp/bindings/associated_remote.h"
#include "third_party/blink/public/common/associated_interfaces/associated_interface_provider.h"
#include "third_party/blink/public/common/associated_interfaces/associated_interface_registry.h"
#include "third_party/blink/public/common/tokens/tokens.h"
#include "third_party/blink/public/platform/scheduler/web_agent_group_scheduler.h"
#include "third_party/blink/public/platform/web_string.h"
#include "third_party/blink/public/platform/web_url.h"
#include "third_party/blink/public/web/web_document.h"
#include "third_party/blink/public/web/web_local_frame.h"
#include "third_party/blink/public/web/web_script_source.h"
#include "url/gurl.h"
#include "v8/include/v8-context.h"
#include "v8/include/v8-function.h"
#include "v8/include/v8-isolate.h"
#include "v8/include/v8-local-handle.h"
#include "v8/include/v8-persistent-handle.h"
#include "v8/include/v8-primitive.h"

namespace ardia {

namespace {

struct ProcessPageScript {
  blink::WebString code;
  uint32_t version = 0;
};

ProcessPageScript& Script() {
  static base::NoDestructor<ProcessPageScript> script;
  return *script;
}

const blink::WebURL& ScriptUrl() {
  static const base::NoDestructor<blink::WebURL> url(
      GURL("ardia://page-script"));
  return *url;
}

bool FitsUtf8(v8::Isolate* isolate, v8::Local<v8::String> text, size_t limit) {
  return static_cast<size_t>(text->Length()) <= limit &&
         text->Utf8Length(isolate) <= limit;
}

class DesktopPageAgent : public content::RenderFrameObserver,
                         public desktop_page::mojom::PageAgent {
 public:
  DesktopPageAgent(content::RenderFrame* frame, void (*configure_world)())
      : content::RenderFrameObserver(frame),
        configure_world_(configure_world),
        registered_frame_(frame) {
    Agents()[frame] = this;
    frame->GetAssociatedInterfaceRegistry()
        ->AddInterface<desktop_page::mojom::PageAgent>(base::BindRepeating(
            &DesktopPageAgent::Bind, weak_factory_.GetWeakPtr()));
  }

  ~DesktopPageAgent() override { Agents().erase(registered_frame_); }

  static DesktopPageAgent* For(content::RenderFrame* frame) {
    auto found = Agents().find(frame);
    return found == Agents().end() ? nullptr : found->second;
  }

  void OnDestruct() override { delete this; }

  void DidCommitProvisionalLoad(ui::PageTransition) override {
    Forget();
    blink::WebLocalFrame* frame = render_frame()->GetWebFrame();
    if (frame && frame->IsOutermostMainFrame()) {
      page_script_.Committed(frame->GetDocument().Token());
      ReportPageScript();
    }
  }

  void WillReleaseScriptContext(v8::Local<v8::Context>,
                                int32_t world_id) override {
    if (world_id != ISOLATED_WORLD_ID_ARDIA_PAGE && world_id != 0) {
      return;
    }
    if (std::optional<blink::DocumentToken> reported =
            page_script_.Released()) {
      blink::WebLocalFrame* frame = render_frame()->GetWebFrame();
      if (frame && !frame->GetDocument().IsPrerendering()) {
        Host()->NotePageScript(*reported, 0);
      }
    }
    Forget();
  }

  void RunAtDocumentStart() {
    Forget();
    blink::WebLocalFrame* frame = render_frame()->GetWebFrame();
    if (!HasDesktopPageScript() || !frame) {
      return;
    }
    blink::WebDocument document = frame->GetDocument();
    const GURL url = document.Url();
    if (!url.SchemeIsHTTPOrHTTPS() && !url.SchemeIsFile()) {
      return;
    }
    if (!frame->IsOutermostMainFrame()) {
      waits_for_input_ = true;
    } else if (document.IsPrerendering()) {
      document.AddPostPrerenderingActivationStep(base::BindOnce(
          &DesktopPageAgent::Install, document_weak_factory_.GetWeakPtr()));
    } else {
      Install();
    }
  }

  void Wake() {
    if (std::exchange(waits_for_input_, false)) {
      Install();
    }
  }

  void SetPageScript(base::ReadOnlySharedMemoryRegion script,
                     uint32_t version) override {
    if (version == Script().version) {
      return;
    }
    Script().version = version;
    Script().code = blink::WebString();
    if (!script.IsValid()) {
      return;
    }
    const base::ReadOnlySharedMemoryMapping mapping = script.Map();
    if (mapping.IsValid()) {
      Script().code = blink::WebString::FromUtf8(
          base::as_string_view(base::span(mapping)));
    }
  }

  void Call(const std::string& kind, const std::string& json) override {
    if (receive_.IsEmpty() || !desktop_page::EnvelopeFits(kind, json)) {
      return;
    }
    blink::WebLocalFrame* frame = render_frame()->GetWebFrame();
    v8::Isolate* isolate = frame->GetAgentGroupScheduler()->Isolate();
    v8::HandleScope handle_scope(isolate);
    v8::Local<v8::Context> context = context_.Get(isolate);
    if (context.IsEmpty() || PageWorld(frame, isolate) != context) {
      Forget();
      return;
    }
    v8::Context::Scope context_scope(context);
    v8::Local<v8::Value> args[] = {gin::StringToV8(isolate, kind),
                                   gin::StringToV8(isolate, json)};
    std::ignore = frame->CallFunctionEvenIfScriptDisabled(
        receive_.Get(isolate), v8::Undefined(isolate), 2, args);
  }

 private:
  static std::map<content::RenderFrame*, DesktopPageAgent*>& Agents() {
    static base::NoDestructor<
        std::map<content::RenderFrame*, DesktopPageAgent*>>
        agents;
    return *agents;
  }

  static v8::Local<v8::Context> PageWorld(blink::WebLocalFrame* frame,
                                          v8::Isolate* isolate) {
    return frame->GetScriptContextFromWorldId(isolate,
                                              ISOLATED_WORLD_ID_ARDIA_PAGE);
  }

  void Bind(
      mojo::PendingAssociatedReceiver<desktop_page::mojom::PageAgent> receiver) {
    receivers_.Add(this, std::move(receiver));
  }

  desktop_page::mojom::PageHost* Host() {
    if (!host_.is_bound()) {
      render_frame()->GetRemoteAssociatedInterfaces()->GetInterface(&host_);
      host_.reset_on_disconnect();
    }
    return host_.get();
  }

  void Forget() {
    waits_for_input_ = false;
    receive_.Reset();
    context_.Reset();
    document_weak_factory_.InvalidateWeakPtrs();
  }

  void Install() {
    configure_world_();
    blink::WebLocalFrame* frame = render_frame()->GetWebFrame();
    v8::Isolate* isolate = frame->GetAgentGroupScheduler()->Isolate();
    v8::HandleScope handle_scope(isolate);
    base::WeakPtr<DesktopPageAgent> document =
        document_weak_factory_.GetWeakPtr();
    v8::Local<v8::Value> install =
        frame->ExecuteScriptInIsolatedWorldAndReturnValue(
            ISOLATED_WORLD_ID_ARDIA_PAGE,
            blink::WebScriptSource(Script().code, ScriptUrl()),
            blink::BackForwardCacheAware::kAllow);
    if (!document || install.IsEmpty() || !install->IsFunction()) {
      return;
    }
    const int32_t script_id = install.As<v8::Function>()->ScriptId();
    v8::Local<v8::Context> context = PageWorld(frame, isolate);
    if (context.IsEmpty()) {
      return;
    }
    v8::Context::Scope context_scope(context);
    v8::Local<v8::Function> post;
    if (!gin::CreateFunctionTemplate(
             isolate, base::BindRepeating(&DesktopPageAgent::Post, document))
             ->GetFunction(context)
             .ToLocal(&post)) {
      return;
    }
    v8::Local<v8::Value> arg = post;
    v8::Local<v8::Value> receive;
    const bool ran = frame
                         ->CallFunctionEvenIfScriptDisabled(
                             install.As<v8::Function>(),
                             v8::Undefined(isolate), 1, &arg)
                         .ToLocal(&receive);
    if (!document || !ran || !receive->IsFunction() ||
        PageWorld(frame, isolate) != context) {
      return;
    }
    receive_.Reset(isolate, receive.As<v8::Function>());
    context_.Reset(isolate, context);
    if (frame->IsOutermostMainFrame()) {
      page_script_.Installed(frame->GetDocument().Token(), script_id);
      ReportPageScript();
    }
  }

  void ReportPageScript() {
    blink::WebDocument document = render_frame()->GetWebFrame()->GetDocument();
    if (page_script_.Ready(document.Token())) {
      auto [reported, script_id] = page_script_.Take();
      Host()->NotePageScript(reported, script_id);
    }
  }

  void Post(gin::Arguments* args) {
    v8::Isolate* isolate = args->isolate();
    v8::Local<v8::Value> kind_value;
    if (!args->GetNext(&kind_value) || !kind_value->IsString() ||
        !FitsUtf8(isolate, kind_value.As<v8::String>(),
                  desktop_page::kMaxKindBytes)) {
      return;
    }
    const std::string kind = gin::V8ToString(isolate, kind_value);
    if (!desktop_page::RuleFor(kind)) {
      return;
    }
    std::string json = "null";
    v8::Local<v8::Value> value;
    if (args->GetNext(&value) && value->IsString()) {
      if (!FitsUtf8(isolate, value.As<v8::String>(),
                    desktop_page::kMaxMessageBytes)) {
        return;
      }
      json = gin::V8ToString(isolate, value);
    }
    Host()->Post(kind, json);
  }

  mojo::AssociatedReceiverSet<desktop_page::mojom::PageAgent> receivers_;
  mojo::AssociatedRemote<desktop_page::mojom::PageHost> host_;
  v8::Global<v8::Function> receive_;
  v8::Global<v8::Context> context_;
  ardiacore::PageScriptReport<blink::DocumentToken> page_script_;
  bool waits_for_input_ = false;
  void (*const configure_world_)();
  raw_ptr<content::RenderFrame> registered_frame_;
  base::WeakPtrFactory<DesktopPageAgent> document_weak_factory_{this};
  base::WeakPtrFactory<DesktopPageAgent> weak_factory_{this};
};

}

bool HasDesktopPageScript() {
  return !Script().code.IsEmpty();
}

void CreateDesktopPageAgent(content::RenderFrame* frame,
                            void (*configure_world)()) {
  new DesktopPageAgent(frame, configure_world);
}

void RunDesktopPageAgentAtDocumentStart(content::RenderFrame* frame) {
  if (DesktopPageAgent* agent = DesktopPageAgent::For(frame)) {
    agent->RunAtDocumentStart();
  }
}

void WakeDesktopPageAgent(blink::WebLocalFrame* subframe) {
  content::RenderFrame* frame =
      subframe ? content::RenderFrame::FromWebFrame(subframe) : nullptr;
  if (DesktopPageAgent* agent = frame ? DesktopPageAgent::For(frame) : nullptr) {
    agent->Wake();
  }
}

}
