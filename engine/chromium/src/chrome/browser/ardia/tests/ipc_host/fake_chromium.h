#pragma once

#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/containers/span.h"

#define FROM_HERE 0
#define BUILDFLAG(flag) 0
#define HANDLE_EINTR(call) call
#define LOG(severity) fake::Log()
#define LOG_IF(severity, condition) (static_cast<void>(condition), fake::Log())
#define PCHECK(condition) assert(condition)
#define IGNORE_EINTR(call) call

namespace content {
class WebContents;
}

namespace fake {

struct Log {
  template <typename T>
  const Log& operator<<(const T&) const {
    return *this;
  }
};

struct Queue {
  char name = 'u';
  std::deque<std::function<void()>> tasks;
};

struct World {
  Queue ui;
  std::vector<std::shared_ptr<Queue>> runners;
  std::string input;
  size_t read = 0;
  std::string output;
  std::string replies;
  bool writes_fail = false;
  bool a_write_failed = false;
  std::vector<content::WebContents*> live;
  int created = 0;
  int loads = 0;
  std::function<void()> terminating;
};

inline thread_local World* world = nullptr;

}

namespace base {

template <typename Signature>
class Callback;

template <typename R, typename... Args>
class Callback<R(Args...)> {
 public:
  Callback() = default;
  template <typename F>
    requires(!std::is_same_v<std::decay_t<F>, Callback>)
  Callback(F run) : run_(std::move(run)) {}
  R Run(Args... args) const { return run_(std::forward<Args>(args)...); }
  R operator()(Args... args) const { return Run(std::forward<Args>(args)...); }

 private:
  std::function<R(Args...)> run_;
};

template <typename Signature>
using OnceCallback = Callback<Signature>;
template <typename Signature>
using RepeatingCallback = Callback<Signature>;
using OnceClosure = Callback<void()>;

template <typename T>
T* Unretained(T* pointer) {
  return pointer;
}

template <typename F, typename... Bound>
auto BindOnce(F run, Bound... bound) {
  return [=](auto&&... args) { return std::invoke(run, bound..., std::forward<decltype(args)>(args)...); };
}

template <typename F, typename... Bound>
auto BindRepeating(F run, Bound... bound) {
  return BindOnce(run, bound...);
}

template <typename T>
using scoped_refptr = std::shared_ptr<T>;

struct CallbackListSubscription {};
struct MayBlock {};
enum class TaskPriority { USER_BLOCKING };
enum class TaskShutdownBehavior { CONTINUE_ON_SHUTDOWN };
struct TaskTraits {
  MayBlock may_block;
  TaskPriority priority;
  TaskShutdownBehavior shutdown;
};

class SequencedTaskRunner {
 public:
  explicit SequencedTaskRunner(std::shared_ptr<fake::Queue> queue) : queue_(std::move(queue)) {}
  static scoped_refptr<SequencedTaskRunner> GetCurrentDefault() {
    return std::make_shared<SequencedTaskRunner>(std::shared_ptr<fake::Queue>(std::shared_ptr<void>(), &fake::world->ui));
  }
  void PostTask(int, std::function<void()> task) {
    queue_->tasks.push_back(std::move(task));
    if (queue_->name == 'u') fake::world->replies += 'q';
  }
  template <typename Task, typename Reply>
  void PostTaskAndReplyWithResult(int, Task task, Reply reply) {
    queue_->tasks.push_back([task, reply, name = queue_->name] {
      auto result = task();
      fake::world->ui.tasks.push_back([reply, result] { reply(result); });
      char tag = name;
      if constexpr (std::is_same_v<decltype(result), bool>) tag = result ? name : 'x';
      fake::world->replies += tag;
    });
  }

 private:
  std::shared_ptr<fake::Queue> queue_;
};

struct ThreadPool {
  static scoped_refptr<SequencedTaskRunner> CreateSequencedTaskRunner(const TaskTraits&) {
    fake::world->runners.push_back(std::make_shared<fake::Queue>());
    fake::world->runners.back()->name = fake::world->runners.size() == 1 ? 'r' : 'w';
    return std::make_shared<SequencedTaskRunner>(fake::world->runners.back());
  }
};

class File {
 public:
  explicit File(int fd) : fd_(fd) {}
  bool IsValid() const { return fd_ >= 0; }
  std::optional<size_t> ReadAtCurrentPosNoBestEffort(span<uint8_t> into) {
    const size_t count = std::min(into.size(), fake::world->input.size() - fake::world->read);
    if (count > 0) std::memcpy(into.data(), fake::world->input.data() + fake::world->read, count);
    fake::world->read += count;
    return count;
  }
  bool WriteAtCurrentPosAndCheck(span<const uint8_t> bytes) {
    if (fake::world->writes_fail) {
      fake::world->a_write_failed = true;
      return false;
    }
    fake::world->output.append(reinterpret_cast<const char*>(bytes.data()), bytes.size());
    return true;
  }

