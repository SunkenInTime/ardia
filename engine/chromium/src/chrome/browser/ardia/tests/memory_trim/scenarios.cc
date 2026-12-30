#include <cassert>
#include <cstdio>
#include <functional>
#include <string_view>
#include <utility>
#include <vector>

#define PA_BUILDFLAG(flag) 1
#define FROM_HERE 0
#define AC_ARGS_CALL(name) void name(ardia::Call& call)

std::function<void()> worker;
std::vector<std::function<void()>> database_tasks;
int purges, reclaims, replies, coalesced;
bool on_worker, on_database;

namespace base {
struct DictValue {
  bool merged = false;
  DictValue& Set(std::string_view key, double value) {
    if (key == "coalesced") {
      merged = value;
    }
    return *this;
  }
};
struct ElapsedTimer {
  ElapsedTimer Elapsed() { return {}; }
  double InMillisecondsF() { return 1; }
};
template <typename F, typename... Args>
auto BindOnce(F fn, Args... args) {
  return std::bind_front(fn, args...);
}
enum class TaskPriority { BEST_EFFORT };
enum class TaskShutdownBehavior { SKIP_ON_SHUTDOWN };
struct ThreadPool {
  static void PostTaskAndReplyWithResult(
      int, std::pair<TaskPriority, TaskShutdownBehavior>,
      std::function<double()> task, std::function<void(double)> done) {
    assert(!worker);
    worker = [=] {
      on_worker = true;
      double ms = task();
      on_worker = false;
      done(ms);
    };
  }
};
}

namespace ardia {
struct Reply {
  void Send(base::DictValue reply) {
    ++replies;
    coalesced += reply.merged;
  }
};
struct Call {
  Reply TakeReply() { return {}; }
};
}

struct SkGraphics {
  static void PurgeResourceCache() {
    assert(on_worker);
    ++purges;
  }
};
namespace partition_alloc {
struct MemoryReclaimer {
  static MemoryReclaimer* Instance() {
    static MemoryReclaimer reclaimer;
    return &reclaimer;
  }
  void ReclaimAll() {
    assert(on_worker && purges == reclaims + 1);
    ++reclaims;
  }
};
}

struct WebDatabase {
  int trims = 0;
  WebDatabase* GetSQLConnection() { return this; }
  void TrimMemory() {
    assert(on_database);
    ++trims;
  }
};
namespace autofill {
struct AutofillWebDataBackend {
  WebDatabase* database;
  WebDatabase* GetDatabase() { return database; }
  void GetAutofillBackend(std::function<void(AutofillWebDataBackend*)> callback) {
    database_tasks.push_back([this, callback] { callback(this); });
  }
};
}

struct Profile {
  bool regular, closing, loaded;
  autofill::AutofillWebDataBackend *local, *account;
  bool IsRegularProfile() { return regular; }
  bool ShutdownStarted() { return closing; }
  auto GetProfileAutofillWebData() { return local; }
  auto GetAccountAutofillWebData() { return account; }
};
enum class ServiceAccessType { IMPLICIT_ACCESS };
struct WebDataServiceFactory {
  static Profile* GetForProfileIfExists(Profile* profile, ServiceAccessType) {
    assert(profile->regular && !profile->closing);
    return profile->loaded ? profile : nullptr;
  }
};
struct ProfileManager {
  std::vector<Profile*> profiles;
  auto GetLoadedProfiles() { return profiles; }
};
struct BrowserProcess {
  bool closing;
  ProfileManager* profiles;
  bool IsShuttingDown() { return closing; }
  ProfileManager* profile_manager() { return profiles; }
} *g_browser_process;

#include "chrome/browser/ardia/ac_memory.cc"

int main() {
  ardia::Call call;
  for (int flags = 0; flags < 512; ++flags) {
    WebDatabase local, account;
    autofill::AutofillWebDataBackend a{&local}, b{&account};
    Profile target{bool(flags & 1), bool(flags & 2), bool(flags & 4),
                   flags & 8 ? &a : nullptr, flags & 16 ? &b : nullptr};
    ProfileManager manager{{&target}};
    BrowserProcess browser{bool(flags & 32), flags & 64 ? &manager : nullptr};
    g_browser_process = flags & 128 ? &browser : nullptr;
    ac_memory_trim(call);
    ac_memory_trim(call);
    const bool eligible = g_browser_process && !browser.closing && browser.profiles &&
                          target.regular && !target.closing && target.loaded;
    const size_t expected = size_t(eligible && target.local) +
                            size_t(eligible && target.account);
    assert(database_tasks.size() == expected);
    assert(replies == 2 * flags + 1 && coalesced == flags + 1);
    if (flags & 256) {
      a.database = nullptr;
    }
    on_database = true;
    for (auto& task : database_tasks) {
      task();
    }
    database_tasks.clear();
    on_database = false;
    assert(local.trims == int(eligible && target.local && a.database));
    assert(account.trims == int(eligible && target.account));
    std::exchange(worker, {})();
    assert(reclaims == flags + 1 && replies == 2 * flags + 2);
  }
  puts("cache trim passed");
}
