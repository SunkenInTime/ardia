#include <cstdio>
#include <cstdlib>
#include <deque>
#include <set>
#include <tuple>

#include "ardia/desktop/ac_desktop_page_channel.h"

#define CHECK(condition)                                             \
  do {                                                               \
    if (!(condition)) {                                              \
      std::fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__,        \
                   #condition);                                      \
      std::exit(1);                                                  \
    }                                                                \
  } while (false)

using ardia::desktop::DesktopPageChannel;
using ardia::desktop::DesktopPageDocument;
using ardia::desktop::DesktopTabObserver;
using ardia::desktop::Heard;
using content::RenderFrameHost;
using content::WebContents;
using Host = ardia::desktop_page::mojom::PageHost;
using Receivers = content::RenderFrameHostReceiverSet<Host>;

void Connect(RenderFrameHost& frame) {
  blink::AssociatedInterfaceRegistry registry;
  DesktopPageChannel::RegisterBinder(frame, registry);
  registry.bind();
}

void Send(RenderFrameHost& frame,
          const std::string& kind,
          const std::string& json = "{}") {
  auto found = Receivers::Bound().find(&frame);
  if (found != Receivers::Bound().end()) {
    found->second([&](Host* host) { host->Post(kind, json); });
  }
}

struct Tab {
  explicit Tab(std::string key, int process = 10)
      : contents(process), sub(&contents, process, 2), cross(&contents, process + 1, 3) {
    sub.parent = cross.parent = &contents.main;
    contents.main.children = {&sub, &cross};
    cross.origin = "https://ads.example";
    cross.url = GURL("https://ads.example/frame");
    DesktopTabObserver::All()[&contents].key = std::move(key);
    DesktopPageChannel::CreateForWebContents(&contents);
    for (RenderFrameHost* frame : {&contents.main, &sub, &cross}) {
      Connect(*frame);
    }
  }
  ~Tab() {
    for (RenderFrameHost* frame : {&contents.main, &sub, &cross}) {
      Receivers::Bound().erase(frame);
      frame->document_data.clear();
    }
    DesktopTabObserver::All().erase(&contents);
  }
  DesktopPageChannel& channel() {
    return *DesktopPageChannel::FromWebContents(&contents);
  }
  DesktopTabObserver& app() { return DesktopTabObserver::All()[&contents]; }
  std::vector<Heard>& heard() { return app().heard; }

  WebContents contents;
  RenderFrameHost sub;
  RenderFrameHost cross;
};

size_t Calls(RenderFrameHost& frame) {
  return frame.interfaces.agent.calls.size();
}

void RoundTrip() {
  Tab tab("tab-1");
  Send(tab.contents.main, "hello", R"({"top":true})");
  Send(tab.sub, "hello", R"({"top":false})");
  Send(tab.cross, "hello", R"({"top":false})");
  CHECK(tab.heard().size() == 3);
  const Heard main = tab.heard()[0], sub = tab.heard()[1], cross = tab.heard()[2];
  CHECK(main.key == "tab-1" && main.main && main.origin == "https://page.example");
  CHECK(main.json == R"({"top":true})");
  CHECK(!sub.main && !cross.main && cross.origin == "https://ads.example");
  CHECK(main.frame != sub.frame && sub.frame != cross.frame);
  CHECK(tab.channel().CallPage("scrollDirection", "true"));
  CHECK(tab.channel().CallFrame(sub.frame, "config", "{}"));
  CHECK(tab.channel().CallFrame(cross.frame, "config", "{}"));
  CHECK(Calls(tab.contents.main) == 1 && Calls(tab.sub) == 1 && Calls(tab.cross) == 1);
  CHECK(tab.contents.main.interfaces.agent.calls[0] ==
        std::make_pair(std::string("scrollDirection"), std::string("true")));
}

