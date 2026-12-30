#include <algorithm>
#include <cassert>
#include <functional>
#include <set>
#include <string>
#include <utility>

namespace content {
struct BrowserContext {};
struct WebContents {};
}

namespace extensions {
using ExtensionId = std::string;
struct ExtensionAction {
  ExtensionId id;
  const ExtensionId& extension_id() const { return id; }
};
}

constexpr int FROM_HERE = 0;
namespace base {
int now = 100;
using TimeDelta = int;
struct TimeTicks {
  int at = 0;
  static TimeTicks Now() { return {now}; }
  TimeTicks operator+(int ms) const { return {at + ms}; }
  int operator-(TimeTicks other) const { return at - other.at; }
};
int Milliseconds(int ms) { return ms; }
struct OneShotTimer {
  int deadline = 0;
  std::function<void()> task;
  bool IsRunning() const { return !!task; }
  void Start(int, int delay, std::function<void()> callback) {
    assert(!IsRunning() && delay >= 0);
    deadline = now + delay;
    task = std::move(callback);
  }
  void Stop() { task = {}; }
  void Fire() {
    assert(IsRunning() && deadline <= now);
    std::exchange(task, {})();
  }
};
auto BindOnce(auto method, auto watch) { return std::bind_front(method, watch); }
}

struct ActionWatch {
  struct Dispatcher {
    void RemoveObserver(ActionWatch*) {}
  };
  Dispatcher* dispatcher_ = nullptr;
  ActionWatch* GetWeakPtr() { return this; }
  ActionWatch& weak_factory_ = *this;
  base::TimeTicks next_action_;
  base::OneShotTimer action_timer_;
  std::set<extensions::ExtensionId> pending_actions_;
  std::set<std::string> emitted;
  std::function<void()> during_emit;
  void Emit(const std::string& id, const std::string& kind) {
    assert(kind == "action" && emitted.insert(id).second);
    if (during_emit) std::exchange(during_emit, {})();
  }
  void Update(extensions::ExtensionAction* action) {
    OnExtensionActionUpdated(action, nullptr, nullptr);
  }
#include "actions.h"
};

int main() {
  extensions::ExtensionAction a{"a"}, b{"b"};
  for (int trace = 0; trace < 4096; ++trace) {
    ActionWatch watch;
    std::set<std::string> expected;
    int next = 0;
    for (int shift = 0; shift < 12; shift += 2) {
      int op = (trace >> shift) & 3;
      if (op < 2) {
        auto* action = op ? &a : &b;
        watch.Update(action);
        expected.insert(action->id);
      } else if (op == 2 && !expected.empty()) {
        base::now = std::max(base::now, next);
        watch.action_timer_.Fire();
        assert(watch.emitted == expected);
        watch.emitted.clear();
        expected.clear();
        next = base::now + 50;
      } else {
        watch.Update(nullptr);
      }
      assert(watch.action_timer_.IsRunning() == !expected.empty());
      if (!expected.empty()) {
        assert(watch.action_timer_.deadline == std::max(next, base::now));
      }
    }
    watch.OnShuttingDown();
    assert(!watch.action_timer_.IsRunning() && watch.pending_actions_.empty());
  }
  ActionWatch first, second;
  for (int i = 0; i < 1000; ++i) first.Update(&a);
  second.Update(&a);
  first.during_emit = [&] { first.Update(&a); };
  first.action_timer_.Fire();
  second.action_timer_.Fire();
  assert(first.emitted == second.emitted && first.emitted.size() == 1);
  first.emitted.clear();
  for (int i = 0; i < 50; ++i) {
    first.Update(&b);
    ++base::now;
  }
  first.action_timer_.Fire();
  assert(first.emitted == (std::set<std::string>{"a", "b"}));
  assert(!first.action_timer_.IsRunning());
}
