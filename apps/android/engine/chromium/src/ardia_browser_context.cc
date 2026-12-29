#include "ardia/android/ardia_browser_context.h"

#include "base/check.h"
#include "base/path_service.h"
#include "components/keyed_service/content/browser_context_dependency_manager.h"
#include "components/keyed_service/core/simple_dependency_manager.h"
#include "components/keyed_service/core/simple_factory_key.h"
#include "components/keyed_service/core/simple_key_map.h"
#include "content/public/browser/zoom_level_delegate.h"

namespace ardia {

ArdiaBrowserContext::ArdiaBrowserContext(bool off_the_record)
    : off_the_record_(off_the_record) {
  CHECK(base::PathService::Get(base::DIR_ANDROID_APP_DATA, &path_));
  key_ = std::make_unique<SimpleFactoryKey>(path_, off_the_record_);
  SimpleKeyMap::GetInstance()->Associate(this, key_.get());
  BrowserContextDependencyManager::GetInstance()->CreateBrowserContextServices(
      this);
}

ArdiaBrowserContext::~ArdiaBrowserContext() {
  NotifyWillBeDestroyed();
  DependencyManager::PerformInterlockedTwoPhaseShutdown(
      BrowserContextDependencyManager::GetInstance(), this,
      SimpleDependencyManager::GetInstance(), key_.get());
  SimpleKeyMap::GetInstance()->Dissociate(this);
  ShutdownStoragePartitions();
}

base::FilePath ArdiaBrowserContext::GetPath() const {
  return path_;
}

std::unique_ptr<content::ZoomLevelDelegate>
ArdiaBrowserContext::CreateZoomLevelDelegate(const base::FilePath&) {
  return nullptr;
}

bool ArdiaBrowserContext::IsOffTheRecord() {
  return off_the_record_;
}

content::DownloadManagerDelegate*
ArdiaBrowserContext::GetDownloadManagerDelegate() {
  return nullptr;
}

content::BrowserPluginGuestManager* ArdiaBrowserContext::GetGuestManager() {
  return nullptr;
}

storage::SpecialStoragePolicy* ArdiaBrowserContext::GetSpecialStoragePolicy() {
  return nullptr;
}

content::PlatformNotificationService*
ArdiaBrowserContext::GetPlatformNotificationService() {
  return nullptr;
}

content::PushMessagingService* ArdiaBrowserContext::GetPushMessagingService() {
  return nullptr;
}

content::StorageNotificationService*
ArdiaBrowserContext::GetStorageNotificationService() {
  return nullptr;
}

content::SSLHostStateDelegate* ArdiaBrowserContext::GetSSLHostStateDelegate() {
  return nullptr;
}

content::PermissionControllerDelegate*
ArdiaBrowserContext::GetPermissionControllerDelegate() {
  return nullptr;
}

content::ReduceAcceptLanguageControllerDelegate*
ArdiaBrowserContext::GetReduceAcceptLanguageControllerDelegate() {
  return nullptr;
}

content::ClientHintsControllerDelegate*
ArdiaBrowserContext::GetClientHintsControllerDelegate() {
  return nullptr;
}

content::BackgroundFetchDelegate*
ArdiaBrowserContext::GetBackgroundFetchDelegate() {
  return nullptr;
}

content::BackgroundSyncController*
ArdiaBrowserContext::GetBackgroundSyncController() {
  return nullptr;
}

content::BrowsingDataRemoverDelegate*
ArdiaBrowserContext::GetBrowsingDataRemoverDelegate() {
  return nullptr;
}

}
