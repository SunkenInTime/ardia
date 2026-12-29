// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_TAB_RESTORE_INTERNAL_H_
#define CHROME_BROWSER_ARDIA_AC_TAB_RESTORE_INTERNAL_H_

#include <string>

#include "base/containers/flat_set.h"
#include "base/containers/span.h"
#include "base/functional/callback.h"
#include "components/sessions/core/serialized_navigation_entry.h"

class Profile;

namespace ardia {
namespace tab_restore_internal {

inline constexpr char kTabKey[] = "ac_tab";

std::string PackNavigations(
    int selected,
    base::span<const sessions::SerializedNavigationEntry> navigations);

void ForgetTabHistories(Profile* profile,
                        const base::flat_set<std::string>& keys,
                        base::OnceCallback<void(bool deleted)> then);

}
}

#endif
