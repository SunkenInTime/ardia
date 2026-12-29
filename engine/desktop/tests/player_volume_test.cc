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
  bool started = false;
  size_t order = 0;
};

const Player* Latest(const std::map<int, Player>& players, auto accepts) {
  const Player* latest = nullptr;
  for (const auto& [id, player] : players) {
    if (player.volume && player.started && player.has_audio && accepts(player) && (!latest || player.order > latest->order)) latest = &player;
  }
  return latest;
}

constexpr size_t kEvents = 7;
constexpr size_t kPlayers = 2;

void Walk(size_t order, size_t length) {
  media::DesktopPlayerVolumes<int> volumes;
  std::map<int, Player> players;
  const auto turn = [&](int id, double volume, size_t at) {
    Player& player = players[id];
    if (player.playing && (player.volume.value_or(0) > 0) != (volume > 0)) player.order = at;
    player.volume = volume;
  };
  for (size_t at = 1; at <= length; ++at, order /= kPlayers * kEvents) {
    const int id = order % kPlayers;
    const double loud = 0.25 + 0.5 * id;
    const auto known = players.find(id);
    const bool exists = known != players.end();
    switch (order / kPlayers % kEvents) {
      case 0:
        volumes.Note(id, 0);
        turn(id, 0, at);
        break;
      case 1:
        volumes.Note(id, loud);
        turn(id, loud, at);
        break;
      case 2:
        volumes.Start(id, true);
        players[id] = {players[id].volume, true, true, true, at};
        break;
      case 3:
        volumes.Start(id, false);
        players[id] = {players[id].volume, true, false, true, at};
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
    const Player* expected = Latest(players, [](const Player& player) { return player.playing && *player.volume > 0; });
    if (!expected) expected = Latest(players, [](const Player& player) { return player.playing; });
    if (!expected) expected = Latest(players, [](const Player& player) { return *player.volume > 0; });
    if (!expected) expected = Latest(players, [](const Player&) { return true; });
    assert(volumes.Heard() == (expected ? expected->volume : std::nullopt));
    const std::optional<int> player = volumes.HeardPlayer();
    assert(player.has_value() == (expected != nullptr) && (!expected || &players.at(*player) == expected));
  }
}

int main() {
  constexpr size_t kLength = 6;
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

  media::DesktopPlayerVolumes<int> pair;
  pair.Note(1, 0.5);
  pair.Start(1, true);
  pair.Note(2, 0.5);
  pair.Start(2, true);
  pair.Note(2, 0);
  pair.Note(1, 0);
  assert(pair.HeardPlayer() == 1);
  pair.Note(1, 0.004);
  assert(pair.HeardPlayer() == 1 && pair.Heard() == 0.0);
  pair.Stop(1);
  pair.Stop(2);
  pair.Note(2, 0.5);
  assert(pair.HeardPlayer() == 1);
  pair.Start(3, true);
  assert(pair.HeardPlayer() == 1);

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
