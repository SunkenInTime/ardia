// Copyright 2026 Ardia. Apache-2.0.

#include <cstdint>
#include <memory>
#include <string>
#include <utility>

#include "base/containers/flat_set.h"
#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "base/scoped_observation.h"
#include "base/task/sequenced_task_runner.h"
#include "chrome/browser/ardia/ac_container_partitions.h"
#include "chrome/browser/ardia/ac_engine.h"
#include "chrome/browser/ardia/ac_storage_clears.h"
#include "chrome/browser/browsing_data/chrome_browsing_data_remover_constants.h"
#include "content/public/browser/browsing_data_filter_builder.h"
#include "content/public/browser/browsing_data_remover.h"
#include "content/public/browser/storage_partition.h"
#include "net/cookies/cookie_partition_key.h"
#include "net/cookies/cookie_partition_key_collection.h"
#include "net/base/schemeful_site.h"
#include "services/network/public/mojom/cookie_manager.mojom.h"
#include "url/gurl.h"

namespace ardia {
namespace {

net::CookiePartitionKeyCollection PartitionsOf(const std::string& domain) {
  base::flat_set<net::CookiePartitionKey> keys;
  for (const char* scheme : {"https://", "http://"}) {
    const net::SchemefulSite top_level(GURL(scheme + domain));
    const net::CookiePartitionKeyCollection matched =
        net::CookiePartitionKeyCollection::MatchesSite(top_level);
    for (const net::CookiePartitionKey& key : matched.PartitionKeys()) {
      keys.insert(key);
    }
  }
  return net::CookiePartitionKeyCollection(std::move(keys));
}

std::unique_ptr<content::BrowsingDataFilterBuilder> SiteFilter(
    const std::string& domain) {
  auto filter = content::BrowsingDataFilterBuilder::Create(
      content::BrowsingDataFilterBuilder::Mode::kDelete);
  filter->AddRegisterableDomain(domain);
  filter->SetCookiePartitionKeyCollection(PartitionsOf(domain));
  return filter;
}

network::mojom::CookieDeletionFilterPtr CookiesPartitionedUnder(
    const std::string& domain) {
  auto filter = network::mojom::CookieDeletionFilter::New();
  filter->cookie_partition_key_collection = PartitionsOf(domain);
  filter->partitioned_state_only = true;
  return filter;
}

constexpr uint64_t kSiteDataTypes =
    chrome_browsing_data_remover::DATA_TYPE_SITE_DATA &
    ~chrome_browsing_data_remover::DATA_TYPE_EXTERNAL_PROTOCOL_DATA;

class SiteClearFence {
 public:
  SiteClearFence(base::WeakPtr<Profile> profile, std::string domain)
      : profile_(std::move(profile)), domain_(std::move(domain)) {
    if (profile_) {
      StateFor<StorageClears>(profile_.get()).BeganSite(domain_);
    }
  }
  SiteClearFence(SiteClearFence&& other) noexcept
      : profile_(std::move(other.profile_)),
        domain_(std::move(other.domain_)) {
    other.profile_ = base::WeakPtr<Profile>();
  }
  SiteClearFence& operator=(const SiteClearFence&) = delete;
  SiteClearFence(const SiteClearFence&) = delete;
  ~SiteClearFence() { End(); }

  void End() {
    if (profile_) {
      StateFor<StorageClears>(profile_.get()).EndedSite(domain_);
      profile_ = base::WeakPtr<Profile>();
    }
  }

 private:
  base::WeakPtr<Profile> profile_;
  std::string domain_;
};

class SiteDataCleared : public content::BrowsingDataRemover::Observer {
 public:
  SiteDataCleared(content::BrowsingDataRemover* remover,
                  Reply reply,
                  uint32_t cookies,
                  std::string domain,
                  SiteClearFence fence,
                  bool containers_cleared)
      : reply_(std::move(reply)),
        cookies_(cookies),
        containers_cleared_(containers_cleared),
        domain_(std::move(domain)),
        fence_(std::move(fence)) {
    observation_.Observe(remover);
  }

  void OnBrowsingDataRemoverDone(uint64_t failed_data_types) override {
    observation_.Reset();
    fence_.End();
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE,
        base::BindOnce(
            [](Reply reply, uint32_t cookies, bool storage,
               std::string domain) {
              reply.Send(base::DictValue()
                             .Set("cookies", static_cast<int>(cookies))
                             .Set("storage", storage)
                             .Set("domain", std::move(domain)));
            },
            std::move(reply_), cookies_,
            failed_data_types == 0 && containers_cleared_,
            std::move(domain_)));
    delete this;
  }

