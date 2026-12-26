#ifndef ARDIA_WIN_PROFILE_OPS_H_
#define ARDIA_WIN_PROFILE_OPS_H_

#include "ardia/desktop/ac_desktop_profile_unloading.h"
#include "ardia/win/api.h"
#include "base/values.h"

namespace ardia_win {

void RunProfileOp(base::DictValue args,
                  const ardia::desktop::DesktopIdleProfileHooks& idle_hooks,
                  ValueReply reply);

}

#endif
