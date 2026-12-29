#ifndef ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_REQUESTS_H_
#define ARDIA_DESKTOP_AC_DESKTOP_EXTENSION_REQUESTS_H_

#include <cstdint>
#include <string>

#include "ardia/desktop/ac_desktop_engine_ops.h"
#include "ardia/desktop/ac_desktop_link_to_copy.h"
#include "base/functional/callback_forward.h"
#include "chrome/browser/ui/extensions/extension_popup_types.h"

class BrowserWindowInterface;

namespace ardia::desktop {

using WindowOfBrowser = uint64_t (*)(const BrowserWindowInterface* browser);

void InstallDesktopExtensionRequests(DesktopBridgeEventEmitter emit,
                                     DesktopQuestion ask,
                                     WindowOfBrowser window_of);
void UninstallDesktopExtensionRequests();
bool IsExtensionPopupWaiting(int request,
                             const BrowserWindowInterface* browser,
                             const std::string& extension_id);
void CloseExtensionPopupIfTabMoves(int request, base::OnceClosure close);
void EndExtensionPopupOfMovedTab(BrowserWindowInterface* browser);
void EndExtensionPopupOfClosedTab(const std::string& key);
void AnswerExtensionPopup(int request, extensions::ExtensionHost* shown);

}

#endif