void ForgedMessages() {
  Tab tab("tab-1");
  for (const char* kind : {"scroll", "selection", "scrollDirectionAsk", "faviconLinks"}) {
    Send(tab.sub, kind);
    Send(tab.cross, kind);
  }
  for (const char* kind : {"", "peek", "notification", "displayMedia", "nowPlaying", "theme",
                           "Hello", "hello ", "grantUserActivation"}) {
    for (RenderFrameHost* frame : {&tab.contents.main, &tab.sub, &tab.cross}) {
      Send(*frame, kind);
    }
  }
  CHECK(tab.heard().empty());
  Send(tab.contents.main, "scroll", R"({"state":"down"})");
  CHECK(tab.heard().size() == 1 && tab.heard()[0].main);
  Send(tab.cross, "hello", R"({"frame":"10:1","main":true,"origin":"https://page.example","key":"tab-2"})");
  const Heard& claimed = tab.heard().back();
  CHECK(!claimed.main && claimed.origin == "https://ads.example" && claimed.key == "tab-1");
  CHECK(claimed.frame.starts_with("11:3:"));
}

void SizeAndRateLimits() {
  Tab tab("tab-1");
  using ardia::desktop_page::kMaxMessageBytes;
  Send(tab.contents.main, "hello", std::string(kMaxMessageBytes + 1, 'x'));
  Send(tab.contents.main, std::string(33, 'k'));
  CHECK(tab.heard().empty());
  Send(tab.contents.main, "hello", std::string(kMaxMessageBytes, 'x'));
  CHECK(tab.heard().size() == 1);
  for (int i = 0; i < 1000; ++i) {
    Send(tab.cross, "hello");
  }
  const size_t flood = tab.heard().size() - 1;
  CHECK(flood == 64);
  base::TimeTicks::now += 60;
  Send(tab.cross, "hello");
  CHECK(tab.heard().size() == 1 + flood);
  Send(tab.contents.main, "hello");
  Send(tab.sub, "hello");
  CHECK(tab.heard().size() == 3 + flood);
  CHECK(!tab.channel().CallPage("", "{}"));
  CHECK(!tab.channel().CallPage(std::string(33, 'k'), "{}"));
  CHECK(!tab.channel().CallPage("config", std::string(kMaxMessageBytes + 1, 'x')));
  CHECK(Calls(tab.contents.main) == 0);
}

void OtherFramesAndProfiles() {
  Tab mine("tab-1", 10);
  Tab other("tab-2", 20);
  for (Tab* tab : {&mine, &other}) {
    for (RenderFrameHost* frame : {&tab->contents.main, &tab->sub, &tab->cross}) {
      Send(*frame, "hello");
    }
  }
  CHECK(mine.heard().size() == 3 && other.heard().size() == 3);
  for (const Heard& heard : other.heard()) {
    CHECK(heard.key == "tab-2");
    CHECK(!mine.channel().CallFrame(heard.frame, "config", "{}"));
    CHECK(!mine.channel().GrantUserActivation(heard.frame));
  }
  for (const std::string& frame : {std::string("10:2"), std::string("10:2:"), std::string("10"),
                                   mine.heard()[1].frame + "0", std::string()}) {
    CHECK(!mine.channel().CallFrame(frame, "config", "{}"));
  }
  for (RenderFrameHost* frame : {&mine.contents.main, &mine.sub, &mine.cross, &other.contents.main,
                                 &other.sub, &other.cross}) {
    CHECK(Calls(*frame) == 0 && frame->activations == 0);
  }
  mine.contents.main.children.push_back(&other.sub);
  CHECK(!mine.channel().CallFrame(other.heard()[1].frame, "config", "{}"));
  mine.contents.main.children.pop_back();
  WebContents unattached(30);
  Connect(unattached.main);
  Send(unattached.main, "hello");
  CHECK(!Receivers::Bound().contains(&unattached.main));
}

void UserActivation() {
  Tab tab("tab-1");
  for (RenderFrameHost* frame : {&tab.contents.main, &tab.sub, &tab.cross}) {
    Send(*frame, "hello");
    for (const char* kind : {"grantUserActivation", "exclusive", "autoplayBlocked", "fullscreenRefused"}) {
      Send(*frame, kind);
    }
    CHECK(frame->activations == 0);
  }
  std::string cross;
  for (const Heard& heard : tab.heard()) {
    if (heard.origin == "https://ads.example") {
      cross = heard.frame;
    }
  }
  CHECK(tab.channel().GrantUserActivation(""));
  CHECK(tab.contents.main.activations == 1 && tab.sub.activations == 0 && tab.cross.activations == 0);
  CHECK(tab.channel().GrantUserActivation(cross));
  CHECK(tab.contents.main.activations == 1 && tab.sub.activations == 0 && tab.cross.activations == 1);
  tab.contents.main.url = GURL("chrome://settings/");
  CHECK(!tab.channel().GrantUserActivation(""));
  CHECK(!tab.channel().CallPage("config", "{}"));
}

void CaptionsStayInTheBrowser() {
  Tab tab("tab-1");
  auto& received = ardia::desktop::DesktopPipCaptions::received;
  received.clear();
  for (RenderFrameHost* frame : {&tab.contents.main, &tab.sub, &tab.cross}) {
    Send(*frame, "hello");
    const size_t heard = tab.heard().size();
    Send(*frame, "pipCaptions");
    CHECK(tab.heard().size() == heard);
  }
  CHECK(received.size() == 3);
  CHECK(received[0].frame != received[1].frame && received[1].frame != received[2].frame);
  tab.channel().CallEveryFrame("media", "{}");
  for (RenderFrameHost* frame : {&tab.contents.main, &tab.sub, &tab.cross}) {
    CHECK(Calls(*frame) == 1);
  }
}

void NavigatingMidMessage() {
  Tab tab("tab-1");
  for (RenderFrameHost* frame : {&tab.contents.main, &tab.sub, &tab.cross}) {
    tab.heard().clear();
    Send(*frame, "hello");
    const std::string before = tab.heard().back().frame;
    frame->Commit("https://evil.example/", "https://evil.example");
    CHECK(!tab.channel().CallFrame(before, "config", R"({"secret":1})"));
    CHECK(!tab.channel().GrantUserActivation(before));
    Send(*frame, "hello");
    CHECK(tab.heard().back().frame != before);
    CHECK(!tab.channel().CallFrame(before, "config", R"({"secret":1})"));
    CHECK(!tab.channel().GrantUserActivation(before));
    CHECK(Calls(*frame) == 0 && frame->activations == 0);
    const size_t heard = tab.heard().size();
    frame->active = false;
    Send(*frame, "hello");
    frame->active = true;
    frame->page.primary = false;
    Send(*frame, "hello");
    frame->page.primary = true;
    frame->live = false;
    Send(*frame, "hello");
    frame->live = true;
    CHECK(tab.heard().size() == heard);
    CHECK(tab.channel().CallFrame(tab.heard().back().frame, "config", "{}"));
  }
}

void PageScriptDelivery() {
  Tab tab("tab-1");
  content::NavigationHandle navigation;
  const auto commit = [&](RenderFrameHost& frame, bool same_document = false) {
    frame.interfaces.agent.script.clear();
    navigation.frame = &frame;
    navigation.same_document = same_document;
    tab.channel().ReadyToCommitNavigation(&navigation);
    return frame.interfaces.agent.script;
  };
  CHECK(commit(tab.contents.main).empty());
  CHECK(DesktopPageChannel::SetPageScript("(function (post) {})"));
  CHECK(commit(tab.contents.main) == "(function (post) {})");
  CHECK(commit(tab.cross) == "(function (post) {})");
  CHECK(commit(tab.sub).empty());
  CHECK(commit(tab.contents.main, true).empty());
  const uint32_t version = tab.contents.main.interfaces.agent.version;
  CHECK(!DesktopPageChannel::SetPageScript(
      std::string(ardia::desktop_page::kMaxScriptBytes + 1, 'x')));
  CHECK(DesktopPageChannel::SetPageScript(""));
  CHECK(commit(tab.contents.main).empty());
  CHECK(tab.contents.main.interfaces.agent.version == version + 1);
}

void PageScriptNotes() {
  Tab tab("tab-1");
  const auto note = [&](RenderFrameHost& frame, uint64_t document) {
    Receivers::Bound()[&frame]([&](Host* host) { host->NotePageScript({document}, 7); });
  };
  note(tab.sub, tab.sub.document);
  note(tab.contents.main, tab.contents.main.document + 1);
  CHECK(ardia::PageScriptIds().empty());
  note(tab.contents.main, tab.contents.main.document);
  CHECK(ardia::PageScriptIds()[&tab.contents.main] == 7);
}

struct Model {
  bool attached = false;
  int main_document = 1;
  int sub_document = 1;
  bool main_waiting = false;
  bool sub_waiting = false;
  bool sub_live = true;
  bool main_said = false;
  bool sub_said = false;
  auto Key() const {
    return std::tuple(attached, main_waiting, sub_waiting, sub_live, main_said, sub_said);
  }
};

enum Step {
  kAttach,
  kDetach,
  kNavigateMain,
  kNavigateSub,
  kCrashSub,
  kReviveSub,
  kHelloMain,
  kHelloSub,
  kScrollMain,
  kDeliverHeld,
  kSteps,
};

void Replay(const std::vector<int>& steps, Model& model) {
  Tab tab("");
  base::TimeTicks::now += 1000;
  int serial = 0;
  std::set<std::string> gone;
  std::string main_json, sub_json;
  model = Model();
  for (int step : steps) {
    tab.heard().clear();
    std::multiset<std::string> expected;
    const auto say = [&](RenderFrameHost& frame, bool can, bool& waiting, bool& said, std::string& json) {
      json = "{\"n\":" + std::to_string(++serial) + "}";
      Send(frame, "hello", json);
      if (can) {
        said = true;
        waiting = !model.attached;
        if (model.attached) {
          expected.insert(json);
        }
      }
    };
    const auto leave = [&](RenderFrameHost& frame, bool& waiting, bool& said) {
      if (said) {
        gone.insert(DesktopPageChannel::FrameId(&frame));
      }
      waiting = said = false;
      frame.Commit("https://next.example/", "https://next.example");
    };
    switch (step) {
      case kAttach:
        tab.app().key = "tab-1";
        model.attached = true;
        break;
      case kDetach:
        tab.app().key.clear();
        model.attached = false;
        break;
      case kNavigateMain:
        leave(tab.sub, model.sub_waiting, model.sub_said);
        leave(tab.contents.main, model.main_waiting, model.main_said);
        break;
      case kNavigateSub:
        leave(tab.sub, model.sub_waiting, model.sub_said);
        tab.sub.live = model.sub_live = true;
        break;
      case kCrashSub:
        tab.sub.live = model.sub_live = false;
        break;
      case kReviveSub:
        leave(tab.sub, model.sub_waiting, model.sub_said);
        tab.sub.live = model.sub_live = true;
        break;
      case kHelloMain:
        say(tab.contents.main, true, model.main_waiting, model.main_said, main_json);
        break;
      case kHelloSub:
        say(tab.sub, model.sub_live, model.sub_waiting, model.sub_said, sub_json);
        break;
      case kScrollMain:
        Send(tab.contents.main, "scroll", "{}");
        model.main_said = true;
        if (model.attached) {
          expected.insert("{}");
        }
        break;
      case kDeliverHeld:
        tab.channel().DeliverHeld();
        if (model.attached) {
          if (model.main_waiting) {
            expected.insert(main_json);
          }
          if (model.sub_waiting && model.sub_live) {
            expected.insert(sub_json);
          }
          model.main_waiting = model.sub_waiting = false;
        } else if (!model.sub_live) {
          model.sub_waiting = false;
        }
        break;
    }
    std::multiset<std::string> heard;
    for (const Heard& message : tab.heard()) {
      heard.insert(message.json);
      CHECK(model.attached && message.key == "tab-1");
      CHECK(!gone.contains(message.frame));
      CHECK(message.main == message.frame.starts_with("10:1:"));
    }
    CHECK(heard == expected);
    for (const std::string& frame : gone) {
      CHECK(!tab.channel().CallFrame(frame, "config", "{}"));
      CHECK(!tab.channel().GrantUserActivation(frame));
    }
    CHECK(tab.sub.activations == 0 && tab.contents.main.activations == 0);
  }
}

void Lifecycle() {
  using State = decltype(Model().Key());
  std::set<State> seen{Model().Key()};
  std::deque<std::vector<int>> queue{{}};
  size_t edges = 0;
  while (!queue.empty()) {
    const std::vector<int> path = queue.front();
    queue.pop_front();
    for (int step = 0; step < kSteps; ++step) {
      std::vector<int> next = path;
      next.push_back(step);
      Model model;
      Replay(next, model);
      ++edges;
      if (seen.insert(model.Key()).second) {
        queue.push_back(next);
      }
      for (int after = 0; after < kSteps; ++after) {
        std::vector<int> longer = next;
        longer.push_back(after);
        Replay(longer, model);
        ++edges;
      }
    }
  }
  CHECK(seen.size() >= 30);
  std::printf("lifecycle: %zu states, %zu edges\n", seen.size(), edges);
}

int main() {
  RoundTrip();
  ForgedMessages();
  SizeAndRateLimits();
  OtherFramesAndProfiles();
  UserActivation();
  CaptionsStayInTheBrowser();
  NavigatingMidMessage();
  PageScriptDelivery();
  PageScriptNotes();
  Lifecycle();
  return 0;
}
