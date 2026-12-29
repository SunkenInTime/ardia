#undef NDEBUG
#include <cassert>
#include <cstddef>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

namespace media_session::mojom {
struct MediaSessionInfo {
  enum class SessionState { kActive, kDucking, kSuspended, kInactive };
  SessionState state = SessionState::kInactive;
};
}

struct MediaSession;
struct WebContentsImpl {
  bool muted = false;
  std::unique_ptr<MediaSession> session;
  bool IsAudioMuted() const { return muted; }
};

struct MediaSession {
  using Info = media_session::mojom::MediaSessionInfo;
  std::map<int, bool> players;
  static MediaSession* GetIfExists(WebContentsImpl* contents) { return contents->session.get(); }
  std::unique_ptr<Info> GetMediaSessionInfoSync() const {
    auto info = std::make_unique<Info>();
    if (players.empty()) return info;
    info->state = Info::SessionState::kSuspended;
    for (const auto& [id, paused] : players) {
      if (!paused) info->state = Info::SessionState::kActive;
    }
    return info;
  }
};

struct MediaSessionController {
  int id;
  WebContentsImpl* web_contents_;
  bool has_audio_ = true;
  bool is_paused_ = true;
  bool is_playback_in_progress_ = false;
  bool keeps_session_while_muted_ = false;

  void set_keeps_session_while_muted(bool keeps) { keeps_session_while_muted_ = keeps; }
  bool IsMediaSessionNeeded() const {
    if (!is_playback_in_progress_) return false;
    PATCHED_NEEDS_SESSION
  }
  void AddOrRemovePlayer() {
    if (!web_contents_->session) web_contents_->session = std::make_unique<MediaSession>();
    if (IsMediaSessionNeeded()) web_contents_->session->players[id] = is_paused_;
    else web_contents_->session->players.erase(id);
  }
  void WebContentsMutedStateChanged(bool) { AddOrRemovePlayer(); }
};

PATCHED_HAS_SESSION

struct Manager {
  WebContentsImpl* web_contents_;
  std::map<int, std::unique_ptr<MediaSessionController>> controllers_map_;
  bool keeps_session_while_muted_ = false;

  MediaSessionController* FindOrCreateController(int id) {
    auto it = controllers_map_.find(id);
    if (it == controllers_map_.end()) {
      it = controllers_map_.emplace(id, std::make_unique<MediaSessionController>(id, web_contents_)).first;
      PATCHED_NEW_PLAYER
    }
    return it->second.get();
  }
  void WebContentsMutedStateChanged(bool muted) {
    PATCHED_MUTED
    for (auto& entry : controllers_map_) entry.second->WebContentsMutedStateChanged(muted);
  }
};

enum class Step { kMute, kUnmute, kPlay, kPause, kEnd, kNextSong };

void Walk(const std::vector<Step>& steps) {
  WebContentsImpl tab;
  Manager manager{&tab, {}};
  int song = 1;
  bool heard_when_muted = false;
  for (const Step step : steps) {
    const std::map<int, bool> before = tab.session ? tab.session->players : std::map<int, bool>();
    MediaSessionController* player = manager.FindOrCreateController(song);
    switch (step) {
      case Step::kMute:
      case Step::kUnmute: {
        const bool muted = step == Step::kMute;
        if (tab.muted == muted) break;
        tab.muted = muted;
        heard_when_muted = muted && !before.empty();
        manager.WebContentsMutedStateChanged(muted);
        if (heard_when_muted) assert(tab.session->players == before);
        break;
      }
      case Step::kNextSong:
        player->is_playback_in_progress_ = false;
        player->is_paused_ = true;
        player->AddOrRemovePlayer();
        manager.controllers_map_.erase(song++);
        player = manager.FindOrCreateController(song);
        [[fallthrough]];
      case Step::kPlay:
        player->is_playback_in_progress_ = true;
        player->is_paused_ = false;
        player->AddOrRemovePlayer();
        break;
      case Step::kPause:
        if (!player->is_playback_in_progress_) break;
        player->is_paused_ = true;
        if (tab.session->players.contains(song)) tab.session->players[song] = true;
        break;
      case Step::kEnd:
        player->is_playback_in_progress_ = false;
        player->is_paused_ = true;
        player->AddOrRemovePlayer();
        break;
    }
    player = manager.FindOrCreateController(song);
    const bool shown = tab.session && tab.session->players.contains(song);
    assert(shown == (player->is_playback_in_progress_ && (!tab.muted || heard_when_muted)));
    if (shown) assert(tab.session->players.at(song) == player->is_paused_);
  }
}

int main() {
  constexpr size_t kSteps = 6;
  constexpr size_t kLength = 7;
  size_t orders = 1;
  for (size_t at = 0; at < kLength; ++at) orders *= kSteps;
  for (size_t order = 0; order < orders; ++order) {
    std::vector<Step> steps;
    for (size_t at = 0, left = order; at < kLength; ++at, left /= kSteps) steps.push_back(static_cast<Step>(left % kSteps));
    Walk(steps);
  }
}
