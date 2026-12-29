#include <cassert>
#include <cstdio>
#include <iostream>
#include <iterator>
#include <string>

#include "ardia/linux/ac_linux_main_world_evaluation_script.h"

namespace script = ardiacore::linux_app::main_world_evaluation;

void TestResultLimit() {
  assert(script::KeepsResult(0));
  assert(script::KeepsResult(script::kResultLimit));
  assert(!script::KeepsResult(script::kResultLimit + 1));
}

void TestExpressionKeepsTheCodeWhole() {
  const std::string code = "post('result', \"\\u2028\");\n// tail";
  const std::string expression = script::Expression(code);
  assert(expression.starts_with(script::kExpressionStart));
  assert(expression.ends_with(script::kExpressionEnd));
  assert(expression.size() == script::kExpressionStart.size() + code.size() +
                                  script::kExpressionEnd.size());
  assert(expression.substr(script::kExpressionStart.size(), code.size()) ==
         code);
}

int main(int argc, char** argv) {
  if (argc == 2 && std::string(argv[1]) == "--wrap") {
    const std::string code((std::istreambuf_iterator<char>(std::cin)),
                           std::istreambuf_iterator<char>());
    std::cout << script::Expression(code);
    return 0;
  }
  TestResultLimit();
  TestExpressionKeepsTheCodeWhole();
  std::puts("ok");
  return 0;
}
