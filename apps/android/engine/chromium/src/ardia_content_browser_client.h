#ifndef ARDIA_ANDROID_ARDIA_CONTENT_BROWSER_CLIENT_H_
#define ARDIA_ANDROID_ARDIA_CONTENT_BROWSER_CLIENT_H_

#include <memory>
#include <string>
#include <vector>

#include "base/memory/raw_ptr.h"
#include "content/public/browser/content_browser_client.h"

namespace ardia {

class ArdiaBrowserContext;
class ArdiaBrowserMainParts;

class ArdiaContentBrowserClient : public content::ContentBrowserClient {
 public:
  static ArdiaContentBrowserClient* Get();

  ArdiaContentBrowserClient();
  ArdiaContentBrowserClient(const ArdiaContentBrowserClient&) = delete;
  ArdiaContentBrowserClient& operator=(const ArdiaContentBrowserClient&) =
      delete;
  ~ArdiaContentBrowserClient() override;

  ArdiaBrowserContext* browser_context();
  ArdiaBrowserContext* GetOrCreateOffTheRecordBrowserContext();
  void ResetOffTheRecordBrowserContext();

  std::unique_ptr<content::BrowserMainParts> CreateBrowserMainParts(
      bool is_integration_test) override;
  std::string GetUserAgent() override;
  blink::UserAgentMetadata GetUserAgentMetadata() override;
  void GetAdditionalMappedFilesForChildProcess(
      const base::CommandLine& command_line,
      int child_process_id,
      content::PosixFileDescriptorInfo* mappings) override;
  void ConfigureNetworkContextParams(
      content::BrowserContext* context,
      bool in_memory,
      const base::FilePath& relative_partition_path,
      network::mojom::NetworkContextParams* network_context_params,
      cert_verifier::mojom::CertVerifierCreationParams*
          cert_verifier_creation_params) override;
  std::vector<base::FilePath> GetNetworkContextsParentDirectory() override;

 private:
  raw_ptr<ArdiaBrowserMainParts> browser_main_parts_ = nullptr;
};

}

#endif
