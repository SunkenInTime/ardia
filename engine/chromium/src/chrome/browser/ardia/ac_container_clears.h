// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_CONTAINER_CLEARS_H_
#define CHROME_BROWSER_ARDIA_AC_CONTAINER_CLEARS_H_

#include <cstdint>
#include <string>
#include <vector>

#include "base/functional/callback_forward.h"
#include "base/memory/weak_ptr.h"
#include "base/time/time.h"
#include "chrome/browser/ardia/ac_container_partitions.h"

class Profile;
namespace content {
class StoragePartition;
class StoragePartitionConfig;
}

namespace ardia {

void ReportAllSucceeded(base::OnceCallback<void(bool)> done,
                        std::vector<bool> outcomes);

content::StoragePartition* LoadedPartition(
    const base::WeakPtr<Profile>& profile,
    const content::StoragePartitionConfig& config);

void ClearPartition(content::StoragePartition* partition,
                    uint32_t mask,
                    bool cache,
                    base::Time begin,
                    base::Time end,
                    const std::string& domain,
                    base::OnceCallback<void(bool)> done);

void ClearNetworkData(base::WeakPtr<Profile> profile,
                      content::StoragePartition* partition,
                      base::OnceCallback<void(bool)> done);

void ClearPartitionAndNetworkState(base::WeakPtr<Profile> profile,
                                   content::StoragePartition* partition,
                                   const ContainerClearRequest& request,
                                   base::OnceCallback<void(bool)> done);

}

#endif
