#ifndef ARDIA_WIN_START_SETTLED_H_
#define ARDIA_WIN_START_SETTLED_H_

#include <mutex>

namespace ardia_win {

template <typename Mutex = std::mutex>
class StartSettled {
 public:
  template <typename Write>
  void Finish(Write write) {
    std::lock_guard<Mutex> lock(mutex_);
    written_ = written_ || write();
  }

 private:
  Mutex mutex_;
  bool written_ = false;
};

}

#endif
