// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_cli_hold_priority.h"

#include <optional>
#include <utility>

#include "base/memory/weak_ptr.h"
#include "base/process/process.h"
#include "components/performance_manager/public/graph/graph.h"
#include "components/performance_manager/public/graph/graph_registered.h"
#include "components/performance_manager/public/graph/page_node.h"
#include "components/performance_manager/public/performance_manager.h"
#include "components/performance_manager/public/priority/priority.h"
#include "components/performance_manager/public/priority/priority_voting_system.h"
#include "content/public/browser/web_contents.h"

namespace ardia {

namespace {

using performance_manager::Graph;
using performance_manager::PageNode;
using performance_manager::PerformanceManager;
using performance_manager::priority::PriorityVotingSystem;
using performance_manager::priority::Vote;
using performance_manager::priority::VotingChannel;

constexpr char kHeldByCommandReason[] = "Held by the ardia command.";

class HeldTabVoter
    : public performance_manager::priority::PriorityVoter,
      public performance_manager::PageNodeObserver,
      public performance_manager::GraphRegisteredImpl<HeldTabVoter> {
 public:
  HeldTabVoter() = default;
  HeldTabVoter(const HeldTabVoter&) = delete;
  HeldTabVoter& operator=(const HeldTabVoter&) = delete;
  ~HeldTabVoter() override = default;

  static HeldTabVoter* GetOrCreate(Graph* graph) {
    if (HeldTabVoter* voter = GetFromGraph(graph)) {
      return voter;
    }
    auto* voting = graph->GetRegisteredObjectAs<PriorityVotingSystem>();
    if (!voting) {
      return nullptr;
    }
    voting->AddPriorityVoter<HeldTabVoter>();
    return GetFromGraph(graph);
  }

  void SetHeld(const PageNode* page, bool held) {
    voting_channel_.SetVote(
        page, held ? std::make_optional<Vote>(
                         base::Process::Priority::kUserVisible,
                         kHeldByCommandReason)
                   : std::nullopt);
  }

  void InitializeOnGraph(Graph* graph, VotingChannel voting_channel) override {
    voting_channel_ = std::move(voting_channel);
    graph->RegisterObject(this);
    graph->AddPageNodeObserver(this);
  }

  void TearDownOnGraph(Graph* graph) override {
    graph->RemovePageNodeObserver(this);
    graph->UnregisterObject(this);
    voting_channel_.Reset();
  }

  void OnBeforePageNodeRemoved(const PageNode* page) override {
    SetHeld(page, false);
  }

 private:
  VotingChannel voting_channel_;
};

}

void SetHeldTabPriority(content::WebContents* contents, bool held) {
  if (!contents || contents->IsBeingDestroyed() ||
      !PerformanceManager::IsAvailable()) {
    return;
  }
  base::WeakPtr<PageNode> page =
      PerformanceManager::GetPrimaryPageNodeForWebContents(contents);
  if (!page) {
    return;
  }
  Graph* graph = PerformanceManager::GetGraph();
  HeldTabVoter* voter = held ? HeldTabVoter::GetOrCreate(graph)
                             : HeldTabVoter::GetFromGraph(graph);
  if (voter) {
    voter->SetHeld(page.get(), held);
  }
}

}
