#include <cassert>
#include <initializer_list>
#include <optional>

#include "ardia/core/ac_power_reads.h"

namespace {

struct World {
  ardiacore::PowerReads reads;
  bool plugged_in = true;
  std::optional<bool> in_flight;
  std::optional<bool> last_answer;
  bool notice_since_read = false;
};

void Ask(World& world) {
  world.notice_since_read = true;
  if (!world.reads.Ask()) return;
  assert(!world.in_flight);
  world.in_flight = !world.plugged_in;
  world.notice_since_read = false;
}

int Walk(World world, int steps) {
  assert(world.reads.on_battery() == world.last_answer.value_or(true));
  if (!world.in_flight && world.last_answer) {
    assert(!world.notice_since_read);
    assert(world.reads.on_battery() == !world.plugged_in);
  }
  if (!steps) return 1;
  int seen = 0;
  {
    World next = world;
    next.plugged_in = !next.plugged_in;
    Ask(next);
    seen += Walk(next, steps - 1);
  }
  {
    World next = world;
    Ask(next);
    seen += Walk(next, steps - 1);
  }
  if (world.in_flight) {
    World next = world;
    next.last_answer = *next.in_flight;
    next.in_flight.reset();
    if (next.reads.Answer(*next.last_answer)) Ask(next);
    seen += Walk(next, steps - 1);
  }
  return seen;
}

void FailedReads() {
  ardiacore::PowerReads reads;
  assert(reads.on_battery());
  assert(reads.Ask());
  assert(!reads.Answer(std::nullopt));
  assert(!reads.on_battery());
  assert(reads.Ask());
  assert(!reads.Answer(true));
  assert(reads.Ask());
  assert(!reads.Answer(std::nullopt));
  assert(reads.on_battery());
}

void CheckRetries(ardiacore::PowerReads reads, bool registered,
                  std::optional<bool> last_success, int steps) {
  assert(reads.NeedsRefresh(registered) == (!registered || !last_success));
  if (!steps) return;
  for (auto answer : {std::optional<bool>(), std::optional(false), std::optional(true)}) {
    for (int notices = 0; notices <= 2; ++notices) {
      auto next = reads;
      assert(next.Ask());
      for (int i = 0; i < notices; ++i) {
        if (next.NeedsRefresh(registered)) assert(!next.Ask());
      }
      const bool queued = notices && (!registered || !last_success);
      assert(next.Answer(answer) == queued);
      const auto success = answer ? answer : last_success;
      assert(next.on_battery() == success.value_or(false));
      CheckRetries(next, registered, success, steps - 1);
    }
  }
}

}

int main() {
  assert(Walk(World(), 12) > 1000);
  FailedReads();
  CheckRetries({}, true, std::nullopt, 5);
  CheckRetries({}, false, std::nullopt, 5);
}
