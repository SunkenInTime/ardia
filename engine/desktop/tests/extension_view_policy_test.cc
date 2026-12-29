#include "ardia/desktop/ac_desktop_extension_view_policy.h"

#include <cassert>
#include <cmath>
#include <cstdint>
#include <functional>
#include <map>
#include <optional>
#include <string>
#include <vector>

namespace {

struct Profile {};

struct Browser {
  Profile* profile;
  Profile* GetProfile() const { return profile; }
};

template <typename Window>
void TestPopupOwner(Window window, Window other) {
  struct Slot {
    Window parent;
    std::string shown;
  };
  Profile profile;
  Profile work;
  Browser action{&profile};
  Browser sibling{&profile};
  Browser foreign{&work};
  std::map<Browser*, Slot> hosted{
      {&action, {window, ""}},
      {&sibling, {window, ""}},
      {&foreign, {other, "elsewhere"}},
  };
  std::map<Window, Browser*> actions;
  auto popup = [&](Browser* owner) {
    return ardia::desktop::ExtensionViewBrowser(
        hosted, actions, window, &profile, "source", owner, true);
  };

  assert(!popup(&action));
  actions[window] = &action;
  assert(popup(&action) == &action);
  assert(!popup(nullptr));
  assert(!popup(&sibling));
  assert(!ardia::desktop::ExtensionViewBrowser(
      hosted, actions, window, &profile, "source", &action, false));
  assert(!ardia::desktop::ExtensionViewBrowser(
      hosted, actions, window, &profile, "", &action, true));

  hosted.at(&sibling).shown = "other";
  assert(!popup(&action));
  hosted.at(&action).shown = "source";
  assert(popup(&action) == &action);
  assert(ardia::desktop::ExtensionViewBrowser(
             hosted, actions, window, &profile, "", &action, true) == &action);
  hosted.at(&sibling).shown.clear();
  assert(popup(&action) == &action);
  hosted.at(&action).shown = "reused";
  assert(!popup(&action));

  hosted.at(&action).shown.clear();
  hosted.at(&foreign).parent = window;
  assert(!popup(&action));
  hosted.at(&foreign).parent = other;
  hosted.at(&action).parent = other;
  assert(!popup(&action));
  hosted.at(&action).parent = window;
  action.profile = &work;
  assert(!popup(&action));
  action.profile = &profile;
  hosted.erase(&action);
  assert(!popup(&action));
}

void TestTheFirstSizeIsAlwaysReported() {
  ardia::desktop::PopupSizeReport report;
  assert(!report.sized());
  assert(!report.Rescale(1.25f));
  assert(report.Take(320, 480, 1.0f));
  assert(report.sized() && report.width() == 320 && report.height() == 480);
  assert(report.scale() == 1.0f);
}

void TestAnUnchangedSizeAndScaleStaysQuiet() {
  ardia::desktop::PopupSizeReport report;
  assert(report.Take(320, 480, 1.1f));
  assert(!report.Take(320, 480, 1.1f));
  assert(!report.Take(320, 480, 1.1004f));
  assert(!report.Rescale(1.1f));
}

void TestTheSameSizeAtANewScaleIsReportedAgain() {
  ardia::desktop::PopupSizeReport report;
  assert(report.Take(320, 480, 1.0f));
  assert(report.Take(320, 480, 2.0f));
  assert(report.scale() == 2.0f);
  assert(report.Rescale(1.1f));
  assert(report.width() == 320 && report.height() == 480);
  assert(report.scale() == 1.1f);
  assert(!report.Rescale(1.1f));
}

void TestANewSizeIsReportedWhateverTheScale() {
  ardia::desktop::PopupSizeReport report;
  assert(report.Take(320, 480, 1.0f));
  assert(report.Take(360, 480, 1.0f));
  assert(report.Take(360, 500, 0.0f));
  assert(report.scale() == 1.0f);
}

void TestAnUnusableScaleNeverCountsAsAChange() {
  ardia::desktop::PopupSizeReport report;
  assert(report.Take(320, 480, 1.25f));
  for (float unusable : {0.0f, -1.0f, std::nanf(""), INFINITY}) {
    assert(!report.Take(320, 480, unusable));
    assert(!report.Rescale(unusable));
    assert(report.scale() == 1.25f);
  }
}

void TestACallIsOverOnceItsPopupLoadedAndTheAppTookIt() {
  using ardia::desktop::PopupRequestIsOver;
  for (bool drawn : {false, true}) {
    for (bool taken : {false, true}) {
      assert(!PopupRequestIsOver(false, drawn, taken));
    }
  }
  assert(!PopupRequestIsOver(true, true, false));
  assert(PopupRequestIsOver(true, true, true));
  assert(PopupRequestIsOver(true, false, false));
  assert(PopupRequestIsOver(true, false, true));
}

struct PopupCalls {
  using Answer = std::function<void(bool)>;

