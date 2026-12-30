#include <algorithm>
#include <array>
#include <cassert>
#include <optional>
#include <vector>

#include "base/memory/weak_ptr.h"

namespace media_session::mojom {
enum class MediaAudioVideoState { kAudioOnly, kAudioVideo, kVideoOnly };
enum class MediaPlaybackState { kPlaying, kPaused };
struct MediaSessionInfo {
  enum class SessionState { kActive, kDucking, kInactive, kSuspended };
  SessionState state = SessionState::kActive;
  MediaPlaybackState playback_state = MediaPlaybackState::kPlaying;
  bool muted = false;
  std::optional<std::vector<MediaAudioVideoState>> audio_video_states;
};
}

namespace content {
struct RenderFrameHost {
  bool live = false;
  template <class F>
  void ForEachRenderFrameHost(F visit) {
    visit(this);
  }
};

bool ArdiaFrameHasLiveConnection(RenderFrameHost* frame) {
  return frame->live;
}

struct MediaSession;
struct WebContents {
  MediaSession* session = nullptr;
  bool muted = false;
  RenderFrameHost frame;
  bool IsAudioMuted() const { return muted; }
  RenderFrameHost* GetPrimaryMainFrame() { return &frame; }
};

struct MediaSession {
  media_session::mojom::MediaSessionInfo* info;
  int reads = 0;
  static MediaSession* GetIfExists(WebContents* tab) { return tab->session; }
  auto* GetMediaSessionInfoSync() {
    ++reads;
    return info;
  }
};
}

struct PageNode {
  content::WebContents* contents;
  base::WeakPtr<content::WebContents> GetWebContents() const {
    return base::WeakPtr(contents);
  }
};

#include "page.inc"

enum class InfiniteTabFreezingStatus { kInactive, kActiveWithPeriodicUnfreezing };

bool CanFreeze(const std::array<const PageNode*, 2>& connected_pages,
               bool is_in_periodic_unfreeze = false,
               InfiniteTabFreezingStatus infinite_tab_freezing_status_ =
                   InfiniteTabFreezingStatus::kActiveWithPeriodicUnfreezing) {
  bool has_live_connection = false;
  for (const PageNode* visited_page : connected_pages) {
    has_live_connection =
        has_live_connection || ArdiaPageHasLiveConnection(visited_page);
  }
#include "decision.inc"
}

int main() {
  using namespace media_session::mojom;
  using State = MediaSessionInfo::SessionState;
  using Tracks = MediaAudioVideoState;
  using Playback = MediaPlaybackState;
  MediaSessionInfo info;
  content::MediaSession session{&info};
  content::WebContents tab, sibling;
  tab.session = &session;
  PageNode page{&tab}, other{&sibling}, gone{nullptr};
  info.audio_video_states = {{Tracks::kAudioOnly}};
  assert(!CanFreeze({&other, &page}));
  session.reads = 0;
  assert(!CanFreeze({&page, &other}, false, InfiniteTabFreezingStatus::kInactive));
  assert(session.reads == 0);
  info.playback_state = Playback::kPaused;
  assert(CanFreeze({&other, &page}));
  for (auto state : {State::kActive, State::kDucking, State::kInactive,
                     State::kSuspended}) {
    info.state = state;
    for (int mask = 0; mask < 256; ++mask) {
      tab.muted = mask & 1;
      info.muted = mask & 2;
      info.playback_state = mask & 4 ? Playback::kPaused : Playback::kPlaying;
      sibling.frame.live = mask & 8;
      const bool periodic = mask & 16;
      const bool audio_only = mask & 64;
      const bool audio_video = mask & 128;
      auto& tracks = info.audio_video_states.emplace();
      if (mask & 32) tracks.push_back(Tracks::kVideoOnly);
      if (audio_only) tracks.push_back(Tracks::kAudioOnly);
      if (audio_video) tracks.push_back(Tracks::kAudioVideo);
      const bool silent = tab.muted || info.muted || (!audio_only && !audio_video);
      const bool stopped = state == State::kInactive || state == State::kSuspended ||
                           info.playback_state == Playback::kPaused;
      const bool eligible = !sibling.frame.live && !periodic && (silent || stopped);
      assert(CanFreeze({&page, &other}, periodic) == eligible);
      assert(CanFreeze({&other, &page}, periodic) == eligible);
    }
  }
  tab.muted = false;
  info = {};
  assert(CanFreeze({&page, &gone}));
  session.info = nullptr;
  assert(CanFreeze({&page, &gone}));
  tab.session = nullptr;
  assert(CanFreeze({&page, &gone}));
}
