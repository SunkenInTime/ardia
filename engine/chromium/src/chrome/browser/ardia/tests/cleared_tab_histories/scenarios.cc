#include "chrome/browser/ardia/ac_tab_history_files.h"
#include "fake_base.h"

using namespace ardia;

namespace {

const base::FilePath kProfile = {"profile"};
const std::string kFolder = "profile/Ardia Tab History";
const std::string kFirst = kFolder + "/first";
const std::string kSecond = kFolder + "/second";
const std::string kMarker = "profile/Ardia Tab History Cleared";
const std::string kNote = "profile/Ardia Tab History Uncleared";

base::SequencedTaskRunner& Runner() {
  return *base::SequencedTaskRunner::GetCurrentDefault();
}

bool RunNext(std::deque<std::function<void()>>& queue) {
  if (queue.empty()) {
    return false;
  }
  auto next = std::move(queue.front());
  queue.pop_front();
  next();
  return true;
}

void Finish() {
  while (RunNext(Runner().replies) || RunNext(Runner().tasks)) {
  }
}

struct World {
  World() {
    base::g_disk = {};
    Runner().tasks.clear();
    Restart();
    Finish();
  }

  std::optional<std::string> Generation() const { return TabHistoryGeneration(kProfile); }

  static std::string OnDisk(const std::string& path) {
    auto found = base::g_disk.files.find(path);
    return found == base::g_disk.files.end() ? "" : found->second;
  }

  void Restart() {
    StopArdia();
    LoadTabHistoryGeneration(kProfile, base::TimeDelta());
  }

  void StopArdia() {
    while (RunNext(Runner().tasks)) {
    }
    clear_is_lost |= OldFileLeft() && OnDisk(kMarker) == marker_before && OnDisk(kNote) == note_before;
    Runner().replies.clear();
    Runner().delayed.clear();
    for (const auto& forget : base::g_forget_statics) {
      forget();
    }
  }

  void Clear() {
    kept.clear();
    clear_is_lost = false;
    marker_before = OnDisk(kMarker);
    note_before = OnDisk(kNote);
    cleared_at = ++clock;
    ClearTabHistory(kProfile);
  }

  void Save() {
    ++clock;
    if (!Generation()) {
      return;
    }
    for (const std::string& path : {kFirst, kSecond}) {
      const std::string data = *Generation() + "|" + std::to_string(clock);
      Runner().tasks.push_back([this, path, data, before = cleared_at] {
        if (WriteTabHistory({path}, data) && before == cleared_at) {
          kept[path] = data;
        }
      });
    }
  }

  void Retry() {
    for (auto& [wait, task] : std::exchange(Runner().delayed, {})) {
      task();
    }
  }

  bool OldFileLeft(std::optional<std::string> counting = std::nullopt) const {
    return std::ranges::any_of(base::FilesIn({kFolder}), [&](const base::FilePath& path) {
      const std::string& data = base::g_disk.files.at(path.path);
      const size_t end = data.find('|');
      return std::stoi(data.substr(end + 1)) < cleared_at && (!counting || data.substr(0, end) == *counting);
    });
  }

  std::optional<std::string> Asked() const {
    std::optional<std::string> answer;
    AskTabHistoryGeneration(kProfile, [&answer](std::optional<std::string> generation) { answer = generation; });
    Finish();
    return answer;
  }

  void Check(const std::string& steps) const {
    for (const auto& [path, data] : kept) {
      if (OnDisk(path) != data || (Generation() && !data.starts_with(*Generation() + "|"))) {
        std::fprintf(stderr, "a new file was lost: %s\n", steps.c_str());
        assert(false);
      }
    }
    if (Generation() && OldFileLeft(Generation())) {
      std::fprintf(stderr, "a cleared file still counts: %s\n", steps.c_str());
      assert(false);
    }
  }

