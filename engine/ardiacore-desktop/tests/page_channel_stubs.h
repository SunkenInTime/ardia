#ifndef ARDIA_DESKTOP_TESTS_PAGE_CHANNEL_STUBS_H_
#define ARDIA_DESKTOP_TESTS_PAGE_CHANNEL_STUBS_H_

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace base {
template <typename T>
class NoDestructor {
 public:
  T& operator*() { return value_; }

 private:
  T value_;
};
class TimeDelta {
 public:
  explicit TimeDelta(double seconds) : seconds_(seconds) {}
  double InSecondsF() const { return seconds_; }

 private:
  double seconds_;
};
class TimeTicks {
 public:
  static inline double now = 100;
  static TimeTicks Now() { return TimeTicks(now); }
  TimeTicks() = default;
  explicit TimeTicks(double at) : at_(at) {}
  TimeDelta operator-(TimeTicks other) const {
    return TimeDelta(at_ - other.at_);
  }

 private:
  double at_ = 0;
};
inline std::string StrCat(std::initializer_list<std::string_view> parts) {
  std::string all;
  for (std::string_view part : parts) {
    all += part;
  }
  return all;
}
template <typename T>
std::string NumberToString(T value) {
  return std::to_string(value);
}
struct WritableMapping {
  std::string* bytes = nullptr;
};
struct ByteSpan {
  std::string* target = nullptr;
  std::string_view source;
  void copy_from(ByteSpan other) { *target = std::string(other.source); }
};
inline ByteSpan span(WritableMapping& mapping) {
  return {mapping.bytes, {}};
}
inline ByteSpan as_byte_span(std::string_view text) {
  return {nullptr, text};
}
struct MappedReadOnlyRegion;
class ReadOnlySharedMemoryRegion {
 public:
  static MappedReadOnlyRegion Create(size_t size);
  ReadOnlySharedMemoryRegion() = default;
  ReadOnlySharedMemoryRegion(ReadOnlySharedMemoryRegion&&) = default;
  ReadOnlySharedMemoryRegion& operator=(ReadOnlySharedMemoryRegion&&) = default;
  ReadOnlySharedMemoryRegion Duplicate() const {
    ReadOnlySharedMemoryRegion copy;
    copy.bytes = bytes;
    return copy;
  }
  std::shared_ptr<std::string> bytes;
};
struct MappedReadOnlyRegion {
  ReadOnlySharedMemoryRegion region;
  WritableMapping mapping;
  bool IsValid() const { return region.bytes != nullptr; }
};
inline MappedReadOnlyRegion ReadOnlySharedMemoryRegion::Create(size_t) {
  MappedReadOnlyRegion made;
  made.region.bytes = std::make_shared<std::string>();
  made.mapping.bytes = made.region.bytes.get();
  return made;
}
template <typename Fn, typename Frame>
auto BindRepeating(Fn* fn, Frame* frame) {
  return [fn, frame](auto receiver) { fn(frame, std::move(receiver)); };
}
}

class GURL {
 public:
  GURL() = default;
  explicit GURL(std::string spec) : spec_(std::move(spec)) {}
  bool SchemeIsHTTPOrHTTPS() const {
    return spec_.starts_with("http://") || spec_.starts_with("https://");
  }
  bool SchemeIsFile() const { return spec_.starts_with("file://"); }
  const std::string& spec() const { return spec_; }

 private:
  std::string spec_;
};

namespace url {
class Origin {
 public:
  explicit Origin(std::string text) : text_(std::move(text)) {}
  std::string Serialize() const { return text_; }

 private:
  std::string text_;
};
}

namespace blink {
struct DocumentToken {
  uint64_t token = 0;
  uint64_t value() const { return token; }
};
}

namespace blink::mojom {
enum class UserActivationNotificationType { kInteraction };
}

namespace content {
class RenderFrameHost;
class WebContents;
}

namespace mojo {
template <typename Interface>
struct PendingAssociatedReceiver {};
}

namespace ardia::desktop_page::mojom {
class PageHost {
 public:
  virtual ~PageHost() = default;
  virtual void Post(const std::string& kind, const std::string& json) = 0;
  virtual void NotePageScript(const blink::DocumentToken& document,
                              int32_t script_id) = 0;
};
class PageAgent {
 public:
  void Call(const std::string& kind, const std::string& json) {
    calls.emplace_back(kind, json);
  }
  void SetPageScript(base::ReadOnlySharedMemoryRegion region,
                     uint32_t new_version) {
    script = region.bytes ? *region.bytes : "";
    version = new_version;
  }
  std::vector<std::pair<std::string, std::string>> calls;
  std::string script;
  uint32_t version = 0;
};
}

