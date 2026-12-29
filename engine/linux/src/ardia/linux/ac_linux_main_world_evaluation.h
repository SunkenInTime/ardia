#ifndef ARDIA_LINUX_AC_LINUX_MAIN_WORLD_EVALUATION_H_
#define ARDIA_LINUX_AC_LINUX_MAIN_WORLD_EVALUATION_H_

#include <optional>
#include <string>

#include "base/functional/callback.h"

namespace content {
class WebContents;
}

namespace ardiacore {

using MainWorldEvaluated =
    base::OnceCallback<void(std::optional<std::string> json)>;

void EvaluateInMainWorld(content::WebContents* contents,
                         const std::string& code,
                         MainWorldEvaluated done);

}

#endif