 private:
  int fd_;
};

struct Environment {
  static std::unique_ptr<Environment> Create() { return std::make_unique<Environment>(); }
  std::optional<std::string> GetVar(const char*) { return std::nullopt; }
};

inline bool StringToUint64(const std::string& text, uint64_t* value) {
  *value = std::strtoull(text.c_str(), nullptr, 10);
  return !text.empty();
}

}

using base::scoped_refptr;

class GURL {
 public:
  explicit GURL(std::string spec) : spec_(std::move(spec)) {}
  bool is_valid() const { return !spec_.empty(); }
  const std::string& spec() const { return spec_; }

 private:
  std::string spec_;
};

namespace url {
struct Origin {};
}
namespace blink {
inline bool IsRendererDebugURL(const GURL&) { return false; }
}
namespace ui {
enum PageTransition { PAGE_TRANSITION_TYPED };
}
namespace gfx {
struct Rect {
  Rect(int, int) {}
};
}
struct Profile {};
struct ProfileManager {
  static Profile* GetLastUsedProfile() { return nullptr; }
};

namespace content {

struct WeakDocumentPtr {};

class NavigationHandle {
 public:
  explicit NavigationHandle(GURL url) : url_(std::move(url)) {}
  bool IsInPrimaryMainFrame() const { return true; }
  bool HasCommitted() const { return true; }
  const GURL& GetURL() const { return url_; }

 private:
  GURL url_;
};

class NavigationController {
 public:
  struct LoadURLParams {
    explicit LoadURLParams(GURL address) : url(std::move(address)) {}
    GURL url;
    ui::PageTransition transition_type = ui::PAGE_TRANSITION_TYPED;
  };
  void LoadURLWithParams(const LoadURLParams& params) {
    url = params.url;
    ++fake::world->loads;
  }
  GURL url{""};
};

class WebContentsDelegate {
 public:
  virtual ~WebContentsDelegate() = default;
  virtual void CanDownload(const GURL&, const std::string&, base::OnceCallback<void(bool)>) = 0;
};

class WebContentsObserver {
 public:
  virtual ~WebContentsObserver() = default;
  virtual void DidFinishNavigation(NavigationHandle*) = 0;

 protected:
  void Observe(WebContents* contents);

 private:
  WebContents* observed_ = nullptr;
};

class WebContents {
 public:
  struct CreateParams {
    explicit CreateParams(Profile*) {}
    bool initially_hidden = false;
  };
  static std::unique_ptr<WebContents> Create(const CreateParams& params) {
    assert(params.initially_hidden);
    return std::make_unique<WebContents>();
  }
  WebContents() {
    fake::world->live.push_back(this);
    ++fake::world->created;
  }
  ~WebContents() {
    assert(!observer && !delegate);
    std::erase(fake::world->live, this);
  }
  void SetDelegate(WebContentsDelegate* next) { delegate = next; }
  NavigationController& GetController() { return controller; }
  void Resize(const gfx::Rect&) {}

  NavigationController controller;
  WebContentsObserver* observer = nullptr;
  WebContentsDelegate* delegate = nullptr;
};

inline void WebContentsObserver::Observe(WebContents* contents) {
  if (observed_) observed_->observer = nullptr;
  observed_ = contents;
  if (observed_) observed_->observer = this;
}

}

namespace browser_shutdown {
inline base::CallbackListSubscription AddAppTerminatingCallback(std::function<void()> callback) {
  fake::world->terminating = std::move(callback);
  return {};
}
}

namespace ardiacore {
inline bool OutOfProcessEngine() { return true; }
}

inline bool (*g_ardia_external_protocol_dialog)(const GURL&,
                                                content::WebContents*,
                                                bool,
                                                const std::optional<url::Origin>&,
                                                content::WeakDocumentPtr,
                                                const std::u16string&) = nullptr;
