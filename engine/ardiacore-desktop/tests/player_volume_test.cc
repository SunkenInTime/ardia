#undef NDEBUG
#include <cassert>
#include <cstddef>
#include <limits>
#include <map>
#include <optional>
#include <utility>

#include "ardia/desktop/ac_desktop_media_policy.h"

namespace media = ardia::desktop_media;

struct Player {
  std::optional<double> volume;
  bool playing = false;
  bool has_audio = false;
  size_t started = 0;
};

const Player* Latest(const std::map<int, Player>& players, auto accepts) {
  const Player* latest = nullptr;
  for (const auto& [id, player] : players) {
    if (player.started && player.has_audio && accepts(player) && (!latest || player.started > latest->started)) latest = &player;
  }
  return latest;
}

constexpr size_t kEvents = 7;
constexpr size_t kPlayers = 2;

void Walk(size_t order, size_t length) {
  media::DesktopPlayerVolumes<int> volumes;
  std::map<int, Player> players;
  for (size_t at = 1; at <= length; ++at, order /= kPlayers * kEvents) {
    const int id = order % kPlayers;
    const double loud = 0.25 + 0.5 * id;
    const auto known = players.find(id);
    const bool exists = known != players.end();
    switch (order / kPlayers % kEvents) {
      case 0:
        volumes.Note(id, 0);
        players[id].volume = 0;
        break;
      case 1:
        volumes.Note(id, loud);
        players[id].volume = loud;
        break;
      case 2:
        volumes.Start(id, true);
        players[id] = {players[id].volume, true, true, at};
        break;
      case 3:
        volumes.Start(id, false);
        players[id] = {players[id].volume, true, false, at};
        break;
      case 4:
        volumes.Stop(id);
        if (exists) known->second.playing = false;
        break;
      case 5:
        volumes.SetHasAudio(id, true);
        if (exists) known->second.has_audio = true;
        break;
      case 6:
        volumes.Forget(id);
        players.erase(id);
        break;
    }
    const Player* expected = Latest(players, [](const Player& player) { return player.playing && player.volume.value_or(0) > 0; });
    if (!expected) expected = Latest(players, [](const Player& player) { return player.playing; });
    if (!expected) expected = Latest(players, [](const Player&) { return true; });
    assert(volumes.Heard() == (expected ? expected->volume : std::nullopt));
  }
}

int main() {
  constexpr size_t kLength = 5;
  size_t orders = 1;
  for (size_t at = 0; at < kLength; ++at) orders *= kPlayers * kEvents;
  for (size_t order = 0; order < orders; ++order) Walk(order, kLength);

  media::DesktopPlayerVolumes<int> volumes;
  volumes.Start(1, true);
  assert(!volumes.Heard());
  for (const auto& [said, kept] : {std::pair(0.42, 0.42), {0.4249, 0.42}, {1.7, 1.0}, {-1.0, 0.0}}) {
    volumes.Note(1, said);
    assert(volumes.Heard() == kept);
  }
  volumes.Note(1, std::numeric_limits<double>::quiet_NaN());
  volumes.Note(1, std::numeric_limits<double>::infinity());
  assert(volumes.Heard() == 0.0);

  media::DesktopMediaSessionSample sample;
  sample.active = sample.playing = true;
  const auto unknown = media::BuildDesktopNowPlaying(sample);
  assert(!unknown->volume);
  sample.volume = 0.5;
  const auto known = media::BuildDesktopNowPlaying(sample);
  assert(known->volume == 0.5);
  assert(!media::SameDesktopNowPlaying(unknown, known));
  assert(media::SameDesktopNowPlaying(known, media::BuildDesktopNowPlaying(sample)));
  sample.volume = 0.51;
  assert(!media::SameDesktopNowPlaying(known, media::BuildDesktopNowPlaying(sample)));
}
