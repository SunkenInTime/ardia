// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_container_clears.h"

#include <algorithm>
#include <memory>
#include <optional>
#include <utility>

#include "base/barrier_callback.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/values.h"
#include "chrome/browser/profiles/profile.h"
#include "content/public/browser/browsing_data_filter_builder.h"
#include "content/public/browser/storage_partition.h"
#include "content/public/browser/storage_partition_config.h"
#include "mojo/public/cpp/bindings/callback_helpers.h"
#include "services/network/public/mojom/clear_data_filter.mojom.h"
#include "services/network/public/mojom/cookie_manager.mojom.h"
#include "services/network/public/mojom/network_context.mojom.h"

namespace ardia {
namespace {

constexpr char kHstsSaveMarker[] = "hsts-save.ardia.invalid";

std::unique_ptr<content::BrowsingDataFilterBuilder> SiteFilter(
    const std::string& domain) {
  if (domain.empty()) {
    return nullptr;
  }
  auto filter = content::BrowsingDataFilterBuilder::Create(
      content::BrowsingDataFilterBuilder::Mode::kDelete);
  filter->AddRegisterableDomain(domain);
  return filter;
}

base::OnceClosure AnswerOnce(
    const base::RepeatingCallback<void(bool)>& answer) {
  return mojo::WrapCallbackWithDropHandler(base::BindOnce(answer, true),
                                           base::BindOnce(answer, false));
}

void RemoveHstsSaveMarker(base::WeakPtr<Profile> profile,
                          content::StoragePartitionConfig config,
                          base::RepeatingCallback<void(bool)> answer,
                          base::DictValue state) {
  content::StoragePartition* partition = LoadedPartition(profile, config);
  const std::optional<bool> marked = state.FindBool("result");
  const std::optional<double> observed =
      state.FindDouble("dynamic_sts_observed");
  if (!partition || !marked || (*marked && !observed)) {
    answer.Run(false);
    return;
  }
  if (!*marked) {
    answer.Run(true);
    return;
  }
  const base::Time at = base::Time::FromSecondsSinceUnixEpoch(*observed);
  partition->GetNetworkContext()->ClearNetworkingHistoryBetween(
      at - base::Microseconds(1), at + base::Microseconds(2),
      AnswerOnce(answer));
}

void SaveHsts(base::WeakPtr<Profile> profile,
              content::StoragePartition* partition,
              const base::RepeatingCallback<void(bool)>& answer) {
  network::mojom::NetworkContext* network = partition->GetNetworkContext();
  network->AddHSTS(kHstsSaveMarker, base::Time::Now() + base::Minutes(1), false,
                   base::DoNothing());
  network->GetHSTSState(
      kHstsSaveMarker,
      mojo::WrapCallbackWithDropHandler(
          base::BindOnce(&RemoveHstsSaveMarker, std::move(profile),
                         partition->GetConfig(), answer),
          base::BindOnce(answer, false)));
}

void ClearReadNetworkingHistory(base::WeakPtr<Profile> profile,
                                content::StoragePartitionConfig config,
                                base::Time begin,
                                base::Time end,
                                base::RepeatingCallback<void(bool)> answer,
                                bool read) {
  content::StoragePartition* partition = LoadedPartition(profile, config);
  if (!partition || !read) {
    answer.Run(false);
    return;
  }
  const base::RepeatingCallback<void(bool)> both = base::BarrierCallback<bool>(
      2, base::BindOnce(&ReportAllSucceeded,
                        base::OnceCallback<void(bool)>(answer)));
  partition->GetNetworkContext()->ClearNetworkingHistoryBetween(
      begin, end, AnswerOnce(both));
  SaveHsts(std::move(profile), partition, both);
}

void ClearNetworkingHistory(base::WeakPtr<Profile> profile,
                            content::StoragePartition* partition,
                            base::Time begin,
                            base::Time end,
                            const base::RepeatingCallback<void(bool)>& answer) {
  SaveHsts(profile, partition,
           base::BindRepeating(&ClearReadNetworkingHistory, profile,
                               partition->GetConfig(), begin, end, answer));
}

void ClearNetworkStateFor(base::WeakPtr<Profile> profile,
                          content::StoragePartitionConfig config,
                          ContainerClearRequest request,
                          base::OnceCallback<void(bool)> done,
                          bool cleared) {
  content::StoragePartition* partition = LoadedPartition(profile, config);
  if (!partition) {
    std::move(done).Run(false);
    return;
  }
  const bool cookies =
      request.mask & content::StoragePartition::REMOVE_DATA_MASK_COOKIES;
  const bool networking_history = request.cache && request.domain.empty();
  base::RepeatingCallback<void(bool)> answer = base::BarrierCallback<bool>(
      1 + (cookies ? 5 : 0) + (cookies || request.cache ? 1 : 0) +
          (request.cache ? 1 : 0) + (networking_history ? 1 : 0),
      base::BindOnce(&ReportAllSucceeded, std::move(done)));
  answer.Run(cleared);
  const std::unique_ptr<content::BrowsingDataFilterBuilder> filter =
      SiteFilter(request.domain);
  const auto site = [&filter] {
    return filter ? filter->BuildNetworkServiceFilter() : nullptr;
  };
  network::mojom::NetworkContext* network = partition->GetNetworkContext();
  if (cookies) {
    network->ClearHttpAuthCache(request.begin, request.end, site(),
                                AnswerOnce(answer));
    network->ClearReportingCacheReports(site(), AnswerOnce(answer));
    network->ClearReportingCacheClients(site(), AnswerOnce(answer));
    network->ClearNetworkErrorLogging(site(), AnswerOnce(answer));
    network->ClearTrustTokenData(site(), AnswerOnce(answer));
  }
  if (cookies || request.cache) {
    network->ClearSharedDictionaryCache(request.begin, request.end, site(),
                                        AnswerOnce(answer));
  }
  if (request.cache) {
    network->ClearCorsPreflightCache(site(), AnswerOnce(answer));
  }
  if (networking_history) {
    ClearNetworkingHistory(std::move(profile), partition, request.begin,
                           request.end, answer);
  }
}

}

void ReportAllSucceeded(base::OnceCallback<void(bool)> done,
                        std::vector<bool> outcomes) {
  std::move(done).Run(std::ranges::find(outcomes, false) == outcomes.end());
}

content::StoragePartition* LoadedPartition(
    const base::WeakPtr<Profile>& profile,
    const content::StoragePartitionConfig& config) {
  return profile ? profile->GetStoragePartition(config, false) : nullptr;
}

void ClearPartition(content::StoragePartition* partition,
                    uint32_t mask,
                    bool cache,
                    base::Time begin,
                    base::Time end,
                    const std::string& domain,
                    base::OnceCallback<void(bool)> done) {
  const std::unique_ptr<content::BrowsingDataFilterBuilder> filter =
      SiteFilter(domain);
  base::RepeatingCallback<void(bool)> barrier = base::BarrierCallback<bool>(
      (mask ? 1 : 0) + (cache ? 2 : 0),
      base::BindOnce(&ReportAllSucceeded, std::move(done)));
  if (mask) {
    partition->ClearData(mask, filter.get(), {},
                         filter ? filter->BuildCookieDeletionFilter()
                                : network::mojom::CookieDeletionFilter::New(),
                         false, begin, end, base::BindOnce(barrier, true));
  }
  if (cache) {
    partition->GetNetworkContext()->ClearHttpCache(
        begin, end, filter ? filter->BuildNetworkServiceFilter() : nullptr,
        mojo::WrapCallbackWithDropHandler(base::BindOnce(barrier, true),
                                          base::BindOnce(barrier, false)));
    partition->ClearCodeCaches(
        begin, end,
        filter ? filter->BuildUrlFilter()
               : base::RepeatingCallback<bool(const GURL&)>(),
        base::BindOnce(barrier, true));
  }
}

void ClearNetworkData(base::WeakPtr<Profile> profile,
                      content::StoragePartition* partition,
                      base::OnceCallback<void(bool)> done) {
  constexpr size_t kCalls = 9;
  base::RepeatingCallback<void(bool)> barrier = base::BarrierCallback<bool>(
      kCalls, base::BindOnce(&ReportAllSucceeded, std::move(done)));
  const auto answer = [&barrier] { return AnswerOnce(barrier); };
  network::mojom::NetworkContext* network = partition->GetNetworkContext();
  network->CloseAllConnections(answer());
  network->ClearHttpAuthCache(base::Time(), base::Time::Max(), nullptr,
                              answer());
  network->ClearCorsPreflightCache(nullptr, answer());
  network->ClearReportingCacheReports(nullptr, answer());
  network->ClearReportingCacheClients(nullptr, answer());
  network->ClearNetworkErrorLogging(nullptr, answer());
  network->ClearTrustTokenData(nullptr, answer());
  network->ClearSharedDictionaryCache(base::Time(), base::Time::Max(), nullptr,
                                      answer());
  ClearNetworkingHistory(std::move(profile), partition, base::Time(),
                         base::Time::Max(), barrier);
}

void ClearPartitionAndNetworkState(base::WeakPtr<Profile> profile,
                                   content::StoragePartition* partition,
                                   const ContainerClearRequest& request,
                                   base::OnceCallback<void(bool)> done) {
  ClearPartition(partition, request.mask, request.cache, request.begin,
                 request.end, request.domain,
                 base::BindOnce(&ClearNetworkStateFor, std::move(profile),
                                partition->GetConfig(), request,
                                std::move(done)));
}

}
