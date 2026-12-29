#pragma once

namespace base {

class Process {
 public:
  enum class Priority { kBestEffort, kUserVisible, kUserBlocking };
};

}
