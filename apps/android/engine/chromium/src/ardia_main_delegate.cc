#include "ardia/android/ardia_main_delegate.h"

#include <utility>

#include "ardia/android/ardia_content_browser_client.h"
#include "ardia/android/ardia_content_client.h"
#include "ardia/android/ardia_descriptors.h"
#include "base/android/apk_assets.h"
#include "base/check_op.h"
#include "base/files/file.h"
#include "base/posix/global_descriptors.h"
#include "content/public/browser/android/compositor.h"
#include "content/public/browser/browser_main_runner.h"
#include "ui/base/resource/resource_bundle.h"

namespace ardia {

ArdiaMainDelegate::ArdiaMainDelegate() = default;
ArdiaMainDelegate::~ArdiaMainDelegate() = default;

std::optional<int> ArdiaMainDelegate::BasicStartupComplete() {
  content::Compositor::Initialize();
  return std::nullopt;
}

void ArdiaMainDelegate::PreSandboxStartup() {
  InitializeResourceBundle();
}

std::variant<int, content::MainFunctionParams> ArdiaMainDelegate::RunProcess(
    const std::string& process_type,
    content::MainFunctionParams main_function_params) {
  if (!process_type.empty()) {
    return std::move(main_function_params);
  }
  auto main_runner = content::BrowserMainRunner::Create();
  int exit_code = main_runner->Initialize(std::move(main_function_params));
  DCHECK_LT(exit_code, 0);
  std::ignore = main_runner.release();
  return 0;
}

content::ContentClient* ArdiaMainDelegate::CreateContentClient() {
  content_client_ = std::make_unique<ArdiaContentClient>();
  return content_client_.get();
}

content::ContentBrowserClient* ArdiaMainDelegate::CreateContentBrowserClient() {
  browser_client_ = std::make_unique<ArdiaContentBrowserClient>();
  return browser_client_.get();
}

void ArdiaMainDelegate::InitializeResourceBundle() {
  auto* global_descriptors = base::GlobalDescriptors::GetInstance();
  int pak_fd = global_descriptors->MaybeGet(kArdiaPakDescriptor);
  base::MemoryMappedFile::Region pak_region;
  if (pak_fd >= 0) {
    pak_region = global_descriptors->GetRegion(kArdiaPakDescriptor);
  } else {
    pak_fd =
        base::android::OpenApkAsset("assets/ardia_chromium.pak", &pak_region);
    global_descriptors->Set(kArdiaPakDescriptor, pak_fd, pak_region);
  }
  DCHECK_GE(pak_fd, 0);
  base::File pak_file(pak_fd);
  ui::ResourceBundle::InitSharedInstanceWithPakFileRegion(pak_file.Duplicate(),
                                                          pak_region);
  ui::ResourceBundle::GetSharedInstance().AddDataPackFromFileRegion(
      std::move(pak_file), pak_region, ui::k100Percent);
}

}
