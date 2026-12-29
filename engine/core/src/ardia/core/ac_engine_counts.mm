#include "ardia/core/ac_engine_counts.h"

#include <cstring>
#include <iterator>
#include <time.h>

#include "base/functional/bind.h"
#include "base/location.h"
#include "base/values.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "content/public/browser/browser_task_traits.h"
#include "content/public/browser/browser_thread.h"

extern void (*g_ardia_kept_frame_counted)(const char* what);

namespace ardiacore {

namespace {

constexpr const char* kKeys[] = {
    "keptFramesHeld",
    "keptFramesReleasedAtLimit",
    "keptFramesReleasedUnderPressure",
    "memorySaverKeptPageRearms",
};

static_assert(std::size(kKeys) ==
              static_cast<size_t>(EngineCount::kMemorySaverKeptPageRearm) +
                  1);

void SendCount(EngineCount count, double at_ms) {
  ardia::Emit("engine.counts", nullptr,
              base::DictValue()
                  .Set("at", at_ms)
                  .Set("counts", base::DictValue().Set(
                                     kKeys[static_cast<size_t>(count)], 1)));
}

void KeptFrameCounted(const char* what) {
  if (!what) {
    return;
  }
  if (std::strcmp(what, "held") == 0) {
    CountForApp(EngineCount::kKeptFrameHeld);
  } else if (std::strcmp(what, "releasedAtLimit") == 0) {
    CountForApp(EngineCount::kKeptFrameReleasedAtLimit);
  } else if (std::strcmp(what, "releasedUnderPressure") == 0) {
    CountForApp(EngineCount::kKeptFrameReleasedUnderPressure);
  }
}

}

void CountForApp(EngineCount count) {
  DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
  content::GetUIThreadTaskRunner({})->PostTask(
      FROM_HERE,
      base::BindOnce(&SendCount, count,
                     static_cast<double>(clock_gettime_nsec_np(CLOCK_MONOTONIC) / 1000000)));
}

void InstallEngineCounts() {
  g_ardia_kept_frame_counted = &KeptFrameCounted;
}

}
