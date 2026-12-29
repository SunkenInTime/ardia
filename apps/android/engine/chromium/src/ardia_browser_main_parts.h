#ifndef ARDIA_ANDROID_ARDIA_BROWSER_MAIN_PARTS_H_
#define ARDIA_ANDROID_ARDIA_BROWSER_MAIN_PARTS_H_

#include <memory>

#include "content/public/browser/browser_main_parts.h"

namespace ardia {

class ArdiaBrowserContext;

class ArdiaBrowserMainParts : public content::BrowserMainParts {
 public:
  ArdiaBrowserMainParts();
  ArdiaBrowserMainParts(const ArdiaBrowserMainParts&) = delete;
  ArdiaBrowserMainParts& operator=(const ArdiaBrowserMainParts&) = delete;
  ~ArdiaBrowserMainParts() override;

  int PreEarlyInitialization() override;
  int PreMainMessageLoopRun() override;
  void PostMainMessageLoopRun() override;

  ArdiaBrowserContext* browser_context() { return browser_context_.get(); }
  ArdiaBrowserContext* GetOrCreateOffTheRecordBrowserContext();
  void ResetOffTheRecordBrowserContext();

 private:
  std::unique_ptr<ArdiaBrowserContext> browser_context_;
  std::unique_ptr<ArdiaBrowserContext> off_the_record_browser_context_;
};

}

#endif
