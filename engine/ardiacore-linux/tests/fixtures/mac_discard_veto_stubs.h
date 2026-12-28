#pragma once

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <utility>
#include <vector>

#define FROM_HERE ::base::Location()
#define DOCUMENT_USER_DATA_KEY_DECL() static_assert(true, "")
#define DOCUMENT_USER_DATA_KEY_IMPL(Type) static_assert(true, "")
#define WEB_CONTENTS_USER_DATA_KEY_DECL() static_assert(true, "")
#define WEB_CONTENTS_USER_DATA_KEY_IMPL(Type) static_assert(true, "")

namespace base {

struct Location {};

class TimeDelta {
 public:
  constexpr TimeDelta() = default;
  constexpr explicit TimeDelta(int64_t microseconds) : microseconds_(microseconds) {}
  constexpr bool is_positive() const { return microseconds_ > 0; }
  constexpr int64_t microseconds() const { return microseconds_; }
  constexpr auto operator<=>(const TimeDelta&) const = default;

 private:
  int64_t microseconds_ = 0;
};

constexpr TimeDelta Seconds(int64_t seconds) {
  return TimeDelta(seconds * 1000000);
}

inline int64_t g_clock_microseconds = 1000000000;

class Time {
 public:
  constexpr Time() = default;
  static Time Now() { return Time(g_clock_microseconds); }
  constexpr Time operator+(TimeDelta delta) const { return Time(microseconds_ + delta.microseconds()); }
  constexpr TimeDelta operator-(Time other) const { return TimeDelta(microseconds_ - other.microseconds_); }
  constexpr auto operator<=>(const Time&) const = default;

 private:
  constexpr explicit Time(int64_t microseconds) : microseconds_(microseconds) {}
  int64_t microseconds_ = 0;
};

class TimeTicks {
 public:
  constexpr TimeTicks() = default;
  static TimeTicks Now() { return TimeTicks(g_clock_microseconds); }
  constexpr TimeTicks operator+(TimeDelta delta) const { return TimeTicks(microseconds_ + delta.microseconds()); }
  constexpr auto operator<=>(const TimeTicks&) const = default;

 private:
  constexpr explicit TimeTicks(int64_t microseconds) : microseconds_(microseconds) {}
  int64_t microseconds_ = 0;
};

template <typename T>
class WeakPtr {
 public:
  WeakPtr() = default;
  explicit WeakPtr(T* value) : value_(value) {}
  T* get() const { return value_; }
  T* operator->() const { return value_; }
  explicit operator bool() const { return value_ != nullptr; }

 private:
  T* value_ = nullptr;
};

template <typename T>
class NoDestructor {
 public:
  NoDestructor() = default;
  T& operator*() { return value_; }

 private:
  T value_;
};

class ScopedClosureRunner {
 public:
  ScopedClosureRunner() = default;
  explicit ScopedClosureRunner(std::function<void()> closure) : closure_(std::move(closure)) {}
  ScopedClosureRunner(ScopedClosureRunner&& other) : closure_(std::exchange(other.closure_, nullptr)) {}
  ScopedClosureRunner& operator=(ScopedClosureRunner&& other) {
    RunAndReset();
    closure_ = std::exchange(other.closure_, nullptr);
    return *this;
  }
  ~ScopedClosureRunner() { RunAndReset(); }
  explicit operator bool() const { return static_cast<bool>(closure_); }
  void RunAndReset() {
    if (closure_) {
      std::function<void()> closure = std::exchange(closure_, nullptr);
      closure();
    }
  }

 private:
  std::function<void()> closure_;
};

class OneShotTimer {
 public:
  void Start(Location, TimeDelta, std::function<void()> task) {
    task_ = std::move(task);
    running_ = true;
  }
  void Stop() {
    task_ = nullptr;
    running_ = false;
  }
  bool IsRunning() const { return running_; }

 private:
  std::function<void()> task_;
  bool running_ = false;
};

template <typename T>
T* Unretained(T* pointer) {
  return pointer;
}

template <typename Method, typename Receiver>
std::function<void()> BindOnce(Method method, Receiver receiver) {
  return [method, receiver] { (receiver->*method)(); };
}

}

namespace blink::mojom {
enum class SuddenTerminationDisablerType { kBeforeUnloadHandler, kUnloadHandler };
}

namespace content {
class BrowserContext;
class WebContents;
}

namespace download {

class DownloadItem {
 public:
  enum DownloadState { IN_PROGRESS, COMPLETE };
  DownloadState state = IN_PROGRESS;
  content::WebContents* web_contents = nullptr;
  DownloadState GetState() const { return state; }
};

}

namespace blink::scheduler {
enum class WebSchedulerTrackedFeature {
  kWebSocket, kWebSocketSticky, kWebTransport, kWebTransportSticky,
  kWebRTC, kWebRTCSticky, kOutstandingNetworkRequestDirectSocket,
};
}

namespace content {

class RenderFrameHost {
 public:
  using Feature = blink::scheduler::WebSchedulerTrackedFeature;
  struct Features {
    std::vector<Feature> values;
    bool Has(Feature feature) const {
      return std::ranges::find(values, feature) != values.end();
    }
  };
  Features features;
  const Features& GetBackForwardCacheDisablingFeatures() const { return features; }
  bool live = true;
  bool before_unload = false;
  std::vector<RenderFrameHost*> children;
  std::map<const void*, std::shared_ptr<void>> document_data;

