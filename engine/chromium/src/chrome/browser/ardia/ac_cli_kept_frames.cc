// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_cli_kept_frames.h"

#include <map>
#include <memory>
#include <vector>

#include "base/no_destructor.h"
#include "components/viz/common/surfaces/frame_sink_id.h"
#include "components/viz/host/host_frame_sink_manager.h"
#include "content/public/browser/context_factory.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/render_widget_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "ui/compositor/compositor.h"

namespace ardia {

namespace {

class HeldTab;

std::map<content::WebContents*, std::unique_ptr<HeldTab>>& HeldTabs() {
  static base::NoDestructor<
      std::map<content::WebContents*, std::unique_ptr<HeldTab>>>
      held;
  return *held;
}

void SendKeptFrames() {
  static base::NoDestructor<std::vector<viz::FrameSinkId>> sent;
  std::vector<viz::FrameSinkId> kept;
  for (const auto& [contents, tab] : HeldTabs()) {
    content::RenderFrameHost* frame = contents->GetPrimaryMainFrame();
    content::RenderWidgetHost* widget =
        frame ? frame->GetRenderWidgetHost() : nullptr;
    if (widget && widget->GetFrameSinkId().is_valid()) {
      kept.push_back(widget->GetFrameSinkId());
    }
  }
  ui::ContextFactory* factory = content::GetContextFactory();
  viz::HostFrameSinkManager* manager =
      factory ? factory->GetHostFrameSinkManager() : nullptr;
  if (!manager || kept == *sent) {
    return;
  }
  *sent = kept;
  manager->KeepUndrawnFrames(kept);
}

class HeldTab : public content::WebContentsObserver {
 public:
  explicit HeldTab(content::WebContents* contents)
      : content::WebContentsObserver(contents) {}
  HeldTab(const HeldTab&) = delete;
  HeldTab& operator=(const HeldTab&) = delete;
  ~HeldTab() override = default;

  void RenderFrameHostChanged(content::RenderFrameHost* old_host,
                              content::RenderFrameHost* new_host) override {
    SendKeptFrames();
  }

  void WebContentsDestroyed() override {
    HeldTabs().erase(web_contents());
    SendKeptFrames();
  }
};

}

void KeepHeldTabFrames(content::WebContents* contents, bool held) {
  if (!held) {
    HeldTabs().erase(contents);
  } else if (!HeldTabs().contains(contents)) {
    HeldTabs().emplace(contents, std::make_unique<HeldTab>(contents));
  }
  SendKeptFrames();
}

}
