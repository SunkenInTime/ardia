#ifndef ARDIA_DESKTOP_AC_DESKTOP_CAST_H_
#define ARDIA_DESKTOP_AC_DESKTOP_CAST_H_

#include <string>

#include "ardia/desktop/ac_desktop_engine_ops.h"
#include "ardia/desktop/ac_desktop_profile_ops.h"
#include "base/functional/callback.h"
#include "base/values.h"

class Profile;

namespace content {
class WebContents;
}

namespace ardia::desktop {

using DesktopCastHolder = base::RepeatingCallback<bool(content::WebContents*)>;
using DesktopCastDialogDelivery =
    base::RepeatingCallback<void(content::WebContents*, base::DictValue)>;
using DesktopCastRoutesDelivery =
    base::RepeatingCallback<void(Profile*, base::ListValue)>;
using DesktopCastPreparation = base::RepeatingCallback<void(Profile*)>;

void InstallDesktopCastHost(DesktopCastHolder holds,
                            DesktopCastDialogDelivery dialog,
                            DesktopCastRoutesDelivery routes,
                            DesktopCastPreparation prepare);
void InstallDesktopCast(DesktopBridgeEventEmitter emit,
                        ProfileDisplayNameFn display_name);

bool ShowDesktopCastDialog(content::WebContents* contents);
void StartDesktopCasting(int dialog_id,
                         const std::string& sink_id,
                         int cast_mode);
void StopDesktopCasting(int dialog_id, const std::string& route_id);
void CloseDesktopCastDialog(int dialog_id);

void WatchDesktopCastRoutes(Profile* profile);
void TerminateDesktopCastRoute(const std::string& route_id);

}

#endif
