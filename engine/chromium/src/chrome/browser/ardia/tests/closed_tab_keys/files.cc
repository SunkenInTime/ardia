#include "fake_chromium.h"

namespace base {
struct FilePath {
  std::string path;
  FilePath AppendASCII(const std::string& name) const { return {path + "/" + name}; }
  FilePath AddExtensionASCII(const std::string& extension) const { return {path + "." + extension}; }
};
std::string HexEncode(const std::string& text) {
  return "hex-" + text;
}
std::vector<std::string> g_tried;
std::set<std::string> g_stuck;
bool DeleteFile(const FilePath& path) {
  g_tried.push_back(path.path);
  return !g_stuck.contains(path.path);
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
std::vector<base::OnceClosure> g_tasks;
struct Runner {
  void PostTaskAndReplyWithResult(int, base::OnceCallback<bool()> task, base::OnceCallback<void(bool)> reply) {
    g_tasks.push_back([task = std::move(task), reply = std::move(reply)]() mutable { std::move(reply).Run(std::move(task).Run()); });
  }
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
  const std::vector<std::string> files = {"histories/hex-asleep", "histories/hex-asleep.new", "histories/hex-closed", "histories/hex-closed.new"};
  for (unsigned some = 0; some < 16; ++some) {
    std::set<std::string> stuck;
    for (unsigned at = 0; at < files.size(); ++at) {
      if (some & (1u << at)) {
        stuck.insert(files[at]);
      }
    }
    base::g_tried.clear();
    base::g_stuck = stuck;
    std::optional<bool> answer;
    ForgetTabHistories(&one, base::flat_set<std::string>({"open", "asleep", "closed"}), [&](bool deleted) { answer = deleted; });
    assert(!answer && base::g_tried.empty() && g_tasks.size() == 1);
    std::move(g_tasks[0]).Run();
    g_tasks.clear();
    assert(base::g_tried == files && answer == stuck.empty());
  }
  base::g_tried.clear();
  DeleteTabHistory({files[0]});
  assert(base::g_tried == std::vector<std::string>({files[0], files[1]}));
  std::puts("closed tab files scenarios passed");
}
