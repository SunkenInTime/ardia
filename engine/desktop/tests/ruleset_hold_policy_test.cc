#include <algorithm>
#include <array>
#include <cstdint>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "ardia/desktop/ac_desktop_ruleset_hold_policy.h"

namespace hold = ardia::desktop_ruleset_hold;
using hold::Ending;

namespace {

int failures = 0;
int checks = 0;
int tests = 0;

void Expect(bool ok, std::string_view what, int line) {
  ++checks;
  if (ok) return;
  ++failures;
  std::cerr << "ruleset_hold_policy_test.cc:" << line << ": expected " << what << "\n";
}

#define EXPECT(condition) Expect((condition), #condition, __LINE__)

int g_guards_alive = 0;

struct Guard {
  Guard() { ++g_guards_alive; }
  ~Guard() { --g_guards_alive; }
  Guard(const Guard&) = delete;
  Guard& operator=(const Guard&) = delete;
};

using Book = hold::Book<int, int, std::unique_ptr<Guard>>;

constexpr std::string_view kBlocker = "cjpalhdlnbpafiamejdnhcphjbkeiagm";

void SchemesMatchTheMacHold() {
  ++tests;
  for (std::string_view scheme : {"http", "https", "ws", "wss", "file", "data", "blob", "ftp", "filesystem", ""}) {
    EXPECT(hold::HoldsScheme(scheme));
  }
  for (std::string_view scheme : {"chrome-extension", "chrome", "chrome-untrusted", "devtools", "about"}) {
    EXPECT(!hold::HoldsScheme(scheme));
  }
  EXPECT(hold::kUnheldSchemes.size() == 5);
  EXPECT(hold::HoldsScheme("chrome-extensions"));
  EXPECT(hold::HoldsScheme("abou"));
}

void DeadlineIsTenSeconds() {
  ++tests;
  EXPECT(hold::kDeadlineMs == 10000);
  Book book;
  EXPECT(book.Begin(1, std::string(kBlocker), 500, std::make_unique<Guard>()));
  EXPECT(book.Overdue(500).empty());
  EXPECT(book.Overdue(500 + hold::kDeadlineMs - 1).empty());
  EXPECT(book.Overdue(500 + hold::kDeadlineMs) == std::vector<int>{1});
  EXPECT(book.Begin(2, std::string(kBlocker), 4000, std::make_unique<Guard>()));
  EXPECT(book.Overdue(10500) == std::vector<int>{1});
  EXPECT(book.Overdue(14000) == (std::vector<int>{1, 2}));
  std::optional<Book::Ended> ended = book.End(1, Ending::kTimedOut, 10500);
  EXPECT(ended && ended->held_ms == hold::kDeadlineMs && ended->ending == Ending::kTimedOut);
  EXPECT(book.Overdue(14000) == std::vector<int>{2});
}

void AskingAgainRestartsOnlyARunningHold() {
  ++tests;
  Book book;
  EXPECT(!book.Renew(1, kBlocker, 0));
  EXPECT(!book.Holds(1));
  EXPECT(book.Begin(1, std::string(kBlocker), 0, std::make_unique<Guard>()));
  EXPECT(book.Begin(2, std::string(kBlocker), 0, std::make_unique<Guard>()));
  EXPECT(book.Defer(1, 31, 100));
  EXPECT(!book.Renew(1, "another extension", 9000));
  EXPECT(book.RemainingMs(1, 9000) == 1000);
  for (int64_t now = 2000; now <= 28000; now += 2000) {
    EXPECT(book.Renew(1, kBlocker, now));
    EXPECT(book.RemainingMs(1, now) == hold::kDeadlineMs);
  }
  EXPECT(book.Renew(1, kBlocker, 27000));
  EXPECT(book.Overdue(28000 + hold::kDeadlineMs - 1) == std::vector<int>{2});
  EXPECT(book.Overdue(28000 + hold::kDeadlineMs) == (std::vector<int>{1, 2}));
  std::optional<Book::Ended> ended = book.End(1, Ending::kTimedOut, 38000);
  EXPECT(ended && ended->held_ms == 38000 && ended->first_waited_ms == 37900);
  EXPECT(ended && ended->waiters == std::vector<int>{31});
  EXPECT(!book.Renew(1, kBlocker, 38001));
  EXPECT(!book.Holds(1));
}

void NoEndedHoldComesBackWhenAskedAgain() {
  for (Ending ending : {Ending::kReady, Ending::kGaveUp, Ending::kTimedOut, Ending::kProfileGone}) {
    ++tests;
    Book book;
    EXPECT(book.Begin(1, std::string(kBlocker), 0, std::make_unique<Guard>()));
    EXPECT(book.Begin(2, std::string(kBlocker), 0, std::make_unique<Guard>()));
    EXPECT(book.Defer(1, 41, 100));
    EXPECT(book.Renew(1, kBlocker, 2000));
    std::optional<Book::Ended> ended = book.End(1, ending, 3000);
    EXPECT(ended && ended->waiters.size() == (hold::ResumesHeld(ending) ? 1u : 0u));
    EXPECT(!book.Renew(1, kBlocker, 3000));
    EXPECT(!book.Renew(1, kBlocker, 4000));
    EXPECT(!book.Holds(1) && !book.RemainingMs(1, 4000).has_value());
    EXPECT(!book.Defer(1, 42, 4000));
    EXPECT(book.RemainingMs(2, 4000) == 6000);
  }
  EXPECT(g_guards_alive == 0);
}

void AnAppThatOnlyRepeatsTheOldRequestGetsNoMoreTime() {
  ++tests;
  Book book;
  EXPECT(book.Begin(1, std::string(kBlocker), 0, std::make_unique<Guard>()));
  EXPECT(!book.Begin(1, std::string(kBlocker), 8000, std::make_unique<Guard>()));
  EXPECT(book.RemainingMs(1, 8000) == 2000);
  EXPECT(book.Overdue(hold::kDeadlineMs) == std::vector<int>{1});
}

struct Blocked {
  int64_t from = 0;
  int64_t until = 0;
};

struct Outcome {
  int64_t ended_at = -1;
  int beats = 0;
};

Outcome RunOneThread(std::optional<int64_t> repeat_every, std::vector<Blocked> blocks, bool beat_first,
                     int64_t until, int64_t late_by = 0) {
  Book book;
  EXPECT(book.Begin(1, std::string(kBlocker), 0, std::make_unique<Guard>()));
  Outcome outcome;
  int64_t beat_due = ardia::kQuietBeatMs;
  int64_t repeat_due = repeat_every.value_or(INT64_MAX);
  int64_t now = 0;
  while (now < until) {
    now = std::max(now, std::min(beat_due, repeat_due));
    for (const Blocked& block : blocks) {
      if (now >= block.from && now < block.until) now = block.until;
    }
    const bool both = beat_due <= now && repeat_due <= now;
    if (repeat_due <= now && !(both && beat_first)) {
      EXPECT(book.Renew(1, kBlocker, now));
      repeat_due = now + *repeat_every;
      continue;
    }
    now += late_by;
    ++outcome.beats;
    book.Beat(now);
    const std::optional<int64_t> left = book.RemainingMs(1, now);
    if (*left == 0) {
      EXPECT(book.Overdue(now) == std::vector<int>{1});
      outcome.ended_at = now;
      return outcome;
    }
    beat_due = now + std::min(*left, ardia::kQuietBeatMs);
    if (both) {
      EXPECT(book.Renew(1, kBlocker, now));
      repeat_due = now + *repeat_every;
    }
  }
  return outcome;
}

void ABlockedThreadNeverEndsAHoldTheAppStillWants() {
  ++tests;
  for (int64_t length : {8000, 9900, 10000, 20000, 60000}) {
    for (int64_t from = 0; from <= 4000; from += 50) {
      for (bool beat_first : {true, false}) {
        const std::vector<Blocked> once = {{from, from + length}};
        EXPECT(RunOneThread(2000, once, beat_first, from + length + 45000).ended_at == -1);
        const std::vector<Blocked> twice = {{from, from + length}, {from + length + 600, from + 2 * length}};
        EXPECT(RunOneThread(2000, twice, beat_first, from + 2 * length + 45000).ended_at == -1);
      }
    }
  }
}

void AQuietAppLosesItsHoldEvenOnABlockedThread() {
  ++tests;
  const Outcome free = RunOneThread(std::nullopt, {}, true, 60000);
  EXPECT(free.ended_at >= hold::kDeadlineMs && free.ended_at <= hold::kDeadlineMs + ardia::kQuietBeatMs);
  for (int64_t length : {8000, 20000, 60000}) {
    for (int64_t from = 0; from <= 9000; from += 100) {
      const Outcome blocked = RunOneThread(std::nullopt, {{from, from + length}}, true, 200000);
      EXPECT(blocked.ended_at >= length);
      EXPECT(blocked.ended_at <= length + hold::kDeadlineMs + ardia::kQuietBeatMs);
      EXPECT(blocked.beats <= 21);
    }
  }
  const Outcome crawling = RunOneThread(std::nullopt, {}, true, 200000, 5000);
  EXPECT(crawling.ended_at > 0 && crawling.beats <= 10);
}

int64_t EndedByTheClock(const std::vector<Blocked>& blocks) {
  int64_t ended = hold::kDeadlineMs;
  for (const Blocked& block : blocks) {
    if (ended >= block.from && ended < block.until) ended = block.until;
  }
  return ended;
}

void AQuietAppWaitsLongerOnlyByWhatWasBlocked() {
  ++tests;
  int64_t longest_once = 0;
  for (int64_t length = 0; length <= 30000; length += 250) {
    for (int64_t from = 0; from <= 12000; from += 100) {
      for (int count : {1, 2, 3, 6}) {
        std::vector<Blocked> blocks;
        for (int each = 0; each < count; ++each) {
          const int64_t start = from + each * (length + 600);
          blocks.push_back({start, start + length});
        }
        const Outcome quiet = RunOneThread(std::nullopt, blocks, true, 600000);
        const int64_t longer = quiet.ended_at - EndedByTheClock(blocks);
        EXPECT(quiet.ended_at > 0);
        EXPECT(longer <= count * length + ardia::kQuietBeatMs);
        if (count == 1) longest_once = std::max(longest_once, longer);
      }
    }
  }
  EXPECT(longest_once == hold::kDeadlineMs - ardia::kMostQuietPerBeatMs);
}

void ABeatForgivesEveryProfileAndARepeatOnlyItsOwn() {
  ++tests;
  Book book;
  EXPECT(book.Begin(1, std::string(kBlocker), 0, std::make_unique<Guard>()));
  EXPECT(book.Begin(2, std::string(kBlocker), 0, std::make_unique<Guard>()));
  book.Beat(20000);
  EXPECT(book.Overdue(20000).empty());
  EXPECT(book.RemainingMs(1, 20000) == 9000 && book.RemainingMs(2, 20000) == 9000);
  EXPECT(book.Renew(1, kBlocker, 20000));
  EXPECT(book.RemainingMs(1, 20000) == hold::kDeadlineMs && book.RemainingMs(2, 20000) == 9000);
  for (int64_t now = 20500; now <= 29000; now += 500) {
    book.Beat(now);
    EXPECT(book.Renew(1, kBlocker, now));
  }
  EXPECT(book.Overdue(29000) == std::vector<int>{2});
  std::optional<Book::Ended> ended = book.End(1, Ending::kReady, 29000);
  EXPECT(ended && ended->held_ms == 29000);
}

void ARepeatRightAfterABlockIsWorthTenSecondsAndNoMore() {
  ++tests;
  Book book;
  EXPECT(book.Begin(1, std::string(kBlocker), 0, std::make_unique<Guard>()));
  EXPECT(book.Renew(1, kBlocker, 60000));
  book.Beat(60000);
  EXPECT(book.RemainingMs(1, 60000) == hold::kDeadlineMs);
  EXPECT(book.RemainingMs(1, 61000) == 9000);
  EXPECT(book.Overdue(70000) == std::vector<int>{1});
}

int64_t RunDeadlineTimer(Book& book, int key, int64_t armed_at, std::vector<int64_t> wakes_early_by) {
  int64_t now = armed_at + hold::kDeadlineMs;
  for (size_t fired = 0;; ++fired) {
    if (fired < wakes_early_by.size()) now -= wakes_early_by.at(fired);
    const std::optional<int64_t> left = book.RemainingMs(key, now);
    if (left && *left > 0) {
      now += *left;
      continue;
    }
    for (int overdue : book.Overdue(now)) book.End(overdue, Ending::kTimedOut, now);
    return now;
  }
}

void AnEarlyDeadlineWakeRearmsInsteadOfStranding() {
  ++tests;
  Book book;
  EXPECT(!book.RemainingMs(4, 0).has_value());
  EXPECT(book.Begin(4, std::string(kBlocker), 501, std::make_unique<Guard>()));
  EXPECT(book.RemainingMs(4, 501) == hold::kDeadlineMs);
  EXPECT(book.RemainingMs(4, 10500) == 1);
  EXPECT(book.RemainingMs(4, 10501) == 0);
  EXPECT(book.RemainingMs(4, 40000) == 0);
  EXPECT(book.Overdue(10500).empty());
  EXPECT(RunDeadlineTimer(book, 4, 500, {}) == 10501);
  EXPECT(book.empty());
  for (int64_t early : {1, 7, 2500, 9999}) {
    Book jittered;
    EXPECT(jittered.Begin(5, std::string(kBlocker), 1000, std::make_unique<Guard>()));
    EXPECT(RunDeadlineTimer(jittered, 5, 1000, {early, early}) == 1000 + hold::kDeadlineMs);
    EXPECT(jittered.empty());
  }
  EXPECT(g_guards_alive == 0);
}

void BeginDeferAndReadyResumeEveryWaiterOnce() {
  ++tests;
  {
    Book book;
    EXPECT(!book.Holds(7));
    EXPECT(!book.Defer(7, 1, 0));
    EXPECT(!book.Begin(7, "", 0, std::make_unique<Guard>()));
    EXPECT(g_guards_alive == 0);
    EXPECT(book.Begin(7, std::string(kBlocker), 100, std::make_unique<Guard>()));
    EXPECT(!book.Begin(7, "other", 120, std::make_unique<Guard>()));
    EXPECT(g_guards_alive == 1);
    EXPECT(book.ExtensionOf(7) && *book.ExtensionOf(7) == kBlocker);
    EXPECT(book.Defer(7, 11, 300));
    EXPECT(book.Defer(7, 12, 900));
    EXPECT(!book.Defer(8, 13, 900));
    std::optional<Book::Ended> ended = book.End(7, Ending::kReady, 1300);
    EXPECT(ended.has_value());
    EXPECT(ended->waiters == (std::vector<int>{11, 12}));
    EXPECT(ended->held_ms == 1200);
    EXPECT(ended->first_waited_ms == 1000);
    EXPECT(ended->extension_id == kBlocker);
    EXPECT(!book.Holds(7));
    EXPECT(book.empty());
    EXPECT(!book.End(7, Ending::kReady, 1400).has_value());
    EXPECT(!book.Defer(7, 14, 1400));
    EXPECT(g_guards_alive == 1);
  }
  EXPECT(g_guards_alive == 0);
}

void GiveUpResumesButProfileGoneDropsWaiters() {
  ++tests;
  Book book;
  EXPECT(book.Begin(1, std::string(kBlocker), 0, std::make_unique<Guard>()));
  EXPECT(book.Begin(2, std::string(kBlocker), 0, std::make_unique<Guard>()));
  EXPECT(book.Defer(1, 21, 10));
  EXPECT(book.Defer(2, 22, 10));
  std::optional<Book::Ended> gave_up = book.End(1, Ending::kGaveUp, 50);
  EXPECT(gave_up && gave_up->waiters == std::vector<int>{21});
  std::optional<Book::Ended> gone = book.End(2, Ending::kProfileGone, 60);
  EXPECT(gone && gone->waiters.empty());
  EXPECT(hold::ResumesHeld(Ending::kReady));
  EXPECT(hold::ResumesHeld(Ending::kGaveUp));
  EXPECT(hold::ResumesHeld(Ending::kTimedOut));
  EXPECT(!hold::ResumesHeld(Ending::kProfileGone));
  gave_up.reset();
  gone.reset();
  EXPECT(g_guards_alive == 0);
  EXPECT(book.empty());
}

void FirstWaitIsZeroWhenNothingWaited() {
  ++tests;
  Book book;
  EXPECT(book.Begin(3, std::string(kBlocker), 40, std::make_unique<Guard>()));
  std::optional<Book::Ended> ended = book.End(3, Ending::kReady, 20);
  EXPECT(ended && ended->waiters.empty() && ended->first_waited_ms == 0 && ended->held_ms == 0);
}

using Source = void (*)(std::vector<int>&);
void SourceA(std::vector<int>& log) { log.push_back(1); }
void SourceB(std::vector<int>& log) { log.push_back(2); }

void ThrottleSourcesInstallOnce() {
  ++tests;
  hold::ThrottleSources<Source> sources;
  EXPECT(!sources.Add(nullptr));
  EXPECT(sources.Add(&SourceA));
  EXPECT(!sources.Add(&SourceA));
  EXPECT(sources.Add(&SourceB));
  EXPECT(!sources.Add(&SourceB));
  EXPECT(!sources.Add(&SourceA));
  EXPECT(sources.size() == 2);
  std::vector<int> log;
  sources.RunAll(log);
  EXPECT(log == (std::vector<int>{1, 2}));
}

enum class Event { kBegin0, kBegin1, kRenew0, kDefer0, kDefer1, kReady0, kGiveUp1, kGone0, kGone1, kTick, kExpire };
constexpr std::array<Event, 11> kEvents = {Event::kBegin0, Event::kBegin1, Event::kRenew0,
                                           Event::kDefer0, Event::kDefer1,
                                           Event::kReady0, Event::kGiveUp1, Event::kGone0, Event::kGone1,
                                           Event::kTick, Event::kExpire};
constexpr int kDepth = 6;

struct Model {
  std::map<int, int64_t> began;
  std::map<int, int64_t> renewed;
  std::map<int, std::vector<int>> waiting;
  std::set<int> accepted;
  std::set<int> resumed;
  std::set<int> dropped;
  int next_waiter = 1;
  int begins = 0;
};

void Finish(Book& book, Model& model, int key, Ending ending, int64_t now) {
  std::optional<Book::Ended> ended = book.End(key, ending, now);
  EXPECT(ended.has_value() == model.began.contains(key));
  if (!ended) return;
  const std::vector<int> expected = model.waiting[key];
  if (hold::ResumesHeld(ending)) {
    EXPECT(ended->waiters == expected);
    for (int waiter : ended->waiters) EXPECT(model.resumed.insert(waiter).second);
  } else {
    EXPECT(ended->waiters.empty());
    for (int waiter : expected) EXPECT(model.dropped.insert(waiter).second);
  }
  EXPECT(ended->held_ms == now - model.began[key]);
  model.began.erase(key);
  model.renewed.erase(key);
  model.waiting.erase(key);
}

void CheckInvariants(const Book& book, const Model& model, int64_t now) {
  EXPECT(g_guards_alive == static_cast<int>(model.began.size()));
  EXPECT(book.size() == model.began.size());
  for (int key : {0, 1}) EXPECT(book.Holds(key) == model.began.contains(key));
  const std::vector<int> overdue = book.Overdue(now);
  for (int key : overdue) EXPECT(model.began.contains(key) && now - model.renewed.at(key) >= hold::kDeadlineMs);
  for (const auto& [key, at] : model.renewed) {
    EXPECT((now - at >= hold::kDeadlineMs) == (std::find(overdue.begin(), overdue.end(), key) != overdue.end()));
    EXPECT((book.RemainingMs(key, now) == 0) == (now - at >= hold::kDeadlineMs));
  }
  EXPECT(model.begins - static_cast<int>(model.began.size()) >= 0);
}

void Step(Book& book, Model& model, int64_t& now, Event event) {
  switch (event) {
    case Event::kBegin0:
    case Event::kBegin1: {
      const int key = event == Event::kBegin0 ? 0 : 1;
      const bool began = book.Begin(key, std::string(kBlocker), now, std::make_unique<Guard>());
      EXPECT(began == !model.began.contains(key));
      if (began) {
        model.began[key] = now;
        model.renewed[key] = now;
        model.waiting[key];
        ++model.begins;
      }
      return;
    }
    case Event::kRenew0:
      EXPECT(book.Renew(0, kBlocker, now) == model.began.contains(0));
      if (model.began.contains(0)) model.renewed[0] = now;
      return;
    case Event::kDefer0:
    case Event::kDefer1: {
      const int key = event == Event::kDefer0 ? 0 : 1;
      const int waiter = model.next_waiter++;
      EXPECT(book.Defer(key, waiter, now) == model.began.contains(key));
      if (model.began.contains(key)) {
        model.waiting[key].push_back(waiter);
        model.accepted.insert(waiter);
      }
      return;
    }
    case Event::kReady0: Finish(book, model, 0, Ending::kReady, now); return;
    case Event::kGiveUp1: Finish(book, model, 1, Ending::kGaveUp, now); return;
    case Event::kGone0: Finish(book, model, 0, Ending::kProfileGone, now); return;
    case Event::kGone1: Finish(book, model, 1, Ending::kProfileGone, now); return;
    case Event::kTick: now += hold::kDeadlineMs / 2; return;
    case Event::kExpire:
      for (int key : book.Overdue(now)) Finish(book, model, key, Ending::kTimedOut, now);
      for (const auto& [key, at] : model.renewed) EXPECT(now - at < hold::kDeadlineMs);
      return;
  }
}

void EveryReachableSequenceKeepsTheInvariants() {
  ++tests;
  std::array<size_t, kDepth> path{};
  size_t sequences = 0;
  while (true) {
    {
      Book book;
      Model model;
      int64_t now = 0;
      for (size_t index : path) {
        Step(book, model, now, kEvents[index]);
        CheckInvariants(book, model, now);
      }
      for (int key : {0, 1}) Finish(book, model, key, Ending::kProfileGone, now);
      EXPECT(book.empty());
      EXPECT(model.resumed.size() + model.dropped.size() == model.accepted.size());
      for (int waiter : model.accepted) EXPECT(model.resumed.contains(waiter) != model.dropped.contains(waiter));
    }
    EXPECT(g_guards_alive == 0);
    ++sequences;
    size_t at = 0;
    while (at < kDepth && ++path[at] == kEvents.size()) path[at++] = 0;
    if (at == kDepth) break;
  }
  EXPECT(sequences == 1771561);
}

}

int main() {
  SchemesMatchTheMacHold();
  DeadlineIsTenSeconds();
  AskingAgainRestartsOnlyARunningHold();
  NoEndedHoldComesBackWhenAskedAgain();
  AnAppThatOnlyRepeatsTheOldRequestGetsNoMoreTime();
  ABlockedThreadNeverEndsAHoldTheAppStillWants();
  AQuietAppLosesItsHoldEvenOnABlockedThread();
  AQuietAppWaitsLongerOnlyByWhatWasBlocked();
  ABeatForgivesEveryProfileAndARepeatOnlyItsOwn();
  ARepeatRightAfterABlockIsWorthTenSecondsAndNoMore();
  AnEarlyDeadlineWakeRearmsInsteadOfStranding();
  BeginDeferAndReadyResumeEveryWaiterOnce();
  GiveUpResumesButProfileGoneDropsWaiters();
  FirstWaitIsZeroWhenNothingWaited();
  ThrottleSourcesInstallOnce();
  EveryReachableSequenceKeepsTheInvariants();
  std::cout << tests << " tests, " << checks << " checks, " << failures << " failures\n";
  return failures == 0 ? 0 : 1;
}
