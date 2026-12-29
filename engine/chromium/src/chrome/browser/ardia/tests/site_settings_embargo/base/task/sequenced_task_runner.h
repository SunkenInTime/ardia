#pragma once
#include <memory>
#include <utility>
#ifndef FROM_HERE
#define FROM_HERE 0
#endif
namespace base {
class SequencedTaskRunner {
 public:
  static SequencedTaskRunner* GetCurrentDefault() {
    static SequencedTaskRunner runner;
    return &runner;
  }
  template <typename Task>
  void PostTask(int, Task task) {
    task();
  }
};
}
