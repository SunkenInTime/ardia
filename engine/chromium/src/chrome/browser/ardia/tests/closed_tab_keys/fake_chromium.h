#pragma once

#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <functional>
#include <list>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <span>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <variant>
#include <vector>

namespace base {

using std::span;

template <typename T>
class flat_set {
 public:
  flat_set() = default;
  explicit flat_set(std::vector<T> items) : items_(items.begin(), items.end()) {}
  bool contains(const T& item) const { return items_.contains(item); }
  auto begin() const { return items_.begin(); }
  auto end() const { return items_.end(); }

 private:
  std::set<T> items_;
};

template <typename Signature>
class OnceCallback;
template <typename Result, typename... Args>
class OnceCallback<Result(Args...)> {
 public:
  OnceCallback() = default;
  template <typename F>
    requires(!std::is_same_v<std::decay_t<F>, OnceCallback>)
  OnceCallback(F f) : held_(std::make_unique<Held<F>>(std::move(f))) {}
  Result Run(Args... args) && {
    auto held = std::move(held_);
    return held->Run(std::move(args)...);
  }

 private:
  struct Base {
    virtual ~Base() = default;
    virtual Result Run(Args... args) = 0;
  };
  template <typename F>
  struct Held : Base {
    explicit Held(F f) : f(std::move(f)) {}
    Result Run(Args... args) override { return f(std::move(args)...); }
    F f;
  };
  std::unique_ptr<Base> held_;
};
using OnceClosure = OnceCallback<void()>;

template <typename F, typename... Bound>
auto BindOnce(F function, Bound... bound) {
  return [function, ... bound = std::move(bound)](auto... args) mutable { return function(std::move(bound)..., std::move(args)...); };
}
template <typename F, typename Bound>
auto BindRepeating(F function, std::reference_wrapper<Bound> bound) {
  return [function, bound](const auto& argument) { return function(bound.get(), argument); };
}

template <typename T>
class WeakPtr {
 public:
  WeakPtr() = default;
  explicit WeakPtr(std::weak_ptr<T> target) : target_(std::move(target)) {}
  T* get() const { return target_.lock().get(); }
  explicit operator bool() const { return get(); }

 private:
  std::weak_ptr<T> target_;
};

template <typename Source, typename Observer>
class ScopedObservation {
 public:
  explicit ScopedObservation(Observer* observer) : observer_(observer) {}
  ~ScopedObservation() { Reset(); }
  void Observe(Source* source) {
    source_ = source;
    source_->AddObserver(observer_);
  }
  void Reset() {
    if (source_) {
      std::exchange(source_, nullptr)->RemoveObserver(observer_);
    }
  }

 private:
  Observer* observer_;
  Source* source_ = nullptr;
};

class Value;
using ListValue = std::vector<Value>;
class Value {
 public:
  Value() = default;
  Value(int number) : held_(number) {}
  Value(std::string text) : held_(std::move(text)) {}
  Value(const char* text) : held_(std::string(text)) {}
  bool is_string() const { return std::holds_alternative<std::string>(held_); }
  const std::string& GetString() const { return std::get<std::string>(held_); }
  int GetInt() const { return std::get<int>(held_); }

 private:
  std::variant<std::monostate, int, std::string> held_;
};
class DictValue {
 public:
  DictValue() = default;
  DictValue(DictValue&&) = default;
  DictValue& operator=(DictValue&&) = default;
  template <typename T>
  DictValue& Set(std::string_view key, T value) & {
    values_[std::string(key)] = Value(std::move(value));
    return *this;
  }
  template <typename T>
  DictValue&& Set(std::string_view key, T value) && {
    values_[std::string(key)] = Value(std::move(value));
    return std::move(*this);
  }
  std::optional<int> FindInt(const std::string& key) const {
    auto found = values_.find(key);
    return found == values_.end() ? std::nullopt : std::optional<int>(found->second.GetInt());
  }
  const ListValue* FindList(const std::string& key) const {
    auto found = lists.find(key);
    return found == lists.end() ? nullptr : &found->second;
  }
  std::map<std::string, ListValue> lists;

 private:
  std::map<std::string, Value> values_;
};

}

class SessionID {
 public:
  using id_type = int32_t;
  static SessionID FromSerializedValue(id_type value) { return SessionID(value); }
  explicit SessionID(id_type value) : value_(value) {}
  id_type id() const { return value_; }
  bool operator==(const SessionID&) const = default;

 private:
  id_type value_;
};

namespace content {
class WebContents;
}

namespace sessions {

class SerializedNavigationEntry {
 public:
  explicit SerializedNavigationEntry(std::string url, std::string key = {}) : url_(std::move(url)) {
    if (!key.empty()) {
      info_["ac_tab"] = std::move(key);
    }
  }
  const std::string& url() const { return url_; }
  const std::map<std::string, std::string>& extended_info_map() const { return info_; }

