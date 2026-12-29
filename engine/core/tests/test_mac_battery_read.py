import os
from pathlib import Path
import subprocess
import tempfile
import unittest

PATCH = Path(__file__).resolve().parents[2] / 'patches' / 'chromium-mac-battery-read-off-main.patch'

STUBS = r'''
#include <cassert>
#include <deque>
#include <functional>
#include <memory>
#include <optional>
#include <type_traits>
#include <utility>
#include <vector>

struct World {
  int state = 0;
  int direct_reads = 0;
  bool on_worker = false;
  struct Job { std::function<int()> read; std::function<void(std::optional<int>)> reply; };
  std::deque<Job> jobs;
};
static World* world;

namespace base {
template <typename T> class OnceCallback;
template <typename R, typename... A> class OnceCallback<R(A...)> {
 public:
  OnceCallback() = default;
  template <typename F> requires(!std::is_same_v<std::remove_cvref_t<F>, OnceCallback>)
  OnceCallback(F f) : f_(std::move(f)) {}
  OnceCallback(OnceCallback&&) = default;
  OnceCallback& operator=(OnceCallback&&) = default;
  R Run(A... a) && { auto f = std::exchange(f_, nullptr); assert(f); return f(a...); }
 private:
  std::function<R(A...)> f_;
};
template <typename T> class WeakPtr {
 public:
  WeakPtr() = default;
  explicit WeakPtr(std::shared_ptr<T*> p) : p_(std::move(p)) {}
  explicit operator bool() const { return p_ && *p_; }
  T* get() const { return p_ ? *p_ : nullptr; }
 private:
  std::shared_ptr<T*> p_;
};
template <typename T> class WeakPtrFactory {
 public:
  explicit WeakPtrFactory(T* t) : p_(std::make_shared<T*>(t)) {}
  ~WeakPtrFactory() { *p_ = nullptr; }
  WeakPtr<T> GetWeakPtr() { return WeakPtr<T>(p_); }
 private:
  std::shared_ptr<T*> p_;
};
struct MayBlock {};
enum class TaskPriority { USER_VISIBLE };
enum class TaskShutdownBehavior { CONTINUE_ON_SHUTDOWN };
struct Traits { MayBlock block; TaskPriority priority; TaskShutdownBehavior shutdown; };
template <typename R> std::function<R()> BindOnce(R (*f)()) { return f; }
template <typename T, typename A> std::function<void(std::optional<int>)> BindOnce(void (T::*f)(A), WeakPtr<T> weak) {
  return [f, weak](std::optional<int> value) { if (T* t = weak.get()) (t->*f)(value); };
}
struct ThreadPool {
  static void PostTaskAndReplyWithResult(int, Traits, std::function<std::optional<int>()> read, std::function<void(std::optional<int>)> reply) {
    world->jobs.push_back({[read] { world->on_worker = true; int value = *read(); world->on_worker = false; return value; }, std::move(reply)});
  }
};
struct BatteryLevelProvider {
  using BatteryState = int;
  virtual ~BatteryLevelProvider() = default;
  virtual void GetBatteryState(OnceCallback<void(const std::optional<BatteryState>&)>) = 0;
};
#define FROM_HERE 0
'''

WALK = r'''
std::optional<int> BatteryLevelProviderMac::GetBatteryStateImpl() {
  if (!world->on_worker) ++world->direct_reads;
  return world->state;
}
}

struct Ask { int state_when_asked; int answers = 0; };

static int Run(const std::vector<int>& steps) {
  World w;
  world = &w;
  auto provider = std::make_unique<base::BatteryLevelProviderMac>();
  std::vector<std::unique_ptr<Ask>> asks;
  std::optional<int> value;
  int last_seen = -1;
  bool gone = false;
  auto ask = [&] {
    asks.push_back(std::make_unique<Ask>(Ask{w.state}));
    Ask* mine = asks.back().get();
    provider->GetBatteryState([&, mine](const std::optional<int>& state) {
      assert(!gone);
      assert(!mine->answers++);
      assert(*state >= mine->state_when_asked);
      assert(*state >= last_seen);
      last_seen = *state;
    });
  };
  ask();
  assert(asks[0]->answers == 1 && w.direct_reads == 1);
  for (int step : steps) {
    if (step == 0 && !gone) { ++w.state; ask(); }
    if (step == 1 && !w.jobs.empty() && !value) value = w.jobs.front().read();
    if (step == 2 && value) { auto reply = std::move(w.jobs.front().reply); w.jobs.pop_front(); reply(std::exchange(value, std::nullopt)); }
    if (step == 3 && !gone) { gone = true; provider.reset(); }
    assert(w.direct_reads == 1);
    assert(w.jobs.size() <= 1);
  }
  while (!w.jobs.empty()) {
    if (!value) value = w.jobs.front().read();
    auto reply = std::move(w.jobs.front().reply);
    w.jobs.pop_front();
    reply(std::exchange(value, std::nullopt));
  }
  if (!gone) {
    for (auto& one : asks) assert(one->answers == 1);
    assert(last_seen == w.state);
  }
  return 1;
}

static void DestroyedByItsOwnAnswer() {
  World w;
  world = &w;
  auto provider = std::make_unique<base::BatteryLevelProviderMac>();
  provider->GetBatteryState([](const std::optional<int>&) {});
  int later = 0;
  provider->GetBatteryState([](const std::optional<int>&) {});
  provider->GetBatteryState([&](const std::optional<int>&) { provider.reset(); });
  provider->GetBatteryState([&](const std::optional<int>&) { ++later; });
  for (int i = 0; i < 2; ++i) {
    int value = w.jobs.front().read();
    auto reply = std::move(w.jobs.front().reply);
    w.jobs.pop_front();
    reply(value);
  }
  assert(!provider && !later && w.jobs.empty());
}

int main() {
  int runs = 0;
  std::vector<int> steps(9);
  for (int code = 0; code < 262144; ++code) {
    for (int i = 0, rest = code; i < 9; ++i, rest /= 4) steps[i] = rest % 4;
    runs += Run(steps);
  }
  assert(runs == 262144);
  DestroyedByItsOwnAnswer();
}
'''


def patched_class():
    lines = [line[1:] for line in PATCH.read_text().splitlines() if line[:1] in (' ', '+') and not line.startswith('+++')]
    start = lines.index('  void GetBatteryState(')
    head = 'class BatteryLevelProviderMac : public BatteryLevelProvider {\n public:\n  BatteryLevelProviderMac() = default;\n'
    return head + '\n'.join(lines[start:lines.index('};', start) + 1])


class MacBatteryReadTests(unittest.TestCase):
    def test_only_the_first_read_is_on_the_asking_thread_and_every_order_ends_on_the_newest_state(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / 'battery.cc'
            source.write_text(STUBS + patched_class() + WALK)
            binary = Path(directory) / 'battery'
            subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-O1', '-Wall', '-Werror', source, '-o', binary], check=True)
            subprocess.run([binary], check=True)