 private:
  Reply reply_;
  const uint32_t cookies_;
  const bool containers_cleared_;
  std::string domain_;
  SiteClearFence fence_;
  base::ScopedObservation<content::BrowsingDataRemover,
                          content::BrowsingDataRemover::Observer>
      observation_{this};
};

}
}

namespace ardia {
namespace {

void ClearSiteInDefaultPartition(Reply reply,
                                 base::WeakPtr<Profile> weak_profile,
                                 std::string domain,
                                 bool containers_cleared) {
  Profile* profile = weak_profile.get();
  if (!profile) {
    return reply.Send(
        base::DictValue().Set("cookies", false).Set("storage", false));
  }
  ardia::SiteClearFence fence(profile->GetWeakPtr(), domain);
  network::mojom::CookieManager* cookies =
      profile->GetDefaultStoragePartition()
          ->GetCookieManagerForBrowserProcess();
  cookies->DeleteCookies(
      ardia::SiteFilter(domain)->BuildCookieDeletionFilter(),
      base::BindOnce(
          [](ardia::Reply reply, base::WeakPtr<Profile> profile,
             std::string domain, ardia::SiteClearFence fence,
             bool containers_cleared, uint32_t own) {
            if (!profile) {
              return reply.Send(base::DictValue()
                                    .Set("cookies", static_cast<int>(own))
                                    .Set("storage", false)
                                    .Set("domain", std::move(domain)));
            }
            profile->GetDefaultStoragePartition()
                ->GetCookieManagerForBrowserProcess()
                ->DeleteCookies(
                    ardia::CookiesPartitionedUnder(domain),
                    base::BindOnce(
                        [](ardia::Reply reply, base::WeakPtr<Profile> profile,
                           std::string domain, ardia::SiteClearFence fence,
                           bool containers_cleared, uint32_t own,
                           uint32_t embedded) {
                          const uint32_t deleted = own + embedded;
                          if (!profile) {
                            return reply.Send(
                                base::DictValue()
                                    .Set("cookies", static_cast<int>(deleted))
                                    .Set("storage", false)
                                    .Set("domain", std::move(domain)));
                          }
                          const std::string target_domain = domain;
                          ardia::StateFor<ardia::StorageClears>(profile.get())
                              .WhenSiteWritesDrained(
                                  target_domain,
                                  base::BindOnce(
                                      [](ardia::Reply reply,
                                         base::WeakPtr<Profile> profile,
                                         std::string domain,
                                         ardia::SiteClearFence fence,
                                         bool containers_cleared,
                                         uint32_t deleted) {
                                        if (!profile) {
                                          return reply.Send(
                                              base::DictValue()
                                                  .Set("cookies",
                                                       static_cast<int>(deleted))
                                                  .Set("storage", false)
                                                  .Set("domain",
                                                       std::move(domain)));
                                        }
                                        content::BrowsingDataRemover* remover =
                                            profile->GetBrowsingDataRemover();
                                        auto filter = ardia::SiteFilter(domain);
                                        remover->RemoveWithFilterAndReply(
                                            base::Time(), base::Time::Max(),
                                            ardia::kSiteDataTypes,
                                            content::BrowsingDataRemover::
                                                    ORIGIN_TYPE_UNPROTECTED_WEB |
                                                content::BrowsingDataRemover::
                                                    ORIGIN_TYPE_PROTECTED_WEB,
                                            std::move(filter),
                                            new ardia::SiteDataCleared(
                                                remover, std::move(reply),
                                                deleted, std::move(domain),
                                                std::move(fence),
                                                containers_cleared));
                                      },
                                      std::move(reply), profile,
                                      std::move(domain), std::move(fence),
                                      containers_cleared, deleted));
                        },
                        std::move(reply), profile, domain, std::move(fence),
                        containers_cleared, own));
          },
          std::move(reply), profile->GetWeakPtr(), domain, std::move(fence),
          containers_cleared));
}

}
}

AC_PROFILE_CALL(ac_site_data_clear, ardia::OffTheRecord::kAllow) {
  const GURL site = ardia::SiteOf(call.String("origin"));
  if (!site.is_valid()) {
    return call.TakeReply().Send(
        base::DictValue().Set("cookies", false).Set("storage", false));
  }
  std::string domain = ardia::RegistrableDomainOf(site);
  base::WeakPtr<Profile> profile = call.profile()->GetWeakPtr();
  if (!call.Bool("containers") || call.off_the_record()) {
    return ardia::ClearSiteInDefaultPartition(call.TakeReply(), profile,
                                              std::move(domain), true);
  }
  const std::string swept = domain;
  ardia::ClearContainerPartitionsWithOutcome(
      call.profile(), ardia::kSiteDataTypes, base::Time(), swept,
      base::BindOnce(&ardia::ClearSiteInDefaultPartition, call.TakeReply(),
                     profile, std::move(domain)));
}
