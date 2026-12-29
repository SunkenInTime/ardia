#include "ardia/android/ardia_content_browser_client.h"

#include "ardia/android/ardia_browser_context.h"
#include "ardia/android/ardia_browser_main_parts.h"
#include "ardia/android/ardia_descriptors.h"
#include "base/posix/global_descriptors.h"
#include "components/embedder_support/user_agent_utils.h"
#include "content/public/browser/browser_context.h"
#include "content/public/browser/posix_file_descriptor_info.h"
#include "services/network/public/mojom/network_context.mojom.h"
#include "third_party/blink/public/common/user_agent/user_agent_metadata.h"

namespace ardia {

namespace {
ArdiaContentBrowserClient* g_browser_client = nullptr;
}

ArdiaContentBrowserClient* ArdiaContentBrowserClient::Get() {
  return g_browser_client;
}

ArdiaContentBrowserClient::ArdiaContentBrowserClient() {
  g_browser_client = this;
}

ArdiaContentBrowserClient::~ArdiaContentBrowserClient() {
  if (g_browser_client == this) {
    g_browser_client = nullptr;
  }
}

ArdiaBrowserContext* ArdiaContentBrowserClient::browser_context() {
  return browser_main_parts_ ? browser_main_parts_->browser_context() : nullptr;
}

ArdiaBrowserContext*
ArdiaContentBrowserClient::GetOrCreateOffTheRecordBrowserContext() {
  return browser_main_parts_
             ? browser_main_parts_->GetOrCreateOffTheRecordBrowserContext()
             : nullptr;
}

void ArdiaContentBrowserClient::ResetOffTheRecordBrowserContext() {
  if (browser_main_parts_) {
    browser_main_parts_->ResetOffTheRecordBrowserContext();
  }
}

std::unique_ptr<content::BrowserMainParts>
ArdiaContentBrowserClient::CreateBrowserMainParts(bool is_integration_test) {
  auto parts = std::make_unique<ArdiaBrowserMainParts>();
  browser_main_parts_ = parts.get();
  return parts;
}

std::string ArdiaContentBrowserClient::GetUserAgent() {
  return embedder_support::GetUserAgent();
}

blink::UserAgentMetadata ArdiaContentBrowserClient::GetUserAgentMetadata() {
  return embedder_support::GetUserAgentMetadata();
}

void ArdiaContentBrowserClient::GetAdditionalMappedFilesForChildProcess(
    const base::CommandLine& command_line,
    int child_process_id,
    content::PosixFileDescriptorInfo* mappings) {
  auto* descriptors = base::GlobalDescriptors::GetInstance();
  mappings->ShareWithRegion(kArdiaPakDescriptor,
                            descriptors->Get(kArdiaPakDescriptor),
                            descriptors->GetRegion(kArdiaPakDescriptor));
}

void ArdiaContentBrowserClient::ConfigureNetworkContextParams(
    content::BrowserContext* context,
    bool in_memory,
    const base::FilePath& relative_partition_path,
    network::mojom::NetworkContextParams* network_context_params,
    cert_verifier::mojom::CertVerifierCreationParams*
        cert_verifier_creation_params) {
  network_context_params->user_agent = GetUserAgent();
  network_context_params->accept_language = "en-us,en";
  network_context_params->enable_zstd = true;
  if (!in_memory && context && !context->IsOffTheRecord()) {
    base::FilePath base_path = context->GetPath();
    if (!relative_partition_path.empty()) {
      base_path = base_path.Append(relative_partition_path);
    }
    network_context_params->file_paths =
        network::mojom::NetworkContextFilePaths::New();
    network_context_params->file_paths->data_directory =
        base_path.Append(FILE_PATH_LITERAL("Network"));
    network_context_params->file_paths->unsandboxed_data_path = base_path;
    network_context_params->file_paths->http_cache_directory =
        base_path.Append(FILE_PATH_LITERAL("Cache"));
  }
}

std::vector<base::FilePath>
ArdiaContentBrowserClient::GetNetworkContextsParentDirectory() {
  if (auto* context = browser_context()) {
    return {context->GetPath()};
  }
  return {};
}

}
