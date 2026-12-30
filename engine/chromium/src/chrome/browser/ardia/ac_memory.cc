// Copyright 2026 Ardia. Apache-2.0.

#include <atomic>
#include <utility>

#include "base/functional/bind.h"
#include "base/task/thread_pool.h"
#include "base/time/time.h"
#include "base/timer/elapsed_timer.h"
#include "build/build_config.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/webdata_services/web_data_service_factory.h"
#include "components/autofill/core/browser/webdata/autofill_webdata_backend.h"
#include "components/autofill/core/browser/webdata/autofill_webdata_service.h"
#include "components/webdata/common/web_database.h"
#include "components/webdata_services/web_data_service_wrapper.h"
#include "partition_alloc/buildflags.h"
#include "sql/database.h"
#include "third_party/skia/include/core/SkGraphics.h"

#if PA_BUILDFLAG(USE_PARTITION_ALLOC)
#include "partition_alloc/memory_reclaimer.h"
#endif

#if BUILDFLAG(IS_MAC)
#include <malloc/malloc.h>

#include "chrome/browser/ardia/ac_memory_mac.h"
#endif

namespace ardia {
namespace {

std::atomic_bool g_trim_pending{false};

void TrimWebDatabase(autofill::AutofillWebDataBackend* backend) {
  if (WebDatabase* database = backend->GetDatabase()) {
    database->GetSQLConnection()->TrimMemory();
  }
}

void TrimLoadedDatabaseCaches(ProfileManager* profiles) {
  if (!profiles) {
    return;
  }
  for (Profile* profile : profiles->GetLoadedProfiles()) {
    if (!profile->IsRegularProfile() || profile->ShutdownStarted()) {
      continue;
    }
    auto* data = WebDataServiceFactory::GetForProfileIfExists(
        profile, ServiceAccessType::IMPLICIT_ACCESS);
    if (!data) {
      continue;
    }
    for (const auto& service : {data->GetProfileAutofillWebData(),
                                data->GetAccountAutofillWebData()}) {
      if (service) {
        service->GetAutofillBackend(base::BindOnce(&TrimWebDatabase));
      }
    }
  }
}

double ReclaimAllocatorMemory() {
  base::ElapsedTimer timer;
  SkGraphics::PurgeResourceCache();
#if PA_BUILDFLAG(USE_PARTITION_ALLOC)
  ::partition_alloc::MemoryReclaimer::Instance()->ReclaimAll();
#endif
#if BUILDFLAG(IS_MAC)
  constexpr size_t kBoundedPressureReliefGoal = 16u << 20;
  malloc_zone_pressure_relief(nullptr, kBoundedPressureReliefGoal);
#endif
  g_trim_pending.store(false);
  return timer.Elapsed().InMillisecondsF();
}

}
}

AC_ARGS_CALL(ac_memory_trim) {
  ardia::Reply out = call.TakeReply();
  if (ardia::g_trim_pending.exchange(true)) {
    out.Send(base::DictValue().Set("ok", true).Set("coalesced", true));
    return;
  }
  if (g_browser_process && !g_browser_process->IsShuttingDown()) {
    ardia::TrimLoadedDatabaseCaches(g_browser_process->profile_manager());
#if BUILDFLAG(IS_MAC)
    ardia::ReleaseUnusedMacRendererMemory();
#endif
  }
  base::ThreadPool::PostTaskAndReplyWithResult(
      FROM_HERE,
      {base::TaskPriority::BEST_EFFORT,
       base::TaskShutdownBehavior::SKIP_ON_SHUTDOWN},
      base::BindOnce(&ardia::ReclaimAllocatorMemory),
      base::BindOnce(
          [](ardia::Reply out, double ms) {
            out.Send(base::DictValue().Set("ok", true).Set("ms", ms));
          },
          std::move(out)));
}
