#pragma once
#include "base/time/time.h"

namespace base {

struct PlatformThread {
  static void Sleep(TimeDelta delta) { TimeTicks::now += delta.milliseconds; }
};

}
