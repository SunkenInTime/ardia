#include "fake_chromium.h"

namespace base {
struct FilePath {
  std::string path;
  FilePath AppendASCII(const std::string& name) const { return {path + "/" + name}; }
};
std::string HexEncode(const std::string& text) {
  return "hex-" + text;
}
}

struct TabKeyBinding {
  Profile* profile_;
  std::string key_;
  Profile* profile() const { return profile_; }
  const std::string& key() const { return key_; }
};
std::set<TabKeyBinding*>& LiveBindings() {
  static std::set<TabKeyBinding*> bindings;
  return bindings;
}
std::vector<std::string> g_deleted;
void DeleteTabHistory(base::FilePath path) {
  g_deleted.push_back(path.path);
}
struct Runner {
  void PostTask(int, base::OnceClosure task) { std::move(task).Run(); }
};
Runner* TabHistoryFiles() {
  static Runner runner;
  return &runner;
}
base::FilePath TabHistoryDir(Profile*) {
  return {"histories"};
}
#define FROM_HERE 0

FORGET_TAB_HISTORIES

int main() {
  Profile one;
  Profile two;
  TabKeyBinding open{&one, "open"};
  TabKeyBinding elsewhere{&two, "asleep"};
  LiveBindings() = {&open, &elsewhere};
  ForgetTabHistories(&one, base::flat_set<std::string>({"open", "asleep", "closed"}));
  assert(g_deleted == (std::vector<std::string>{"histories/hex-asleep", "histories/hex-closed"}));
  std::puts("closed tab files scenarios passed");
}
