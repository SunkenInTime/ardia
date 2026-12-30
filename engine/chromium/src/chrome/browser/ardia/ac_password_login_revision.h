#pragma once

#include <string>

#include "base/feature_list.h"
#include "build/build_config.h"
#include "components/password_manager/core/browser/features/password_features.h"
#include "components/password_manager/core/browser/password_store/stored_credential.h"

namespace ardia {

inline bool PasswordReadsCanBePartial() {
#if BUILDFLAG(IS_WIN)
  return false;
#else
  return base::FeatureList::IsEnabled(password_manager::features::kSkipUndecryptablePasswords);
#endif
}

inline std::string PasswordLoginRevision(
    const password_manager::StoredCredential& credential,
    bool account) {
  if (!credential.primary_key) {
    return {};
  }
  return std::string(account ? "a:" : "p:") +
         std::to_string(credential.primary_key->value()) + ":" +
         std::to_string(credential.date_password_modified.ToDeltaSinceWindowsEpoch().InMicroseconds());
}

}
