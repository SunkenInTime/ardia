#include "ardia/win/start_settled.h"

#include <iostream>
#include <string>

namespace {

struct HasToWait {};

struct Mutex {
  bool held = false;
  void lock() {
    if (held) {
      throw HasToWait();
    }
    held = true;
  }
  void unlock() { held = false; }
};

struct Side {
  bool works;
  int writes = 0;
  bool returned = false;
};

struct World {
  ardia_win::StartSettled<Mutex> settled;
  bool writing = false;
  bool on_disk = false;
  bool two_at_once = false;
  int successes = 0;
};

enum class Arrives { kBeforeTheOther, kDuringItsWrite, kAfterIt };

template <typename Meanwhile>
void Finish(World& world, Side& side, Meanwhile meanwhile) {
  world.settled.Finish([&] {
    world.two_at_once = world.two_at_once || world.writing;
    world.writing = true;
    ++side.writes;
    meanwhile();
    world.writing = false;
    world.on_disk = world.on_disk || side.works;
    world.successes += side.works;
    return side.works;
  });
  side.returned = true;
}

int failures = 0;

void Expect(bool held, const std::string& what, const std::string& where) {
  if (!held) {
    std::cout << "FAIL " << what << " (" << where << ")\n";
    ++failures;
  }
}

void Play(bool quit_is_second, Arrives arrives, bool worker_works,
          bool quit_works) {
  World world;
  Side worker{worker_works}, quit{quit_works};
  Side& first = quit_is_second ? worker : quit;
  Side& second = quit_is_second ? quit : worker;
  const std::string where =
      std::string(quit_is_second ? "quit" : "worker") + " arrives " +
      std::to_string(static_cast<int>(arrives)) + ", worker's write " +
      (worker_works ? "works" : "fails") + ", quit's write " +
      (quit_works ? "works" : "fails");
  const auto check_quit = [&] {
    Expect(!world.writing, "a quit goes on while the file is written", where);
    Expect(world.on_disk || (quit.writes == 1 && !quit_works),
           "a quit goes on without the file or a try of its own", where);
  };
  bool waited = false;
  const auto run = [&](Side& side, auto meanwhile) {
    Finish(world, side, meanwhile);
    if (&side == &quit) {
      check_quit();
    }
  };
  const auto nothing = [] {};
  if (arrives == Arrives::kBeforeTheOther) {
    run(second, nothing);
  }
  run(first, [&] {
    if (arrives != Arrives::kDuringItsWrite) {
      return;
    }
    try {
      run(second, nothing);
    } catch (const HasToWait&) {
      waited = true;
    }
  });
  if (!second.returned) {
    run(second, nothing);
  }
  Expect(waited == (arrives == Arrives::kDuringItsWrite),
         "the second one waits exactly during the other's write", where);
  Expect(worker.returned && quit.returned, "both go on", where);
  Expect(!world.two_at_once, "two write at once", where);
  Expect(world.on_disk == (worker_works || quit_works),
         "the file is written if either can write it", where);
  Expect(world.successes <= 1, "the file is written once", where);
}

}

int main() {
  int plays = 0;
  for (bool quit_is_second : {true, false}) {
    for (Arrives arrives : {Arrives::kBeforeTheOther, Arrives::kDuringItsWrite,
                            Arrives::kAfterIt}) {
      for (bool worker_works : {true, false}) {
        for (bool quit_works : {true, false}) {
          Play(quit_is_second, arrives, worker_works, quit_works);
          ++plays;
        }
      }
    }
  }
  std::cout << plays << " orders, " << failures << " failures\n";
  return failures != 0;
}
