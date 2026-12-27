#include "closed_tabs_stand_ins.h"
#include "command_storage_backend_under_test.cc"

namespace {

std::vector<std::unique_ptr<sessions::SessionCommand>> Commands(const std::string& names) {
  std::vector<std::unique_ptr<sessions::SessionCommand>> commands;
  std::stringstream in(names);
  for (std::string name; std::getline(in, name, ',');) {
    commands.push_back(std::make_unique<sessions::SessionCommand>(1, name));
  }
  return commands;
}

}

int main(int argc, char** argv) {
  const base::FilePath root{fs::path(argv[1])};
  scoped_refptr<os_crypt_async::Encryptor> encryptor;
  if (std::string_view(argv[2]) == "encrypted") {
    encryptor = new os_crypt_async::Encryptor;
  }
  using Type = sessions::CommandStorageManager::SessionType;
  const Type type = std::string_view(argv[2]) == "open-tabs" ? Type::kSessionRestore : Type::kTabRestore;
  auto* backend = new sessions::CommandStorageBackend(nullptr, root, type, encryptor);
  for (int i = 3; i < argc; ++i) {
    const std::string step = argv[i];
    const size_t at = step.find(':');
    const std::string what = step.substr(0, at);
    const std::string names = at == std::string::npos ? "" : step.substr(at + 1);
    const auto failed = [] { std::cout << "failed\n"; };
    if (what == "read") {
      std::string read;
      for (const auto& command : backend->ReadLastSessionCommands().commands) {
        read += (read.empty() ? "" : ",") + command->text();
      }
      std::cout << "read " << read << "\n";
    } else if (what == "add") {
      backend->AppendCommands(Commands(names), false, failed);
    } else if (what == "rewrite") {
      backend->AppendCommands(Commands(names), true, failed);
    } else if (what == "remove") {
#ifndef UNPATCHED
      backend->DeleteOlderFileOnceSaved();
#endif
      backend->AppendCommands(Commands(names), true, failed);
      backend->DeleteLastSession();
    } else if (what == "stop") {
      fake::steps_left = std::stoi(names);
    } else if (what == "power" || what == "killed") {
      fake::power_cut = what == "power";
    } else if (what == "fail") {
      fake::failing.insert(names);
    } else if (what == "hold") {
      fake::held.insert(names);
    } else if (what == "free") {
      fake::held.erase(names);
    } else if (what == "wait") {
      for (const auto& [seconds, task] : std::exchange(fake::later, {})) {
        std::cout << "after " << seconds << "\n";
        task();
      }
    } else {
      return 2;
    }
  }
  fake::End(0);
}
