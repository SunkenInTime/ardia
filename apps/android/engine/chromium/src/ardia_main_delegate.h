#ifndef ARDIA_ANDROID_ARDIA_MAIN_DELEGATE_H_
#define ARDIA_ANDROID_ARDIA_MAIN_DELEGATE_H_

#include <memory>
#include <optional>
#include <string>
#include <variant>

#include "content/public/app/content_main_delegate.h"

namespace ardia {

class ArdiaContentBrowserClient;
class ArdiaContentClient;

class ArdiaMainDelegate : public content::ContentMainDelegate {
 public:
  ArdiaMainDelegate();
  ArdiaMainDelegate(const ArdiaMainDelegate&) = delete;
  ArdiaMainDelegate& operator=(const ArdiaMainDelegate&) = delete;
  ~ArdiaMainDelegate() override;

  std::optional<int> BasicStartupComplete() override;
  void PreSandboxStartup() override;
  std::variant<int, content::MainFunctionParams> RunProcess(
      const std::string& process_type,
      content::MainFunctionParams main_function_params) override;
  content::ContentClient* CreateContentClient() override;
  content::ContentBrowserClient* CreateContentBrowserClient() override;

 private:
  static void InitializeResourceBundle();

  std::unique_ptr<ArdiaContentClient> content_client_;
  std::unique_ptr<ArdiaContentBrowserClient> browser_client_;
};

}

#endif
