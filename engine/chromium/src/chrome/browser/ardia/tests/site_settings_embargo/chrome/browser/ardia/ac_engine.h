#pragma once
#include <cstddef>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include "base/values.h"
#include "chrome/browser/profiles/profile.h"
namespace ardia {
struct Sensitive {
  size_t max_bytes;
};
enum class OffTheRecord { kAllow };
struct Outcome {
  int replies = 0;
  bool ok = false;
  std::string error;
  base::DictValue result;
};
class Reply {
 public:
  explicit Reply(Outcome* outcome) : outcome_(outcome) {}
  Reply(Reply&& other) : outcome_(std::exchange(other.outcome_, nullptr)) {}
  Reply& operator=(Reply&& other) {
    outcome_ = std::exchange(other.outcome_, nullptr);
    return *this;
  }
  ~Reply() {
    if (outcome_) Error("no reply");
  }
  void Send(base::DictValue result) {
    if (!outcome_) return;
    ++outcome_->replies;
    outcome_->ok = true;
    outcome_->result = std::move(result);
    outcome_ = nullptr;
  }
  void Ok() { Send(base::DictValue()); }
  void Error(std::string_view message) {
    if (!outcome_) return;
    ++outcome_->replies;
    outcome_->ok = false;
    outcome_->error = std::string(message);
    outcome_ = nullptr;
  }

 private:
  Outcome* outcome_;
};
class Call {
 public:
  Call(Profile* profile, base::DictValue args, Outcome* outcome)
      : profile_(profile), args_(std::move(args)), reply_(outcome) {}
  Profile* profile() const { return profile_; }
  const base::DictValue& args() const { return args_; }
  std::string String(std::string_view key) const {
    const std::string* value = args_.FindString(key);
    return value ? *value : std::string();
  }
  bool Bool(std::string_view key, bool fallback = false) const { return args_.FindBool(key).value_or(fallback); }
  double Double(std::string_view key, double fallback = 0) const { return args_.FindDouble(key).value_or(fallback); }
  bool off_the_record() const { return Bool("offTheRecord"); }
  Reply TakeReply() { return std::move(reply_); }

 private:
  Profile* profile_;
  base::DictValue args_;
  Reply reply_;
};
class ProfileState : public base::SupportsUserData::Data {
 public:
  explicit ProfileState(Profile* profile) : profile_(profile) {}
  Profile* profile() const { return profile_; }
  virtual void Release() {}

 private:
  Profile* profile_;
};
void Emit(const char* name, Profile* profile, base::DictValue payload);
template <typename... Given>
constexpr int Options(const Given&...) {
  return 0;
}
template <typename T>
const void* StateKey() {
  static const int kKey = 0;
  return &kKey;
}
template <typename T>
T* ExistingStateFor(Profile* profile) {
  return static_cast<T*>(profile->GetUserData(StateKey<T>()));
}
template <typename T>
T& StateFor(Profile* profile) {
  T* state = ExistingStateFor<T>(profile);
  if (!state) {
    auto owned = std::make_unique<T>(profile);
    state = owned.get();
    profile->SetUserData(StateKey<T>(), std::move(owned));
  }
  return *state;
}
}
#define AC_PROFILE_CALL(name, ...)                            \
  [[maybe_unused]] static const int name##_options = ardia::Options(__VA_ARGS__); \
  void name(ardia::Call& call)
#define AC_ARGS_CALL(name) void name(ardia::Call& call)
