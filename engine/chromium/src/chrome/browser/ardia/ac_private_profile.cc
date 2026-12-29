// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_private_profile.h"

#include "base/logging.h"
#include "chrome/browser/prefs/incognito_mode_prefs.h"
#include "chrome/browser/profiles/profile.h"

namespace ardia {

Profile* OpenPrivateProfile(Profile* original) {
  if (Profile* open = original->GetPrimaryOTRProfile(false)) {
    return open;
  }
  if (!IncognitoModePrefs::IsIncognitoTypeAllowed(
          original, IncognitoModePrefs::IncognitoModeType::kStandard)) {
    LOG(WARNING) << "Ardia: private windows are turned off by a policy or by "
                    "parental controls";
    return nullptr;
  }
  return original->GetPrimaryOTRProfile(true);
}

}
