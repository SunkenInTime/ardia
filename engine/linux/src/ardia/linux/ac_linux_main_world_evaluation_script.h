#ifndef ARDIA_LINUX_AC_LINUX_MAIN_WORLD_EVALUATION_SCRIPT_H_
#define ARDIA_LINUX_AC_LINUX_MAIN_WORLD_EVALUATION_SCRIPT_H_

#include <cstddef>
#include <string>
#include <string_view>

namespace ardiacore::linux_app::main_world_evaluation {

inline constexpr size_t kResultLimit = 4 * 1024 * 1024;

inline constexpr std::string_view kExpressionStart =
    "new Promise((resolve) => {(function(post){'use strict';\n";

inline constexpr std::string_view kExpressionEnd =
    "\n})((kind, json) => {if (kind === 'result') "
    "resolve(typeof json === 'string' ? json : 'null');});})";

inline std::string Expression(std::string_view code) {
  std::string expression;
  expression.reserve(kExpressionStart.size() + code.size() +
                     kExpressionEnd.size());
  expression.append(kExpressionStart);
  expression.append(code);
  expression.append(kExpressionEnd);
  return expression;
}

inline bool KeepsResult(size_t bytes) {
  return bytes <= kResultLimit;
}

}

#endif
