#ifndef ARDIA_DESKTOP_AC_DESKTOP_APP_LINKS_H_
#define ARDIA_DESKTOP_AC_DESKTOP_APP_LINKS_H_

#include <string>

#include "ardia/desktop/ac_desktop_engine_ops.h"
#include "base/values.h"

namespace ardia::desktop {

struct DesktopProgram {
  std::string name;
  std::string path;
};

using DesktopProgramLookup = DesktopProgram (*)(const std::string& scheme,
                                                const std::string& name);

void InstallDesktopExternalApps(DesktopBridgeEventEmitter emit,
                                DesktopProgramLookup lookup);
void UninstallDesktopExternalApps();
void ResolveDesktopExternalApp(const std::string& id, bool open, bool remember);
base::ListValue DesktopExternalLaunchesForTest();

}

#endif
