#ifndef ARDIA_LINUX_AC_LINUX_HAND_OFF_LAUNCH_H_
#define ARDIA_LINUX_AC_LINUX_HAND_OFF_LAUNCH_H_

#include <string>
#include <vector>

namespace base {
class FilePath;
}

namespace ardiacore {

void SetLinuxHandOffLaunch(std::string data_dir, std::vector<std::string> launch_argv);
int HandOffWebLinksOnly();
int ClaimArdiaEngine(const base::FilePath& user_data_dir);
int HandOffAfterSingleton(void (*release_singleton)());

}

#endif