  int Call(const std::string& page, const void* browser, uint64_t window = 1) {
    const size_t call = answers.size();
    answers.emplace_back();
    Answer answer = [this, call](bool shown) { answers[call].push_back(shown); };
    Answer replaced;
    const std::optional<int> request =
        requests.Begin(page, browser, window, "alpha", answer, replaced);
    assert(request || answer);
    if (replaced) replaced(false);
    return request.value_or(0);
  }
  void Finish(int request, bool shown) {
    if (auto answer = requests.Finish(request)) (*answer)(shown);
  }
  void Move(const std::string& page, const void* browser, uint64_t window) {
    Finish(requests.Move(page, browser, window), false);
  }

  void Close(const std::string& page) {
    Finish(requests.RequestOf(page), false);
  }

  ardia::desktop::ExtensionPopupRequests<Answer> requests;
  std::vector<std::vector<bool>> answers;
};

using Answers = std::vector<std::vector<bool>>;

void TestTheSecondOfTwoCallsGetsThePopup() {
  PopupCalls calls;
  int browser = 0;
  const int first = calls.Call("tab", &browser);
  const int second = calls.Call("tab", &browser);
  assert((calls.answers == Answers{{false}, {}}));
  assert(!calls.requests.IsWaiting(first, &browser, 1, "alpha"));
  assert(calls.requests.IsWaiting(second, &browser, 1, "alpha"));
  calls.Finish(first, false);
  calls.Finish(second, true);
  assert((calls.answers == Answers{{false}, {true}}));
}

void TestOnlyTheRequestedViewAnswers() {
  PopupCalls calls;
  int browser = 0;
  int other = 0;
  const int request = calls.Call("tab", &browser);
  assert(!calls.requests.IsWaiting(0, &browser, 1, "alpha"));
  assert(!calls.requests.IsWaiting(request, &other, 1, "alpha"));
  assert(!calls.requests.IsWaiting(request, &browser, 1, "bravo"));
  calls.Finish(0, true);
  assert((calls.answers == Answers{{}}));
  assert(calls.requests.IsWaiting(request, &browser, 1, "alpha"));
}

void TestACallThatCannotBeAnsweredLeavesTheWaitingCallAlone() {
  PopupCalls calls;
  int browser = 0;
  const int request = calls.Call("tab", &browser);
  PopupCalls::Answer silent;
  PopupCalls::Answer replaced;
  assert(!calls.requests.Begin("tab", &browser, 1, "alpha", silent, replaced));
  assert(!replaced);
  assert((calls.answers == Answers{{}}));
  assert(calls.requests.IsWaiting(request, &browser, 1, "alpha"));
}

void TestAPageOutsideArdiaLeavesTheWaitingCallAlone() {
  PopupCalls calls;
  int browser = 0;
  int other = 0;
  const int request = calls.Call("tab", &browser);
  assert(calls.Call("", &other) == 0);
  assert(calls.Call("moved out", &other, 0) == 0);
  assert((calls.answers == Answers{{}, {}, {}}));
  assert(calls.requests.IsWaiting(request, &browser, 1, "alpha"));
}

void TestATabPutIntoAWindowTheHostDoesNotKnowEndsTheCall() {
  PopupCalls calls;
  int browser = 0;
  int popup_browser = 0;
  const int request = calls.Call("tab", &browser);
  calls.Move("tab", &browser, 1);
  assert(calls.requests.IsWaiting(request, &browser, 1, "alpha"));
  calls.Move("tab", &popup_browser, 0);
  assert(calls.requests.current() == 0);
  calls.Finish(request, true);
  assert((calls.answers == Answers{{false}}));
}

void TestATabClosedWhileItsPopupLoadsEndsTheCall() {
  PopupCalls calls;
  int browser = 0;
  const int request = calls.Call("tab", &browser);
  calls.Close("another tab");
  calls.Close("");
  assert(calls.requests.IsWaiting(request, &browser, 1, "alpha"));
  calls.Close("tab");
  assert(!calls.requests.IsWaiting(request, &browser, 1, "alpha"));
  calls.Finish(request, true);
  calls.Finish(request, false);
  calls.Close("tab");
  assert((calls.answers == Answers{{false}}));
}

void TestAnOpenViewIsAnsweredOnce() {
  for (bool loads_first : {true, false}) {
    PopupCalls calls;
    int browser = 0;
    const int request = calls.Call("tab", &browser);
    assert(calls.requests.IsWaiting(request, &browser, 1, "alpha"));
    assert(calls.requests.current() == request);
    calls.Finish(request, loads_first);
    calls.Finish(request, !loads_first);
    calls.Finish(request, false);
    assert((calls.answers == Answers{{loads_first}}));
    assert(calls.requests.current() == 0);
    assert(!calls.requests.IsWaiting(request, &browser, 1, "alpha"));
    calls.Finish(calls.requests.current(), false);
    assert((calls.answers == Answers{{loads_first}}));
  }
}

void TestAPageThatMovedToAnotherWindowCannotAnswer() {
  struct Slot {
    uint64_t parent;
    std::string shown;
  };
  constexpr uint64_t kAsked = 1;
  constexpr uint64_t kOther = 2;
  Profile profile;
  Browser browser{&profile};
  std::map<Browser*, Slot> hosted{{&browser, {kAsked, "tab"}}};
  const std::map<uint64_t, Browser*> actions;
  PopupCalls calls;
  const int request = calls.Call("tab", &browser, hosted.at(&browser).parent);
  auto opens_in = [&](uint64_t window) {
    Browser* found = ardia::desktop::ExtensionViewBrowser(
        hosted, actions, window, &profile, "tab", &browser, true);
    assert(found == &browser);
    return calls.requests.IsWaiting(request, found, hosted.at(found).parent,
                                    "alpha");
  };
  assert(opens_in(kAsked));
  hosted.at(&browser).parent = kOther;
  assert(!opens_in(kOther));
  assert((calls.answers == Answers{{}}));
  calls.Finish(request, false);
  calls.Finish(request, true);
  assert((calls.answers == Answers{{false}}));
}

void TestAnOpenPopupEndsWhenItsTabMovesToAnotherWindow() {
  PopupCalls calls;
  int browser = 0;
  int target = 0;
  const int first = calls.Call("tab", &browser);
  assert(calls.requests.IsWaiting(first, &browser, 1, "alpha"));
  calls.Move("tab", &target, 2);
  calls.Finish(first, true);
  assert((calls.answers == Answers{{false}}));

  const int second = calls.Call("tab", &browser);
  calls.Move("tab", &target, 1);
  assert(calls.requests.browser() == &target);
  assert(calls.requests.IsWaiting(second, &target, 1, "alpha"));
  calls.Finish(second, true);
  assert((calls.answers == Answers{{false}, {true}}));

  calls.Call("tab", &browser);
  const int other = calls.Call("other", &browser);
  calls.Move("tab", &target, 2);
  assert(calls.requests.IsWaiting(other, &browser, 1, "alpha"));
  calls.Finish(other, true);
  assert((calls.answers == Answers{{false}, {true}, {false}, {true}}));
}

}

int main() {
  TestTheSecondOfTwoCallsGetsThePopup();
  TestOnlyTheRequestedViewAnswers();
  TestACallThatCannotBeAnsweredLeavesTheWaitingCallAlone();
  TestAPageOutsideArdiaLeavesTheWaitingCallAlone();
  TestAPageThatMovedToAnotherWindowCannotAnswer();
  TestAnOpenPopupEndsWhenItsTabMovesToAnotherWindow();
  TestATabPutIntoAWindowTheHostDoesNotKnowEndsTheCall();
  TestATabClosedWhileItsPopupLoadsEndsTheCall();
  TestAnOpenViewIsAnsweredOnce();
  TestACallIsOverOnceItsPopupLoadedAndTheAppTookIt();
  TestTheFirstSizeIsAlwaysReported();
  TestAnUnchangedSizeAndScaleStaysQuiet();
  TestTheSameSizeAtANewScaleIsReportedAgain();
  TestANewSizeIsReportedWhateverTheScale();
  TestAnUnusableScaleNeverCountsAsAChange();
  TestPopupOwner<uint64_t>(1, 2);
  int first;
  int second;
  TestPopupOwner(&first, &second);
}
