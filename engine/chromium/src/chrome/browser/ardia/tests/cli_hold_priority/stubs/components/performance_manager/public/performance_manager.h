#pragma once
#include <algorithm>
#include <cstdint>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>
#include "base/functional/callback.h"
#include "base/process/process.h"
#include "content/public/browser/web_contents.h"

namespace performance_manager {

class PageNode {
 public:
  base::WeakPtrFactory<PageNode> weak_factory{this};
};

class PageNodeObserver {
 public:
  virtual ~PageNodeObserver() = default;
  virtual void OnBeforePageNodeRemoved(const PageNode*) {}
};

class GraphRegistered {
 public:
  virtual ~GraphRegistered() = default;
  virtual uintptr_t GetTypeId() const = 0;
};

class Graph {
 public:
  std::map<uintptr_t, GraphRegistered*> registered;
  std::vector<PageNodeObserver*> observers;
  void RegisterObject(GraphRegistered* object) { registered[object->GetTypeId()] = object; }
  void UnregisterObject(GraphRegistered* object) { registered.erase(object->GetTypeId()); }
  void AddPageNodeObserver(PageNodeObserver* observer) { observers.push_back(observer); }
  void RemovePageNodeObserver(PageNodeObserver* observer) {
    observers.erase(std::remove(observers.begin(), observers.end(), observer), observers.end());
  }
  template <typename T>
  T* GetRegisteredObjectAs() {
    auto it = registered.find(T::TypeId());
    return it == registered.end() ? nullptr : static_cast<T*>(it->second);
  }
};

template <typename SelfType>
class GraphRegisteredImpl : public GraphRegistered {
 public:
  static uintptr_t TypeId() {
    static constexpr int kTypeId = 0;
    return reinterpret_cast<uintptr_t>(&kTypeId);
  }
  uintptr_t GetTypeId() const override { return TypeId(); }
  static SelfType* GetFromGraph(Graph* graph) { return graph->GetRegisteredObjectAs<SelfType>(); }
};

namespace priority {

struct Vote {
  Vote(base::Process::Priority value, const char* reason) : value(value), reason(reason) {}
  base::Process::Priority value;
  std::string reason;
};

using Votes = std::map<const PageNode*, Vote>;

class VotingChannel {
 public:
  VotingChannel() = default;
  explicit VotingChannel(Votes* votes) : votes_(votes) {}
  VotingChannel(VotingChannel&& other) : votes_(std::exchange(other.votes_, nullptr)) {}
  VotingChannel& operator=(VotingChannel&& other) {
    votes_ = std::exchange(other.votes_, nullptr);
    return *this;
  }
  void SetVote(const PageNode* page, const std::optional<Vote>& vote) {
    if (!votes_) std::abort();
    votes_->erase(page);
    if (vote) votes_->emplace(page, *vote);
  }
  void Reset() { votes_ = nullptr; }

 private:
  Votes* votes_ = nullptr;
};

class PriorityVoter {
 public:
  virtual ~PriorityVoter() = default;
  virtual void InitializeOnGraph(Graph* graph, VotingChannel voting_channel) = 0;
  virtual void TearDownOnGraph(Graph* graph) = 0;
};

class PriorityVotingSystem : public GraphRegisteredImpl<PriorityVotingSystem> {
 public:
  explicit PriorityVotingSystem(Graph* graph) : graph_(graph) { graph_->RegisterObject(this); }
  ~PriorityVotingSystem() override {
    for (auto& voter : voters) voter->TearDownOnGraph(graph_);
    graph_->UnregisterObject(this);
  }
  template <class T>
  void AddPriorityVoter() {
    voters.push_back(std::make_unique<T>());
    voters.back()->InitializeOnGraph(graph_, VotingChannel(&votes));
  }
  Votes votes;
  std::vector<std::unique_ptr<PriorityVoter>> voters;

 private:
  Graph* graph_;
};

}

class PerformanceManager {
 public:
  static inline Graph* g_graph = nullptr;
  static inline std::map<content::WebContents*, PageNode*> g_pages;
  static bool IsAvailable() { return g_graph != nullptr; }
  static Graph* GetGraph() {
    if (!g_graph) std::abort();
    return g_graph;
  }
  static base::WeakPtr<PageNode> GetPrimaryPageNodeForWebContents(content::WebContents* contents) {
    auto it = g_pages.find(contents);
    return it == g_pages.end() ? base::WeakPtr<PageNode>() : it->second->weak_factory.GetWeakPtr();
  }
};

}
