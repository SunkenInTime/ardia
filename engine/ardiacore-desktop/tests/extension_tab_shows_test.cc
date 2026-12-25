#include <functional>
#include <iostream>
#include <string>
#include <vector>

#include "ardia/desktop/ac_desktop_extension_tab_shows.h"

namespace {

int failures = 0;

void Check(bool passed, int line, const char* what) {
  if (!passed) {
    ++failures;
    std::cerr << "extension_tab_shows_test.cc:" << line << ": expected " << what << "\n";
  }
}

#define CHECK_THAT(what) Check((what), __LINE__, #what)

using Done = std::function<void()>;
using Shows = ardia::desktop::ExtensionTabShows<Done>;

void EachRequestTimesOutAlone() {
  Shows shows;
  std::vector<std::string> done;
  auto ask = [&](const std::string& key, const std::string& name) {
    return shows.Ask(key, 7, "", [&done, name] { done.push_back(name); })->id;
  };
  const uint64_t first = ask("tab", "first");
  const uint64_t second = ask("tab", "second");
  ask("other", "other");
  (*shows.Expire(first))();
  CHECK_THAT(done == std::vector<std::string>{"first"});
  CHECK_THAT(!shows.Expire(first));
  for (Done& waiting : shows.Finish("tab")) {
    waiting();
  }
  CHECK_THAT((done == std::vector<std::string>{"first", "second"}));
  CHECK_THAT(!shows.Expire(second));
  CHECK_THAT(shows.Finish("tab").empty());
  CHECK_THAT(shows.TakeAll().size() == 1);
  CHECK_THAT(shows.TakeAll().empty());
}

void TheLastRequestInAWindowIsTheOneWanted() {
  Shows shows;
  CHECK_THAT(shows.Wanted(7, "A") == "A");
  CHECK_THAT(!shows.Ask("A", 7, "A", {}));
  const auto away = shows.Ask("B", 7, "", {});
  CHECK_THAT(away && away->announce);
  CHECK_THAT(shows.Wanted(7, "A") == "B");
  CHECK_THAT(shows.Wanted(9, "C") == "C");
  const auto again = shows.Ask("B", 7, "", {});
  CHECK_THAT(again && !again->announce);
  const auto back = shows.Ask("A", 7, "A", {});
  CHECK_THAT(back && back->announce);
  CHECK_THAT(shows.Wanted(7, "") == "A");
  shows.TakeAll();
  CHECK_THAT(shows.Wanted(7, "A") == "A");
  CHECK_THAT(shows.Wanted(7, "").empty());
}

}

int main() {
  EachRequestTimesOutAlone();
  TheLastRequestInAWindowIsTheOneWanted();
  if (failures == 0) {
    std::cout << "ok\n";
  }
  return failures == 0 ? 0 : 1;
}
