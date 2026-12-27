// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_CLI_VISIBLE_TABS_H_
#define CHROME_BROWSER_ARDIA_AC_CLI_VISIBLE_TABS_H_

#include "base/functional/callback_helpers.h"

namespace content {
class WebContents;
}

namespace ardia {

void InstallCliVisibleTabs();

base::ScopedClosureRunner KeepTabVisible(content::WebContents* contents);

bool HasOwnVisibleCapture(content::WebContents* contents);

void SetCliVisibleHoldObserver(
    void (*observer)(content::WebContents* contents, bool held));

}

#endif
