// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_CLI_HOLD_PRIORITY_H_
#define CHROME_BROWSER_ARDIA_AC_CLI_HOLD_PRIORITY_H_

namespace content {
class WebContents;
}

namespace ardia {

void SetHeldTabPriority(content::WebContents* contents, bool held);

}

#endif