 private:
  std::string url_;
  std::map<std::string, std::string> info_;
};

namespace tab_restore {
enum class Type { TAB, WINDOW, GROUP, SPLIT };
struct Entry {
  explicit Entry(Type type) : id(++next), type(type) {}
  virtual ~Entry() = default;
  static inline int next = 0;
  SessionID id;
  Type type;
};
struct Tab : Entry {
  Tab() : Entry(Type::TAB) {}
  int normalized_navigation_index() const { return current_navigation_index; }
  std::vector<SerializedNavigationEntry> navigations;
  int current_navigation_index = 0;
  int64_t timestamp = 0;
};
template <Type kType>
struct Holder : Entry {
  Holder() : Entry(kType) {}
  std::vector<std::unique_ptr<Tab>> tabs;
};
struct Window : Holder<Type::WINDOW> {};
struct Group : Holder<Type::GROUP> {};
struct Split : Holder<Type::SPLIT> {};
}

class TabRestoreService;
class TabRestoreServiceObserver {
 public:
  virtual ~TabRestoreServiceObserver() = default;
  virtual void TabRestoreServiceLoaded(TabRestoreService* service) = 0;
  virtual void TabRestoreServiceDestroyed(TabRestoreService* service) = 0;
};

class TabRestoreService {
 public:
  using Entries = std::list<std::unique_ptr<tab_restore::Entry>>;
  using DeletionPredicate = std::function<bool(const SerializedNavigationEntry&)>;
  const Entries& entries() const { return entries_; }
  bool IsLoaded() const { return loaded; }
  void LoadTabsFromLastSession() { steps.push_back("load"); }
  void FinishLoading() {
    loaded = true;
    entries_.splice(entries_.end(), last_session);
    for (auto* observer : std::vector(observers_.begin(), observers_.end())) {
      observer->TabRestoreServiceLoaded(this);
    }
  }
  void AddObserver(TabRestoreServiceObserver* observer) { observers_.insert(observer); }
  void RemoveObserver(TabRestoreServiceObserver* observer) { observers_.erase(observer); }
  size_t observers() const { return observers_.size(); }
  void RemoveEntryById(SessionID id) {
    std::erase_if(entries_, [&](const auto& entry) { return entry->id == id; });
  }
  void DeleteNavigationEntries(const DeletionPredicate& predicate) {
    assert(loaded);
    steps.push_back("rewrite");
    std::erase_if(entries_, [&](const auto& entry) {
      if (entry->type == tab_restore::Type::TAB) {
        return DeleteFromTab(predicate, static_cast<tab_restore::Tab*>(entry.get()));
      }
      auto& tabs = TabsOf(entry.get());
      std::erase_if(tabs, [&](const auto& tab) { return DeleteFromTab(predicate, tab.get()); });
      return tabs.empty();
    });
  }
  void DeleteLastSession() { steps.push_back("delete last session"); }

  static std::vector<std::unique_ptr<tab_restore::Tab>>& TabsOf(tab_restore::Entry* entry) {
    switch (entry->type) {
      case tab_restore::Type::WINDOW:
        return static_cast<tab_restore::Window*>(entry)->tabs;
      case tab_restore::Type::GROUP:
        return static_cast<tab_restore::Group*>(entry)->tabs;
      default:
        return static_cast<tab_restore::Split*>(entry)->tabs;
    }
  }

  Entries entries_;
  Entries last_session;
  bool loaded = true;
  std::vector<std::string> steps;

 private:
  static bool DeleteFromTab(const DeletionPredicate& predicate, tab_restore::Tab* tab) {
    std::vector<SerializedNavigationEntry> kept;
    int deleted = 0;
    for (size_t i = 0; i < tab->navigations.size(); ++i) {
      const bool current = static_cast<int>(i) == tab->current_navigation_index;
      if (predicate(tab->navigations[i])) {
        if (current) {
          return true;
        }
        ++deleted;
      } else {
        if (current) {
          tab->current_navigation_index -= deleted;
        }
        kept.push_back(std::move(tab->navigations[i]));
      }
    }
    tab->navigations = std::move(kept);
    return tab->navigations.empty();
  }
  std::set<TabRestoreServiceObserver*> observers_;
};

}

class Profile {
 public:
  bool IsOffTheRecord() const { return off_the_record; }
  base::WeakPtr<Profile> GetWeakPtr() { return base::WeakPtr<Profile>(self); }
  std::shared_ptr<Profile> self;
  bool off_the_record = false;
  sessions::TabRestoreService* service = nullptr;
};
class TabRestoreServiceFactory {
 public:
  static sessions::TabRestoreService* GetForProfile(Profile* profile) { return profile->service; }
};

namespace ardia {

struct Outcome {
  int replies = 0;
  std::string error;
  base::DictValue result;
};
class Reply {
 public:
  explicit Reply(Outcome* outcome) : outcome_(outcome) {}
  Reply(Reply&& other) : outcome_(std::exchange(other.outcome_, nullptr)) {}
  ~Reply() {
    if (outcome_) {
      Error("no reply");
    }
  }
  void Send(base::DictValue result) {
    outcome_->result = std::move(result);
    Answer();
  }
  void Error(std::string_view message) {
    outcome_->error = message;
    Answer();
  }

 private:
  void Answer() { ++std::exchange(outcome_, nullptr)->replies; }
  Outcome* outcome_;
};
class Call {
 public:
  Call(Profile* profile, base::DictValue args, Outcome* outcome) : profile_(profile), args_(std::move(args)), reply_(outcome) {}
  Profile* profile() const { return profile_; }
  const base::DictValue& args() const { return args_; }
  std::string String(std::string_view) const { return text; }
  bool Bool(std::string_view) const { return false; }
  double Double(std::string_view, double fallback) const { return fallback; }
  Reply TakeReply() { return std::move(reply_); }
  std::string text;

 private:
  Profile* profile_;
  base::DictValue args_;
  Reply reply_;
};

namespace tab_restore_internal {
inline constexpr char kTabKey[] = "ac_tab";
std::string PackNavigations(int selected, base::span<const sessions::SerializedNavigationEntry> navigations);
void ForgetTabHistories(Profile* profile, const base::flat_set<std::string>& keys, base::OnceCallback<void(bool)> then);
}

}

#define AC_PROFILE_CALL(name) void name(ardia::Call& call)
AC_PROFILE_CALL(ac_tab_restore_take);
AC_PROFILE_CALL(ac_tab_restore_forget);
AC_PROFILE_CALL(ac_tab_restore_forget_keys);