namespace mojo {
template <typename Interface>
class AssociatedRemote {
 public:
  Interface* operator->() { return target; }
  Interface* target = nullptr;
};
}

namespace blink {
class AssociatedInterfaceProvider {
 public:
  void GetInterface(
      mojo::AssociatedRemote<ardia::desktop_page::mojom::PageAgent>* remote) {
    remote->target = &agent;
  }
  ardia::desktop_page::mojom::PageAgent agent;
};
class AssociatedInterfaceRegistry {
 public:
  template <typename Interface>
  void AddInterface(std::function<void(
                        mojo::PendingAssociatedReceiver<Interface>)> binder) {
    bind = [binder] { binder({}); };
  }
  std::function<void()> bind;
};
}

namespace content {

struct ChildId {
  int value = 0;
  int GetUnsafeValue() const { return value; }
};
struct GlobalRenderFrameHostId {
  ChildId child_id;
  int frame_routing_id = 0;
};
class Page {
 public:
  bool primary = true;
  bool IsPrimary() const { return primary; }
};
class UserData {
 public:
  virtual ~UserData() = default;
};

class RenderFrameHost {
 public:
  RenderFrameHost(WebContents* tab, int process, int routing)
      : tab(tab), process(process), routing(routing) {}
  GlobalRenderFrameHostId GetGlobalId() const { return {{process}, routing}; }
  bool IsRenderFrameLive() const { return live; }
  bool IsActive() const { return active; }
  bool IsInPrimaryMainFrame() const { return !parent && page.primary; }
  Page& GetPage() { return page; }
  const GURL& GetLastCommittedURL() const { return url; }
  url::Origin GetLastCommittedOrigin() const { return url::Origin(origin); }
  RenderFrameHost* GetParent() { return parent; }
  RenderFrameHost* GetParentOrOuterDocument() { return parent; }
  const int* GetProcess() const { return &Process(process); }
  blink::AssociatedInterfaceProvider* GetRemoteAssociatedInterfaces() {
    return &interfaces;
  }
  void NotifyUserActivation(blink::mojom::UserActivationNotificationType) {
    ++activations;
  }
  void ForEachRenderFrameHost(
      const std::function<void(RenderFrameHost*)>& visit) {
    visit(this);
    for (RenderFrameHost* child : children) {
      child->ForEachRenderFrameHost(visit);
    }
  }
  void Commit(std::string new_url, std::string new_origin) {
    document_data.clear();
    ++document;
    activations = 0;
    interfaces.agent.calls.clear();
    url = GURL(std::move(new_url));
    origin = std::move(new_origin);
  }

  static int& Process(int id) {
    static std::map<int, int> processes;
    return processes[id];
  }

  WebContents* tab;
  int process;
  int routing;
  RenderFrameHost* parent = nullptr;
  std::vector<RenderFrameHost*> children;
  bool live = true;
  bool active = true;
  Page page;
  GURL url{"https://page.example/"};
  std::string origin = "https://page.example";
  uint64_t document = 1;
  int activations = 0;
  blink::AssociatedInterfaceProvider interfaces;
  std::map<const void*, std::unique_ptr<UserData>> document_data;
};

class WebContents {
 public:
  explicit WebContents(int process) : main(this, process, 1) {}
  ~WebContents() {
    main.document_data.clear();
    data.clear();
  }
  static WebContents* FromRenderFrameHost(RenderFrameHost* frame) {
    return frame ? frame->tab : nullptr;
  }
  RenderFrameHost* GetPrimaryMainFrame() { return &main; }

  RenderFrameHost main;
  std::map<const void*, std::unique_ptr<UserData>> data;
};

template <typename T>
class DocumentUserData : public UserData {
 public:
  static T* GetForCurrentDocument(RenderFrameHost* frame) {
    auto found = frame->document_data.find(&T::kUserDataKey);
    return found == frame->document_data.end()
               ? nullptr
               : static_cast<T*>(found->second.get());
  }
  static T* GetOrCreateForCurrentDocument(RenderFrameHost* frame) {
    if (!GetForCurrentDocument(frame)) {
      frame->document_data[&T::kUserDataKey].reset(new T(frame));
    }
    return GetForCurrentDocument(frame);
  }
  RenderFrameHost& render_frame_host() const { return *frame_; }

 protected:
  explicit DocumentUserData(RenderFrameHost* frame) : frame_(frame) {}

