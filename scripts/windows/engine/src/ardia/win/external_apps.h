#ifndef ARDIA_WIN_EXTERNAL_APPS_H_
#define ARDIA_WIN_EXTERNAL_APPS_H_

#include <string>

#include "ardia/desktop/ac_desktop_app_links.h"

namespace ardia_win {

ardia::desktop::DesktopProgram ProgramForLinks(const std::string& scheme,
                                               const std::string& name);

}

#endif
