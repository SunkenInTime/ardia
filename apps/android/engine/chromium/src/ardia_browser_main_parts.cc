#include "ardia/android/ardia_browser_main_parts.h"

#include "ardia/android/ardia_browser_context.h"
#include "base/time/time.h"
#include "content/public/browser/spare_render_process_host_manager.h"
#include "net/android/network_change_notifier_factory_android.h"

namespace ardia {

ArdiaBrowserMainParts::ArdiaBrowserMainParts() = default;
ArdiaBrowserMainParts::~ArdiaBrowserMainParts() = default;

int ArdiaBrowserMainParts::PreEarlyInitialization() {
  net::NetworkChangeNotifier::SetFactory(
      new net::NetworkChangeNotifierFactoryAndroid());
  return 0;
}

int ArdiaBrowserMainParts::PreMainMessageLoopRun() {
  browser_context_ = std::make_unique<ArdiaBrowserContext>(false);
  content::SpareRenderProcessHostManager::Get().WarmupSpare(
      browser_context_.get());
  return 0;
}

ArdiaBrowserContext*
ArdiaBrowserMainParts::GetOrCreateOffTheRecordBrowserContext() {
  if (!off_the_record_browser_context_) {
    off_the_record_browser_context_ =
        std::make_unique<ArdiaBrowserContext>(true);
  }
  return off_the_record_browser_context_.get();
}

void ArdiaBrowserMainParts::ResetOffTheRecordBrowserContext() {
  off_the_record_browser_context_.reset();
}

void ArdiaBrowserMainParts::PostMainMessageLoopRun() {
  off_the_record_browser_context_.reset();
  browser_context_.reset();
}

}
