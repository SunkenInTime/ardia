#include "storage_stand_ins.h"

#include "storage_partition_under_test.cc"

namespace {

struct Session {
  explicit Session(const fs::path& path) : context(base::FilePath(path)), map(&context) {
    fs::create_directories(path / "Storage/ext");
  }
  content::BrowserContext context;
  content::StoragePartitionImplMap map;
  std::map<std::string, uint64_t> deletions;
};

void RunTasks() {
  while (!fake::tasks.empty()) {
    const std::function<void()> task = std::move(fake::tasks.front());
    fake::tasks.pop_front();
    task();
  }
}

std::string ScopeName(content::ArdiaContainerDeletion::Scope scope) {
  using Scope = content::ArdiaContainerDeletion::Scope;
  return scope == Scope::kFolder ? "folder" : scope == Scope::kData ? "data" : "loaded-data";
}

}

int main(int, char** argv) {
  const fs::path root = argv[1];
  std::map<std::string, std::unique_ptr<Session>> sessions;
  Session* session = nullptr;
  const auto open = [&](const std::string& profile) {
    std::unique_ptr<Session>& found = sessions[profile];
    if (!found) {
      found = std::make_unique<Session>(root / profile);
    }
    session = found.get();
  };
  open("one");
  for (char** at = argv + 2; *at; ++at) {
    const std::string command = *at;
    const size_t colon = command.find(':');
    const std::string verb = command.substr(0, colon);
    const std::string what = colon == std::string::npos ? "" : command.substr(colon + 1);
    const content::StoragePartitionConfig config(what);
    if (verb == "profile") {
      open(what);
    } else if (verb == "die-at") {
      fake::steps_left = std::stoi(what);
    } else if (verb == "keep") {
      fake::kept_by_disk.insert(what);
    } else if (verb == "refuse") {
      fake::refused_by_disk.insert(what);
    } else if (verb == "repair") {
      fake::kept_by_disk.clear();
      fake::refused_by_disk.clear();
    } else if (verb == "use") {
      std::cout << "use " << content::ArdiaUseContainer(&session->context, what) << "\n";
    } else if (verb == "get" || verb == "write") {
      content::StoragePartitionImpl* partition = session->map.Get(config, true);
      CHECK(partition && partition->GetConfig() == config);
      if (verb == "write") {
        fs::create_directories(partition->GetPath().value());
        fake::Step();
        std::ofstream(partition->GetPath().value() / "Cookies") << "living";
      } else {
        std::cout << "get " << partition->GetPath().value().lexically_relative(root).string() << "\n";
      }
    } else if (verb == "start") {
      const content::ArdiaContainerDeletion deletion = content::ArdiaStartContainerDeletion(&session->context, what);
      session->deletions[what] = deletion.id;
      std::cout << "start " << ScopeName(deletion.scope) << "\n";
    } else if (verb == "obliterate") {
      session->map.AsyncObliterate(what, base::DoNothing(), base::DoNothing());
    } else if (verb == "note") {
      content::ArdiaNoteContainerDeletion(&session->context, what, session->deletions[what], base::DoNothing());
    } else if (verb == "clean") {
      session->map.GarbageCollect({}, base::DoNothing());
    } else if (verb == "run") {
      RunTasks();
    } else if (verb == "noted") {
      std::cout << "noted "
                << content::ArdiaIsContainerNoted(session->context.GetPath().Append("Storage/ext").Append(what)) << "\n";
    } else if (verb == "looks") {
      std::cout << "looks " << std::exchange(fake::looks, 0) << "\n";
    } else {
      CHECK(false);
    }
  }
}
