// Copyright 2026 Ardia. Apache-2.0.

#include "ardia/core/ac_resize_acks.h"

#include <utility>

#include "base/memory/raw_ptr.h"
#include "base/process/kill.h"
#include "base/scoped_observation.h"
#include "content/public/browser/page.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/render_widget_host.h"
#include "content/public/browser/render_widget_host_observer.h"
#include "content/public/browser/visibility.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"

namespace ardiacore {
namespace {

class ResizeAckWatch : public content::WebContentsObserver,
                       public content::RenderWidgetHostObserver,
                       public content::WebContentsUserData<ResizeAckWatch> {
 public:
  ResizeAckWatch(const ResizeAckWatch&) = delete;
  ResizeAckWatch& operator=(const ResizeAckWatch&) = delete;
  ~ResizeAckWatch() override = default;

  void PrimaryMainFrameWasResized(bool width_changed) override {
    if (!width_changed) {
      return;
    }
    content::RenderFrameHost* frame = web_contents()->GetPrimaryMainFrame();
    content::RenderWidgetHost* widget = frame ? frame->GetRenderWidgetHost() : nullptr;
    if (!widget) {
      return;
    }
    if (!observation_.IsObservingSource(widget)) {
      observation_.Reset();
      observation_.Observe(widget);
    }
    sent_to_ = widget;
    sent_at_ = base::TimeTicks::Now();
  }

  void RenderWidgetHostDidUpdateVisualProperties(content::RenderWidgetHost* widget) override {
    if (std::exchange(ack_may_be_stale_, false)) {
      DropPending();
      return;
    }
    if (sent_at_.is_null() || widget != sent_to_) {
      return;
    }
    const base::TimeDelta latency = base::TimeTicks::Now() - sent_at_;
    DropPending();
    acked_.Run(latency);
  }

  void RenderWidgetHostDestroyed(content::RenderWidgetHost*) override {
    observation_.Reset();
    ack_may_be_stale_ = false;
    DropPending();
  }

  void RenderFrameHostChanged(content::RenderFrameHost*, content::RenderFrameHost* new_host) override {
    if (new_host && new_host->IsInPrimaryMainFrame()) {
      observation_.Reset();
      ack_may_be_stale_ = false;
      DropPending();
    }
  }

  void PrimaryPageChanged(content::Page&) override { DropPending(); }

  void PrimaryMainFrameRenderProcessGone(base::TerminationStatus) override {
    observation_.Reset();
    ack_may_be_stale_ = false;
    DropPending();
  }

  void OnVisibilityChanged(content::Visibility visibility) override {
    if (visibility == content::Visibility::HIDDEN) {
      ack_may_be_stale_ = ack_may_be_stale_ || !sent_at_.is_null();
      DropPending();
    }
  }

 private:
  friend class content::WebContentsUserData<ResizeAckWatch>;

  ResizeAckWatch(content::WebContents* contents, ResizeAcked acked)
      : content::WebContentsObserver(contents),
        content::WebContentsUserData<ResizeAckWatch>(*contents),
        acked_(std::move(acked)) {}

  void DropPending() {
    sent_to_ = nullptr;
    sent_at_ = base::TimeTicks();
  }

  ResizeAcked acked_;
  raw_ptr<content::RenderWidgetHost> sent_to_ = nullptr;
  base::TimeTicks sent_at_;
  bool ack_may_be_stale_ = false;
  base::ScopedObservation<content::RenderWidgetHost, content::RenderWidgetHostObserver>
      observation_{this};

  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(ResizeAckWatch);

}

void WatchResizeAcks(content::WebContents* contents, ResizeAcked acked) {
  ResizeAckWatch::CreateForWebContents(contents, std::move(acked));
}

}
