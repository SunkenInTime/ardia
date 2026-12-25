#ifndef ARDIA_DESKTOP_AC_DESKTOP_ACTION_POPUP_H_
#define ARDIA_DESKTOP_AC_DESKTOP_ACTION_POPUP_H_

#include <string>

#include "ardia/desktop/ac_desktop_engine_ops.h"
#include "chrome/browser/ui/extensions/extension_popup_types.h"

namespace ardia::desktop {

void InstallDesktopActionPopup(DesktopBridgeEventEmitter emit);
void UninstallDesktopActionPopup();
ShowPopupCallback TakeDesktopActionPopup(const std::string& extension_id);

}

#endif
