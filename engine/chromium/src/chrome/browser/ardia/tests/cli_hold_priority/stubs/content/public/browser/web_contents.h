#pragma once
#include <map>
#include <memory>
#include <string>
#include <typeindex>
#include <vector>
#include "base/functional/callback.h"
#include "ui/gfx/geometry/size.h"

namespace content {

enum class Visibility { HIDDEN, OCCLUDED, VISIBLE };

struct UserDataHolder {
  virtual ~UserDataHolder() = default;
};

class WebContents {
 public:
  Visibility visibility = Visibility::HIDDEN;
  bool destroyed = false;
  int capturers = 0;
  std::map<std::type_index, std::unique_ptr<UserDataHolder>> user_data;
  base::WeakPtrFactory<WebContents> weak_factory{this};

  base::WeakPtr<WebContents> GetWeakPtr() { return weak_factory.GetWeakPtr(); }
  bool IsBeingDestroyed() const { return destroyed; }
  Visibility GetVisibility() const { return visibility; }
  base::ScopedClosureRunner IncrementCapturerCount(const gfx::Size&, bool, bool, bool) {
    ++capturers;
    return base::ScopedClosureRunner(base::OnceClosure([this] { --capturers; }));
  }
};

template <typename T>
class WebContentsUserData : public UserDataHolder {
 public:
  explicit WebContentsUserData(WebContents&) {}
  static void CreateForWebContents(WebContents* contents) {
    auto& slot = contents->user_data[std::type_index(typeid(T))];
    if (!slot) slot = std::unique_ptr<T>(new T(contents));
  }
  static T* FromWebContents(WebContents* contents) {
    auto it = contents->user_data.find(std::type_index(typeid(T)));
    return it == contents->user_data.end() ? nullptr : static_cast<T*>(it->second.get());
  }
};

#define WEB_CONTENTS_USER_DATA_KEY_DECL() [[maybe_unused]] static int kUserDataKey
#define WEB_CONTENTS_USER_DATA_KEY_IMPL(Type) [[maybe_unused]] int Type::kUserDataKey = 0

class DevToolsAgentHostClient {
 public:
  std::string type = "RemoteDebugger";
  std::string GetTypeForMetrics() const { return type; }
};

class DevToolsAgentHost {
 public:
  static inline constexpr char kTypePage[] = "page";
  static inline constexpr char kTypeFrame[] = "iframe";
  static inline constexpr char kTypeTab[] = "tab";
  WebContents* contents = nullptr;
  std::string type = kTypePage;
  std::string GetType() const { return type; }
  WebContents* GetWebContents() { return contents; }
};

struct TaskRunner {
  std::vector<base::OnceClosure> tasks;
  void PostTask(base::Location, base::OnceClosure task) { tasks.push_back(std::move(task)); }
  void RunAll() {
    auto due = std::move(tasks);
    tasks.clear();
    for (auto& task : due) std::move(task).Run();
  }
};

struct NoTraits {};
inline TaskRunner* GetUIThreadTaskRunner(NoTraits) {
  static TaskRunner runner;
  return &runner;
}

inline int (*g_ardia_own_visible_capture_count)(WebContents* contents) = nullptr;

}