  bool IsRenderFrameLive() const { return live; }
  bool GetSuddenTerminationDisablerState(blink::mojom::SuddenTerminationDisablerType type) const {
    return type == blink::mojom::SuddenTerminationDisablerType::kBeforeUnloadHandler && before_unload;
  }
  void ForEachRenderFrameHost(std::function<void(RenderFrameHost*)> visit) {
    visit(this);
    for (RenderFrameHost* child : children) {
      child->ForEachRenderFrameHost(visit);
    }
  }
};

using RenderFrameHostImpl = RenderFrameHost;

template <typename T>
class DocumentUserData {
 public:
  static T* GetForCurrentDocument(RenderFrameHost* frame) {
    auto found = frame->document_data.find(Key());
    return found == frame->document_data.end() ? nullptr : static_cast<T*>(found->second.get());
  }
  static T* GetOrCreateForCurrentDocument(RenderFrameHost* frame) {
    if (T* existing = GetForCurrentDocument(frame)) {
      return existing;
    }
    std::shared_ptr<T> created(new T(frame));
    frame->document_data[Key()] = created;
    return created.get();
  }

 protected:
  explicit DocumentUserData(RenderFrameHost*) {}

 private:
  static const void* Key() {
    static const char key = 0;
    return &key;
  }
};

class DownloadManager {
 public:
  using DownloadVector = std::vector<download::DownloadItem*>;
  DownloadVector items;
  void GetAllDownloads(DownloadVector* all) { *all = items; }
};

class BrowserContext {
 public:
  DownloadManager manager;
  bool has_manager = true;
  DownloadManager* GetDownloadManager() { return has_manager ? &manager : nullptr; }
};

class DownloadItemUtils {
 public:
  static WebContents* GetOriginalWebContents(download::DownloadItem* item) { return item->web_contents; }
};

class NavigationHandle {
 public:
  bool primary_main_frame = true;
  bool committed = true;
  bool same_document = false;
  bool from_back_forward_cache = false;
  bool post = false;
  RenderFrameHost* frame = nullptr;

  bool IsInPrimaryMainFrame() const { return primary_main_frame; }
  bool HasCommitted() const { return committed; }
  bool IsSameDocument() const { return same_document; }
  bool IsServedFromBackForwardCache() const { return from_back_forward_cache; }
  bool IsPost() const { return post; }
  RenderFrameHost* GetRenderFrameHost() const { return frame; }
};

class WebContents {
 public:
  RenderFrameHost main_frame;
  BrowserContext* browser_context = nullptr;
  bool being_destroyed = false;
  std::map<const void*, std::shared_ptr<void>> user_data;

  RenderFrameHost* GetPrimaryMainFrame() { return &main_frame; }
  BrowserContext* GetBrowserContext() { return browser_context; }
  bool IsBeingDestroyed() const { return being_destroyed; }
  base::WeakPtr<WebContents> GetWeakPtr() { return base::WeakPtr<WebContents>(this); }
  void RemoveUserData(const void* key) { user_data.erase(key); }
};

template <typename T>
class WebContentsUserData {
 public:
  static T* FromWebContents(WebContents* contents) {
    auto found = contents->user_data.find(UserDataKey());
    return found == contents->user_data.end() ? nullptr : static_cast<T*>(found->second.get());
  }
  static void CreateForWebContents(WebContents* contents) {
    if (!FromWebContents(contents)) {
      std::shared_ptr<T> created(new T(contents));
      contents->user_data[UserDataKey()] = created;
    }
  }
  static const void* UserDataKey() {
    static const char key = 0;
    return &key;
  }
  WebContents& GetWebContents() const { return *contents_; }

 protected:
  explicit WebContentsUserData(WebContents& contents) : contents_(&contents) {}

 private:
  WebContents* contents_;
};

}

namespace ardia {

inline int g_visible_holds = 0;

inline base::ScopedClosureRunner KeepTabVisible(content::WebContents*) {
  ++g_visible_holds;
  return base::ScopedClosureRunner([] { --g_visible_holds; });
}

}

namespace performance_manager {

class FrameNode {
 public:
  bool had_user_activation = false;
  std::vector<const FrameNode*> children;

  bool HadUserActivation() const { return had_user_activation; }
  const std::vector<const FrameNode*>& GetChildFrameNodes() const { return children; }
};

class PageNode {
 public:
  bool uses_web_rtc = false;
  bool web_lock = false;
  bool indexed_db_lock = false;
  bool IsHoldingWebLock() const { return web_lock; }
  bool IsHoldingBlockingIndexedDBLock() const { return indexed_db_lock; }
  content::WebContents* contents = nullptr;
  std::vector<const FrameNode*> main_frames;

  bool UsesWebRTC() const { return uses_web_rtc; }
  base::WeakPtr<content::WebContents> GetWebContents() const { return base::WeakPtr<content::WebContents>(contents); }
  const std::vector<const FrameNode*>& GetMainFrameNodes() const { return main_frames; }
};

}
