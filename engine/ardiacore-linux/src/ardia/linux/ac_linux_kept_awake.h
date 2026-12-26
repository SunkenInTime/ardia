#ifndef ARDIA_LINUX_AC_LINUX_KEPT_AWAKE_H_
#define ARDIA_LINUX_AC_LINUX_KEPT_AWAKE_H_

#include <vector>

#include "ardia/linux/ac_linux_tab_sleep.h"

namespace ardiacore {

LinuxTabKeptAwake LinuxTabKeptAwakeNow(content::WebContents* contents);
std::vector<int> LinuxTabKeptAwakeCodesNow(content::WebContents* contents);

}

#endif
