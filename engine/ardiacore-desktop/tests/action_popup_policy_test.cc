#include "ardia/desktop/ac_desktop_action_popup_policy.h"

#include <cassert>
#include <iostream>
#include <memory>

using Pending = ardia::desktop::PendingActionPopup<std::unique_ptr<int>>;

std::unique_ptr<int> Ask(int id) {
  return std::make_unique<int>(id);
}

int main() {
  Pending pending;
  assert(!pending.Take("a"));
  assert(!pending.Expect("a", Ask(1)));
  assert(!pending.Take("b"));
  auto taken = pending.Take("a");
  assert(taken && **taken == 1);
  assert(!pending.Take("a"));

  assert(!pending.Expect("a", Ask(2)));
  const auto first = pending.turn();
  auto replaced = pending.Expect("b", Ask(3));
  assert(replaced && **replaced == 2);
  assert(!pending.Expire(first));
  auto late = pending.Expire(pending.turn());
  assert(late && **late == 3);
  assert(!pending.Expire(pending.turn()));
  assert(!pending.TakeAny());
  std::cout << "ok\n";
}