 private:
  RenderFrameHost* frame_;
};
#define DOCUMENT_USER_DATA_KEY_DECL() static const int kUserDataKey = 0
#define DOCUMENT_USER_DATA_KEY_IMPL(T) const int T::kUserDataKey

class NavigationHandle {
 public:
  RenderFrameHost* GetRenderFrameHost() { return frame; }
  bool IsSameDocument() const { return same_document; }
  RenderFrameHost* frame = nullptr;
  bool same_document = false;
};
class WebContentsObserver {
 public:
  explicit WebContentsObserver(WebContents*) {}
  virtual ~WebContentsObserver() = default;
  virtual void ReadyToCommitNavigation(NavigationHandle*) {}
};
template <typename T>
class WebContentsUserData : public UserData {
 public:
  static void CreateForWebContents(WebContents* tab) {
    if (!FromWebContents(tab)) {
      tab->data[&T::kUserDataKey].reset(new T(tab));
    }
  }
  static T* FromWebContents(WebContents* tab) {
    auto found = tab->data.find(&T::kUserDataKey);
    return found == tab->data.end() ? nullptr
                                    : static_cast<T*>(found->second.get());
  }
  WebContents& GetWebContents() { return tab_; }

 protected:
  explicit WebContentsUserData(WebContents& tab) : tab_(tab) {}

 private:
  WebContents& tab_;
};
#define WEB_CONTENTS_USER_DATA_KEY_DECL() static const int kUserDataKey = 0
#define WEB_CONTENTS_USER_DATA_KEY_IMPL(T) const int T::kUserDataKey

template <typename Interface>
class RenderFrameHostReceiverSet {
 public:
  RenderFrameHostReceiverSet(WebContents* tab, Interface* impl)
      : tab_(tab), impl_(impl) {}
  void Bind(RenderFrameHost* frame,
            mojo::PendingAssociatedReceiver<Interface>) {
    if (frame->tab == tab_) {
      Bound()[frame] = [this, frame](
                           const std::function<void(Interface*)>& message) {
        current_ = frame;
        message(impl_);
        current_ = nullptr;
      };
    }
  }
  RenderFrameHost& CurrentTargetFrame() { return *current_; }
  static std::map<
      RenderFrameHost*,
      std::function<void(const std::function<void(Interface*)>&)>>&
  Bound() {
    static std::map<
        RenderFrameHost*,
        std::function<void(const std::function<void(Interface*)>&)>>
        bound;
    return bound;
  }

 private:
  WebContents* tab_;
  Interface* impl_;
  RenderFrameHost* current_ = nullptr;
};

inline bool ArdiaIsCurrentDocument(RenderFrameHost* frame, uint64_t token) {
  return frame->document == token;
}

}

namespace ardia {
inline std::map<content::RenderFrameHost*, int32_t>& PageScriptIds() {
  static std::map<content::RenderFrameHost*, int32_t> ids;
  return ids;
}
inline void SetDocumentPageScriptId(content::RenderFrameHost* frame,
                                    int32_t id) {
  PageScriptIds()[frame] = id;
}
}

namespace ardia::desktop {
struct Heard {
  std::string key;
  std::string kind;
  std::string json;
  std::string frame;
  bool main = false;
  std::string origin;
};
class DesktopTabObserver {
 public:
  static std::map<content::WebContents*, DesktopTabObserver>& All() {
    static std::map<content::WebContents*, DesktopTabObserver> all;
    return all;
  }
  static DesktopTabObserver* FromWebContents(content::WebContents* tab) {
    auto found = All().find(tab);
    return found == All().end() ? nullptr : &found->second;
  }
  bool SendPageMessage(std::string_view kind,
                       std::string_view json,
                       std::string_view frame,
                       bool main,
                       std::string_view origin) {
    if (key.empty()) {
      return false;
    }
    heard.push_back({key, std::string(kind), std::string(json),
                     std::string(frame), main, std::string(origin)});
    return true;
  }
  void ResendNowPlaying() { ++now_playing_resends; }
  std::string key;
  std::vector<Heard> heard;
  int now_playing_resends = 0;
};
}

namespace ardia::desktop {
inline constexpr char kPipCaptionsMessage[] = "pipCaptions";
struct DesktopPipCaptions {
  struct Received {
    std::string frame;
    std::string json;
  };
  static inline std::vector<Received> received;
  static void Receive(content::WebContents*,
                      const std::string& frame,
                      const std::string& json) {
    received.push_back({frame, json});
  }
};
}

#endif