  void CheckAllGone(const std::string& steps) const {
    Check(steps);
    if (!Generation() || !Runner().delayed.empty() || OnDisk(kMarker) != *Generation() || !OnDisk(kNote).empty() || OldFileLeft()) {
      std::fprintf(stderr, "a clear wasn't finished: %s\n", steps.c_str());
      assert(false);
    }
  }

  std::map<std::string, std::string> kept;
  std::string marker_before;
  std::string note_before;
  int clock = 0;
  int cleared_at = 0;
  bool clear_is_lost = false;
};

void Toggle(std::set<std::string>& held, const std::string& path) {
  if (!held.erase(path)) {
    held.insert(path);
  }
}

void InheritAnUnfinishedClear(World& world) {
  world.cleared_at = world.clock = 1;
  base::g_disk.files = {{kMarker, "previous"}, {kNote, "previous"}, {kFirst, "older|0"}};
  base::g_disk.stuck = {kFirst};
}

void EveryOrderOf(const std::string& possible, int length, bool overlapping, bool inherited = false) {
  size_t orders = 1;
  for (int i = 0; i < length; ++i) {
    orders *= possible.size();
  }
  for (size_t order = 0; order < orders; ++order) {
    World world;
    if (inherited) {
      InheritAnUnfinishedClear(world);
      world.Restart();
    } else {
      world.Save();
    }
    Finish();
    std::string steps = inherited ? "inherited " : "";
    size_t rest = order;
    for (int i = 0; i < length && !world.clear_is_lost; ++i, rest /= possible.size()) {
      const char step = possible[rest % possible.size()];
      steps += step;
      switch (step) {
        case 's': world.Save(); break;
        case 'c': world.Clear(); break;
        case 'r': world.Restart(); break;
        case 't': world.Retry(); break;
        case 'd': Toggle(base::g_disk.stuck, kFirst); break;
        case 'l': Toggle(base::g_disk.locked, kFirst); break;
        case 'm': Toggle(base::g_disk.stuck, kMarker); break;
        case 'n': Toggle(base::g_disk.stuck, kNote); break;
        case 'M': Toggle(base::g_disk.locked, kMarker); break;
        case 'N': Toggle(base::g_disk.locked, kNote); break;
        case 'f': base::g_disk.writes_left = base::g_disk.writes_left ? std::nullopt : std::optional<int>(0); break;
        case 'w': RunNext(Runner().tasks); break;
        case 'a': RunNext(Runner().replies); break;
      }
      if (!overlapping) {
        Finish();
      }
      if (!world.clear_is_lost) {
        world.Check(steps);
      }
    }
    if (world.clear_is_lost) {
      continue;
    }
    Finish();
    world.Check(steps + " finished");
    base::g_disk.stuck.clear();
    base::g_disk.locked.clear();
    base::g_disk.writes_left.reset();
    for (int tries = 0; tries < 3; ++tries) {
      world.Retry();
      Finish();
    }
    if (world.cleared_at > 0) {
      world.CheckAllGone(steps + " freed, tried again");
    }
    world.Restart();
    assert(!world.clear_is_lost);
    const std::optional<std::string> asked = world.Asked();
    assert(asked && asked == world.Generation());
    if (world.cleared_at > 0) {
      world.CheckAllGone(steps + " freed, restarted");
    }
  }
}

void AnUnfinishedClearNeverMakesAnOldMarkerCountAgain() {
  World world;
  base::g_disk.files = {{kMarker, "c1001"}, {kFirst, "c1001|0"}};
  base::g_disk.locked = {kMarker};
  world.Restart();
  Finish();
  assert(!world.Generation() && !world.Asked());
  base::g_disk.stuck = {kFirst};
  world.Clear();
  Finish();
  assert(!world.Generation());
  base::g_disk.locked.clear();
  world.Restart();
  Finish();
  assert(world.Generation() && world.Generation() != "c1001" && world.OldFileLeft() && !world.OldFileLeft(world.Generation()));
}

void AnEarlyQuestionOnlyGetsAFinishedClear() {
  const std::pair<std::string, bool> notes[] = {
      {"", true}, {"same", true}, {"same\n", true}, {"same\n=same", true}, {"other", false}, {"other\n", true}, {"other\n=same", false}, {"other\n=earlier", true}, {"other\n=", true}};
  for (const auto& [note, counts] : notes) {
    World world;
    base::g_disk.files = {{kMarker, "same"}, {kFirst, "same|0"}};
    if (!note.empty()) {
      base::g_disk.files[kNote] = note;
    }
    world.StopArdia();
    const std::optional<std::string> asked = world.Asked();
    assert(asked == (counts ? std::optional<std::string>("same") : std::nullopt));
    world.Restart();
    Finish();
    assert(world.Generation() && (world.Generation() == "same") == counts);
  }
}

void NothingIsSavedUntilTheClearIsOnDisk() {
  World world;
  world.Save();
  Finish();
  base::g_disk.stuck = {kFirst, kMarker, kNote};
  world.Clear();
  Finish();
  world.Save();
  Finish();
  assert(!world.Generation() && world.kept.empty() && !base::g_disk.files.contains(kSecond));
  base::g_disk.stuck.clear();
  world.Retry();
  Finish();
  world.Save();
  Finish();
  assert(world.kept.size() == 2);
  base::g_disk.locked = {kFirst, kSecond};
  world.Restart();
  Finish();
  world.Check("a restart with unreadable files");
}

void TheMarkerAloneKeepsNewListsAndRemembersTheOldFiles() {
  World world;
  world.Save();
  Finish();
  base::g_disk.stuck = {kFirst, kNote};
  world.Clear();
  Finish();
  world.Save();
  Finish();
  assert(world.Generation() && world.kept.size() == 1 && world.kept.contains(kSecond));
  world.Restart();
  Finish();
  assert(world.OnDisk(kNote).empty() && world.OldFileLeft());
  world.Check("a restart without a note");
  base::g_disk.stuck.clear();
  world.Restart();
  Finish();
  world.CheckAllGone("a restart without a note, freed");
}

void ALostMarkerNeverMakesOldFilesCount() {
  for (const std::string& note : {"cleared\n=before", "cleared\n"}) {
    World world;
    base::g_disk.files = {{kNote, note}, {kFirst, "|0"}};
    world.StopArdia();
    assert(!world.Asked());
    world.Restart();
    Finish();
    assert(world.Generation() && !world.Generation()->empty() && base::g_disk.files.size() == 1);
  }
}

void NothingIsSavedThatTheNextStartWouldClear() {
  World world;
  base::g_disk.files[kMarker] = "before";
  base::g_disk.locked = {kMarker};
  world.Clear();
  Finish();
  base::g_disk.locked.clear();
  base::g_disk.stuck = {kNote};
  world.Clear();
  Finish();
  world.Save();
  Finish();
  assert(!world.Generation() && world.kept.empty());
  world.Restart();
  Finish();
  world.Check("a restart with a note nobody can place");
  base::g_disk.stuck.clear();
  world.Retry();
  Finish();
  world.Save();
  Finish();
  assert(world.kept.size() == 2);
  world.CheckAllGone("a note nobody could place, freed");
}

void AnOlderEnginesClearIsNotClearedAgain() {
  for (const std::string& before : {"", "before"}) {
    for (bool marker_written : {true, false}) {
      for (bool cleared_there : {true, false}) {
        World world;
        if (!before.empty()) {
          base::g_disk.files[kMarker] = before;
          world.Restart();
          Finish();
        }
        world.Save();
        Finish();
        base::g_disk.stuck = {kFirst};
        if (!marker_written) {
          base::g_disk.stuck.insert(kMarker);
        }
        world.Clear();
        Finish();
        assert(world.Generation().has_value() == marker_written && !world.OnDisk(kNote).empty());
        const std::string there = cleared_there ? "older" : marker_written ? *world.Generation() : before;
        world.StopArdia();
        base::g_disk.stuck.clear();
        const std::string saved = there + "|" + std::to_string(++world.clock);
        if (cleared_there) {
          base::g_disk.files[kMarker] = there;
        }
        base::g_disk.files[kSecond] = saved;
        const bool valid = cleared_there || marker_written;
        if (valid) {
          world.kept[kSecond] = saved;
        }
        world.Restart();
        Finish();
        assert(world.Generation() && (world.Generation() == there) == valid);
        assert(base::g_disk.files.contains(kSecond) == valid);
        world.CheckAllGone("back from an older engine");
      }
    }
  }
}

void TheEngineBeforeThisNoteKeepsNewLists() {
  const auto finished_there = [] {
    const std::string note = base::TrimWhitespaceASCII(World::OnDisk(kNote), base::TRIM_ALL);
    return note.empty() || note == base::TrimWhitespaceASCII(World::OnDisk(kMarker), base::TRIM_ALL);
  };
  for (const std::string& first_stuck : {kFirst, kMarker, kNote}) {
    World world;
    base::g_disk.files[kMarker] = "before";
    world.Restart();
    Finish();
    world.Save();
    Finish();
    base::g_disk.stuck = {kFirst, first_stuck};
    world.Clear();
    Finish();
    assert(finished_there() == (first_stuck != kMarker));
    base::g_disk.stuck = {kFirst};
    world.Retry();
    Finish();
    world.Save();
    Finish();
    assert(world.kept.contains(kSecond) && world.OldFileLeft() && !world.OnDisk(kNote).empty() && finished_there());
  }
}

void ANoteThatCanNotBeShortenedCostsNoLists() {
  for (bool disk_full : {true, false}) {
    World world;
    base::g_disk.files[kMarker] = "before";
    world.Restart();
    Finish();
    world.Save();
    Finish();
    base::g_disk.stuck = {kFirst};
    if (disk_full) {
      base::g_disk.writes_left = 2;
    } else {
      base::g_disk.stuck_once_written = {kNote};
    }
    world.Clear();
    Finish();
    base::g_disk.writes_left.reset();
    assert(world.OnDisk(kNote).empty() == disk_full && world.OldFileLeft());
    world.Save();
    Finish();
    assert(world.Generation() && world.kept.contains(kSecond));
    world.Restart();
    Finish();
    assert(world.kept.contains(kSecond));
    world.Check("a restart with a note that could not be shortened");
    base::g_disk.stuck.clear();
    world.Retry();
    Finish();
    world.CheckAllGone("a note that could not be shortened, freed");
  }
}

void AClearFromTheEngineBeforeIsStillFinishedAfterAFullDisk() {
  for (bool disk_full : {true, false}) {
    World world;
    InheritAnUnfinishedClear(world);
    if (disk_full) {
      base::g_disk.writes_left = 0;
    }
    world.Restart();
    Finish();
    assert(world.Generation() == "previous" && world.OldFileLeft() && !world.OnDisk(kNote).empty());
    world.StopArdia();
    base::g_disk.writes_left.reset();
    base::g_disk.stuck.clear();
    world.Restart();
    Finish();
    world.CheckAllGone("a clear from the engine before, disk freed");
  }
}

void AProfileThatCanNotBeLookedAtIsNotTakenForDeleted() {
  World world;
  world.Save();
  Finish();
  base::g_disk.stuck = {kFirst, kMarker};
  base::g_disk.locked = {kProfile.path};
  world.Clear();
  Finish();
  assert(!world.Generation() && Runner().delayed.size() == 1);
  base::g_disk.stuck.clear();
  base::g_disk.locked.clear();
  world.Retry();
  Finish();
  world.CheckAllGone("a profile that could not be looked at");
}

void ItWaitsLongerEachTimeAndANewerClearTakesOver() {
  World world;
  world.Save();
  Finish();
  base::g_disk.stuck.insert(kFirst);
  world.Clear();
  Finish();
  for (int wait : {1, 2, 4, 8}) {
    assert(Runner().delayed.size() == 1 && Runner().delayed[0].first == wait);
    world.Retry();
    Finish();
  }
  world.Clear();
  Finish();
  assert(Runner().delayed.size() == 2);
  world.Retry();
  Finish();
  assert(Runner().delayed.size() == 1 && Runner().delayed[0].first == 2);
}

void ADeletedProfileIsNotBroughtBack() {
  for (const std::string& stuck : {kFirst, kMarker}) {
    for (bool while_it_tries : {false, true}) {
      World world;
      world.Save();
      Finish();
      base::g_disk.files[kMarker] = "old";
      base::g_disk.stuck.insert(stuck);
      world.Clear();
      Finish();
      if (while_it_tries) {
        base::g_disk.profile_goes_after_a_look = true;
      } else {
        base::g_disk = {};
        base::g_disk.profile_exists = false;
      }
      for (int tries = 0; tries < 2; ++tries) {
        world.Retry();
        Finish();
      }
      assert(!base::g_disk.profile_exists && base::g_disk.files.empty() && Runner().delayed.empty());
    }
  }
}

void AFailedWriteLeavesNothingBehind() {
  for (const std::string& stuck : {std::string(), kFirst}) {
    World world;
    world.Save();
    Finish();
    const auto before = base::g_disk.files;
    if (stuck.empty()) {
      base::g_disk.writes_left = 0;
    } else {
      base::g_disk.stuck.insert(stuck);
    }
    assert(!WriteTabHistory({kFirst}, *world.Generation() + "|9"));
    assert(base::g_disk.files == before);
  }
}

void ForgettingATabTakesItsUnfinishedFileToo() {
  for (int stuck = 0; stuck < 4; ++stuck) {
    World world;
    world.Save();
    Finish();
    const std::vector<std::string> both = {kFirst, kFirst + ".new"};
    base::g_disk.files[both[1]] = base::g_disk.files[both[0]];
    for (int at : {0, 1}) {
      if (stuck & (1 << at)) {
        base::g_disk.stuck.insert(both[at]);
      }
    }
    assert(DeleteTabHistoryFile({kFirst}) == (stuck == 0));
    for (int at : {0, 1}) {
      assert(base::g_disk.files.contains(both[at]) == ((stuck & (1 << at)) != 0));
    }
    assert(base::g_disk.files.contains(kSecond));
    base::g_disk.stuck.clear();
    assert(DeleteTabHistoryFile({kFirst}) && DeleteTabHistoryFile({kFirst}));
  }
}

}

int main() {
  EveryOrderOf("scrtdlmnMNf", 5, false);
  EveryOrderOf("scrwadmnf", 5, true);
  EveryOrderOf("scrtdlmnMNf", 4, false, true);
  AnUnfinishedClearNeverMakesAnOldMarkerCountAgain();
  AnEarlyQuestionOnlyGetsAFinishedClear();
  NothingIsSavedUntilTheClearIsOnDisk();
  TheMarkerAloneKeepsNewListsAndRemembersTheOldFiles();
  ALostMarkerNeverMakesOldFilesCount();
  NothingIsSavedThatTheNextStartWouldClear();
  AnOlderEnginesClearIsNotClearedAgain();
  TheEngineBeforeThisNoteKeepsNewLists();
  ANoteThatCanNotBeShortenedCostsNoLists();
  AClearFromTheEngineBeforeIsStillFinishedAfterAFullDisk();
  AProfileThatCanNotBeLookedAtIsNotTakenForDeleted();
  ItWaitsLongerEachTimeAndANewerClearTakesOver();
  ADeletedProfileIsNotBroughtBack();
  AFailedWriteLeavesNothingBehind();
  ForgettingATabTakesItsUnfinishedFileToo();
  std::puts("cleared tab histories scenarios passed");
}
