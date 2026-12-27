#include "closed_tabs_stand_ins.h"
#include "command_storage_backend_under_test.cc"

namespace {

using Backend = sessions::CommandStorageBackend;
const std::vector<std::string> kNames = {"plum", "fig", "pear", "kiwi", "lime", "date"};

struct World {
  fs::path root;
  scoped_refptr<os_crypt_async::Encryptor> encryptor;
  Backend* backend = nullptr;
  size_t removed = 0;
  size_t saved = 0;

  World(const fs::path& root, os_crypt_async::Encryptor* encryptor) : root(root), encryptor(encryptor) {
    fs::remove_all(root);
    Start();
    Save();
    Start();
    backend->ReadLastSessionCommands();
  }
  ~World() { Stop(); }

  void Stop() {
    if (backend) {
      base::DeleteHelper<Backend>::Delete(backend);
    }
    backend = nullptr;
    fake::held.clear();
    fake::later.clear();
  }
  void Start() {
    Stop();
    backend = new Backend(nullptr, base::FilePath(root), sessions::CommandStorageManager::SessionType::kTabRestore, encryptor);
  }
  void Save() {
    std::vector<std::unique_ptr<sessions::SessionCommand>> commands;
    for (size_t at = removed; at < kNames.size(); ++at) {
      commands.push_back(std::make_unique<sessions::SessionCommand>(1, kNames[at]));
    }
    backend->AppendCommands(std::move(commands), true, nullptr);
    saved = removed;
  }
  void Wait() {
    for (const auto& [seconds, task] : std::exchange(fake::later, {})) {
      task();
    }
  }
  bool Step(char step) {
    switch (step) {
      case 'r':
        ++removed;
        backend->DeleteOlderFileOnceSaved();
        return removed < kNames.size();
      case 's':
        Save();
        return true;
      case 'l':
        backend->DeleteLastSession();
        return removed > 0;
      case 'w':
        Wait();
        return true;
      default: {
        const std::string what = step == 'd' ? "delete" : "flush";
        if (!fake::held.erase(what)) {
          fake::held.insert(what);
        }
        return true;
      }
    }
  }
  bool OnDisk(const std::string& name) const {
    for (const auto& entry : fs::recursive_directory_iterator(root)) {
      if (!entry.is_regular_file()) {
        continue;
      }
      std::ifstream in(entry.path(), std::ios::binary);
      std::string bytes((std::istreambuf_iterator<char>(in)), {});
      if (encryptor) {
        for (char& one : bytes) {
          one ^= 0x55;
        }
      }
      if (bytes.find(name) != std::string::npos) {
        return true;
      }
    }
    return false;
  }
  bool KeptAfterARestart() {
    Start();
    const auto read = backend->ReadLastSessionCommands();
    bool same = read.commands.size() == kNames.size() - saved;
    for (size_t at = 0; same && at < read.commands.size(); ++at) {
      same = read.commands[at]->text() == kNames[saved + at];
    }
    return same;
  }
};

long walked = 0;

bool Replay(World& world, const std::string& order) {
  for (const char step : order) {
    if (!world.Step(step)) {
      return false;
    }
  }
  return true;
}

void Fail(const std::string& order, const std::string& why) {
  std::cout << "order '" << order << "': " << why << std::endl;
  _exit(1);
}

void Walk(const fs::path& root, os_crypt_async::Encryptor* encryptor, std::string& order, size_t left) {
  {
    World world(root, encryptor);
    if (!Replay(world, order)) {
      return;
    }
    if (!world.KeptAfterARestart()) {
      Fail(order, "a kept tab is lost");
    }
  }
  {
    World world(root, encryptor);
    Replay(world, order);
    fake::held.clear();
    if (world.removed != world.saved) {
      world.Save();
    }
    if (world.removed) {
      world.backend->DeleteLastSession();
    }
    world.Wait();
    for (size_t at = 0; at < world.removed; ++at) {
      if (world.OnDisk(kNames[at])) {
        Fail(order, kNames[at] + " stays on disk");
      }
    }
    if (!world.KeptAfterARestart()) {
      Fail(order, "a kept tab is lost at the end");
    }
  }
  ++walked;
  if (!left) {
    return;
  }
  for (const char step : {'r', 's', 'l', 'w', 'd', 'f'}) {
    order.push_back(step);
    Walk(root, encryptor, order, left - 1);
    order.pop_back();
  }
}

}

int main(int, char** argv) {
  os_crypt_async::Encryptor encryptor;
  std::string order;
  Walk(argv[1], nullptr, order, std::stoi(argv[2]));
  Walk(argv[1], &encryptor, order, std::stoi(argv[2]) - 1);
  std::cout << "ok " << walked << std::endl;
}
