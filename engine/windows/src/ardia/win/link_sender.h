#ifndef ARDIA_WIN_LINK_SENDER_H_
#define ARDIA_WIN_LINK_SENDER_H_

#include "base/values.h"

namespace base {
class CommandLine;
}

namespace ardia_win {

void NoteLinkSender(base::CommandLine* command_line);

base::DictValue LinkSender(const base::CommandLine& command_line);

}

#endif
