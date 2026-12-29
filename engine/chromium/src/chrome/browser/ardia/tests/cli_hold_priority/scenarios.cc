#include <cstdio>
#include <cstdlib>

#include "ardia/core/ac_content_hooks.h"
#include "chrome/browser/ardia/ac_cli_kept_frames.h"
#include "chrome/browser/ardia/ac_cli_token_policy.h"
#include "chrome/browser/ardia/ac_cli_visible_tabs.h"
#include "components/performance_manager/public/performance_manager.h"

namespace ardia {
void KeepHeldTabFrames(content::WebContents*, bool) {}
}

namespace {

using performance_manager::Graph;
using performance_manager::PageNode;
using performance_manager::PerformanceManager;
using performance_manager::priority::PriorityVotingSystem;
using Priority = base::Process::Priority;

#define CHECK_THAT(condition)                                        \
  do {                                                               \
    if (!(condition)) {                                              \
      std::fprintf(stderr, "line %d: %s\n", __LINE__, #condition);   \
      std::exit(1);                                                  \
    }                                                                \
  } while (false)

struct Tab {
  content::WebContents contents;
  PageNode page;
  content::DevToolsAgentHost host;
  Tab() {
    PerformanceManager::g_pages[&contents] = &page;
    host.contents = &contents;
  }
  ~Tab() { PerformanceManager::g_pages.erase(&contents); }
};

struct World {
  Graph graph;
  std::unique_ptr<PriorityVotingSystem> voting = std::make_unique<PriorityVotingSystem>(&graph);
  content::DevToolsAgentHostClient command;
  World() {
    PerformanceManager::g_graph = &graph;
    ardia::g_token_client = &command;
    ardia::InstallCliVisibleTabs();
  }
  ~World() {
    voting.reset();
    PerformanceManager::g_graph = nullptr;
  }
  bool Raised(const Tab& tab) const {
    auto it = voting->votes.find(&tab.page);
    return it != voting->votes.end() && it->second.value == Priority::kUserVisible;
  }
  void Attach(Tab& tab, const void* session, content::DevToolsAgentHostClient* client = nullptr) {
    g_ardia_devtools_session_attached(client ? client : &command, &tab.host, session);
    content::GetUIThreadTaskRunner({})->RunAll();
  }
  void Detach(const void* session) {
    g_ardia_devtools_session_detached(session);
    content::GetUIThreadTaskRunner({})->RunAll();
  }
};

void OnlyTheHeldTabIsRaisedAndOnlyWhileItIsHeld() {
  World world;
  Tab held;
  Tab other;
  int session = 0;
  CHECK_THAT(world.voting->voters.empty());
  world.Attach(held, &session);
  CHECK_THAT(world.Raised(held));
  CHECK_THAT(!world.Raised(other));
  CHECK_THAT(held.contents.GetVisibility() == content::Visibility::HIDDEN);
  world.Detach(&session);
  CHECK_THAT(world.voting->votes.empty());
  CHECK_THAT(held.contents.capturers == 0);
}

void TheLastHoldLowersIt() {
  World world;
  Tab tab;
  int first = 0;
  int second = 0;
  world.Attach(tab, &first);
  world.Attach(tab, &second);
  base::ScopedClosureRunner third = ardia::KeepTabVisible(&tab.contents);
  world.Detach(&first);
  CHECK_THAT(world.Raised(tab));
  third.RunAndReset();
  CHECK_THAT(world.Raised(tab));
  world.Detach(&second);
  CHECK_THAT(world.voting->votes.empty());
  world.Attach(tab, &first);
  CHECK_THAT(world.Raised(tab));
  CHECK_THAT(world.voting->voters.size() == 1);
  world.Detach(&first);
  CHECK_THAT(world.voting->votes.empty());
}

void OtherDevToolsClientsRaiseNothing() {
  World world;
  Tab tab;
  content::DevToolsAgentHostClient frontend;
  frontend.type = "DevTools";
  content::DevToolsAgentHostClient port;
  int session = 0;
  world.Attach(tab, &session, &frontend);
  world.Attach(tab, &session, &port);
  CHECK_THAT(world.voting->votes.empty());
  CHECK_THAT(world.voting->voters.empty());
  world.Detach(&session);
}

void ASessionThatEndsBeforeItsHoldStartsRaisesNothing() {
  World world;
  Tab tab;
  int session = 0;
  g_ardia_devtools_session_attached(&world.command, &tab.host, &session);
  world.Detach(&session);
  CHECK_THAT(world.voting->votes.empty());
}

void AClosingTabLeavesNoVoteBehind() {
  World world;
  Tab tab;
  int session = 0;
  world.Attach(tab, &session);
  tab.contents.destroyed = true;
  world.Detach(&session);
  CHECK_THAT(world.Raised(tab));
  for (auto* observer : world.graph.observers) observer->OnBeforePageNodeRemoved(&tab.page);
  CHECK_THAT(world.voting->votes.empty());
}

void AHoldOutlivesThePerformanceManager() {
  Tab tab;
  base::ScopedClosureRunner hold;
  {
    World world;
    hold = ardia::KeepTabVisible(&tab.contents);
    CHECK_THAT(world.Raised(tab));
  }
  hold.RunAndReset();
  CHECK_THAT(tab.contents.capturers == 0);
}

void AHoldWithoutPrioritiesStillHolds() {
  Tab tab;
  base::ScopedClosureRunner hold = ardia::KeepTabVisible(&tab.contents);
  CHECK_THAT(ardia::HasOwnVisibleCapture(&tab.contents));
  hold.RunAndReset();
  World world;
  world.voting.reset();
  hold = ardia::KeepTabVisible(&tab.contents);
  CHECK_THAT(ardia::HasOwnVisibleCapture(&tab.contents));
  hold.RunAndReset();
  CHECK_THAT(!ardia::HasOwnVisibleCapture(&tab.contents));
}

}

int main() {
  OnlyTheHeldTabIsRaisedAndOnlyWhileItIsHeld();
  TheLastHoldLowersIt();
  OtherDevToolsClientsRaiseNothing();
  ASessionThatEndsBeforeItsHoldStartsRaisesNothing();
  AClosingTabLeavesNoVoteBehind();
  AHoldOutlivesThePerformanceManager();
  AHoldWithoutPrioritiesStillHolds();
  std::puts("held tab priority scenarios passed");
}
