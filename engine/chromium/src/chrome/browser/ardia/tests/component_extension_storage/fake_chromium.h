#pragma once

#include <cassert>
#include <cstdio>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace base {

template <typename Signature>
class OnceCallback;

template <typename... Args>
class OnceCallback<void(Args...)> {
 public:
  OnceCallback() = default;
  template <typename F>
  OnceCallback(F f) : held_(std::make_unique<Holder<F>>(std::move(f))) {}
  void Run(Args... args) && {
    auto held = std::move(held_);
    held->Run(std::move(args)...);
  }

 private:
  struct Base {
    virtual ~Base() = default;
    virtual void Run(Args... args) = 0;
  };
  template <typename F>
  struct Holder : Base {
    explicit Holder(F f) : f(std::move(f)) {}
    void Run(Args... args) override { f(std::move(args)...); }
    F f;
  };
  std::unique_ptr<Base> held_;
};

template <typename... Args, typename... Bound>
auto BindOnce(void (*function)(Args...), Bound... bound) {
  return [function, ... bound = std::move(bound)](auto... rest) mutable {
    function(std::move(bound)..., std::move(rest)...);
  };
}

template <typename T>
using scoped_refptr_for = std::shared_ptr<const T>;
template <typename T>
scoped_refptr_for<T> WrapRefCounted(const T* held) {
  return scoped_refptr_for<T>(held, [](const T*) {});
}

class Value {
 public:
  Value() = default;
  explicit Value(std::string text) : text(std::move(text)) {}
  std::string text = "null";
};

class DictValue {
 public:
  DictValue&& Set(std::string_view key, Value value) && {
    values[std::string(key)] = std::move(value);
    return std::move(*this);
  }
  std::optional<Value> Extract(std::string_view key) {
    auto found = values.find(std::string(key));
    if (found == values.end()) return std::nullopt;
    Value value = std::move(found->second);
    values.erase(found);
    return value;
  }
  std::map<std::string, Value> values;
};

}

namespace extensions {

enum class Location { kInternal, kComponent };

struct Manifest {
  static bool IsComponentLocation(Location location) { return location == Location::kComponent; }
};

struct Extension {
  Location location() const { return from; }
  Location from = Location::kComponent;
};

struct ExtensionSet {
  const Extension* GetByID(const std::string& id) const {
    auto found = by_id.find(id);
    return found == by_id.end() ? nullptr : &found->second;
  }
  std::map<std::string, Extension> by_id;
};

enum class StorageAreaNamespace { kLocal, kSync };

class StorageFrontend;

}

struct Profile {
  extensions::ExtensionSet enabled;
  extensions::StorageFrontend* storage = nullptr;
};

namespace extensions {

struct ExtensionRegistry {
  static ExtensionRegistry* Get(Profile* profile) {
    static ExtensionRegistry registry;
    registry.profile = profile;
    return &registry;
  }
  const ExtensionSet& enabled_extensions() const { return profile->enabled; }
  Profile* profile = nullptr;
};

class StorageFrontend {
 public:
  struct ResultStatus {
    bool success = true;
  };
  struct GetResult {
    ResultStatus status;
    std::optional<base::DictValue> data;
  };
  static StorageFrontend* Get(Profile* profile) { return profile->storage; }
  void GetValues(base::scoped_refptr_for<Extension> extension,
                 StorageAreaNamespace area,
                 std::optional<std::vector<std::string>> keys,
                 base::OnceCallback<void(GetResult)> callback) {
    assert(extension && area == StorageAreaNamespace::kLocal);
    asked = *keys;
    waiting = std::move(callback);
  }
  std::vector<std::string> asked;
  std::optional<base::OnceCallback<void(GetResult)>> waiting;
};

}

namespace ardia {

using Answers = std::deque<std::string>;

class Reply {
 public:
  explicit Reply(Answers* answers) : answers_(answers) {}
  Reply(Reply&& other) : answers_(other.answers_), waiting_(std::exchange(other.waiting_, false)) {}
  ~Reply() {
    if (waiting_) Error("no reply");
  }
  void Send(base::DictValue result) {
    assert(waiting_ && result.values.size() == 1);
    waiting_ = false;
    answers_->push_back(result.values.begin()->first + "=" + result.values.begin()->second.text);
  }
  void Error(std::string_view message) {
    waiting_ = false;
    answers_->push_back("error=" + std::string(message));
  }

 private:
  Answers* answers_;
  bool waiting_ = true;
};

class Call {
 public:
  Call(Profile* profile, Answers* answers, std::string id) : profile_(profile), reply_(answers), id_(std::move(id)) {}
  Profile* profile() const { return profile_; }
  std::string String(std::string_view key) const { return key == "id" ? id_ : key == "key" ? "netWhitelist" : ""; }
  Reply TakeReply() { return std::move(reply_); }

 private:
  Profile* profile_;
  Reply reply_;
  std::string id_;
};

}

#define AC_PROFILE_CALL(name) void name(ardia::Call& call)
