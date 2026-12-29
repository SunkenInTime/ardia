#pragma once

#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <functional>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <span>
#include <sstream>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#define SESSIONS_EXPORT
#define FROM_HERE 0
#define FILE_PATH_LITERAL(text) text
#define BUILDFLAG(flag) flag
#define IS_POSIX 1
#define IS_FUCHSIA 0
#define IS_WIN 0
#define DCHECK_IS_ON() 1
#define CHECK(cond) ((cond) ? (void)0 : std::abort())
#define CHECK_EQ(a, b) CHECK((a) == (b))
#define CHECK_NE(a, b) CHECK((a) != (b))
#define DCHECK(cond) CHECK(cond)
#define DCHECK_NE(a, b) CHECK((a) != (b))
#define VLOG(level) fake::Quiet()
#define DVLOG(level) fake::Quiet()
#define LOG_IF(level, cond) fake::Quiet()

namespace fs = std::filesystem;

namespace fake {

struct Quiet {
  template <typename T>
  Quiet& operator<<(const T&) {
    return *this;
  }
};

inline constexpr int kStopped = 9;
inline int steps_left = -1;
inline bool power_cut = false;
inline std::set<std::string> failing;
inline std::set<std::string> held;
inline std::vector<std::pair<int64_t, std::function<void()>>> later;
inline std::map<fs::path, bool> written;

inline void End(int code) {
  if (power_cut) {
    for (const auto& [path, on_disk] : written) {
      if (!on_disk && fs::exists(path)) {
        fs::resize_file(path, 0);
      }
    }
  }
  std::cout.flush();
  _exit(code);
}

inline void Step() {
  if (steps_left >= 0 && steps_left-- == 0) {
    End(kStopped);
  }
}

inline bool Fails(const std::string& what) {
  return held.contains(what) || failing.erase(what) > 0;
}

}

template <typename T>
class scoped_refptr {
 public:
  scoped_refptr() = default;
  scoped_refptr(T* pointer) : pointer_(pointer) {}
  T* get() const { return pointer_; }
  T* operator->() const { return pointer_; }
  explicit operator bool() const { return pointer_; }

 private:
  T* pointer_ = nullptr;
};

namespace base {

template <typename T>
class span : public std::span<T> {
 public:
  using std::span<T>::span;
  span(std::span<T> other) : std::span<T>(other) {}
  span subspan(size_t from, size_t count = std::dynamic_extent) const {
    return span(std::span<T>::subspan(from, count));
  }
  span first(size_t count) const { return span(std::span<T>::first(count)); }
  void copy_prefix_from(std::span<const uint8_t> from) const {
    std::memmove(this->data(), from.data(), from.size());
  }
};
template <typename T>
span(std::vector<T>&) -> span<T>;
template <typename T>
span(const std::vector<T>&) -> span<const T>;

template <typename T>
span<uint8_t> byte_span_from_ref(T& value) {
  return span<uint8_t>(reinterpret_cast<uint8_t*>(&value), sizeof(value));
}

class FilePath {
 public:
  using StringType = std::string;
  using StringViewType = std::string_view;
  FilePath() = default;
  explicit FilePath(fs::path path) : path_(std::move(path)) {}
  FilePath Append(StringViewType name) const { return FilePath(path_ / name); }
  FilePath BaseName() const { return FilePath(path_.filename()); }
  const std::string& value() const { return path_.native(); }
  bool empty() const { return path_.empty(); }
  const fs::path& path() const { return path_; }
  auto operator<=>(const FilePath&) const = default;

 private:
  fs::path path_;
};
inline fake::Quiet& operator<<(fake::Quiet& out, const FilePath&) {
  return out;
}

inline bool CreateDirectory(const FilePath& path) {
  fs::create_directories(path.path());
  return true;
}
inline bool DeleteFile(const FilePath& path) {
  fake::Step();
  if (fake::Fails("delete")) {
    return false;
  }
  fs::remove(path.path());
  fake::written.erase(path.path());
  return true;
}

class File {
 public:
  enum Flags {
    FLAG_OPEN = 1,
    FLAG_READ = 2,
    FLAG_WRITE = 4,
    FLAG_CREATE_ALWAYS = 8,
    FLAG_WIN_EXCLUSIVE_WRITE = 16,
    FLAG_WIN_EXCLUSIVE_READ = 32
  };
  File(const FilePath& path, int flags) : path_(path.path()) {
    if (flags & FLAG_CREATE_ALWAYS) {
      fake::Step();
      if (!fake::Fails("create")) {
        file_ = open(path_.c_str(), O_CREAT | O_TRUNC | O_WRONLY, 0600);
        fake::written[path_] = false;
      }
    } else {
      file_ = open(path_.c_str(), O_RDONLY);
    }
  }
  ~File() {
    if (IsValid()) {
      close(file_);
    }
  }
  bool IsValid() const { return file_ >= 0; }
  bool Flush() {
    fake::Step();
    if (fake::Fails("flush")) {
      return false;
    }
    fake::written[path_] = true;
    return true;
  }
  int64_t GetLength() const { return fs::file_size(path_); }
  bool WriteAtCurrentPosAndCheck(std::span<const uint8_t> bytes) {
    fake::Step();
    if (fake::Fails("write")) {
      return false;
    }
    fake::written[path_] = false;
    return write(file_, bytes.data(), bytes.size()) == static_cast<ssize_t>(bytes.size());
  }
  std::optional<size_t> ReadAtCurrentPos(std::span<uint8_t> into) {
    const ssize_t count = read(file_, into.data(), into.size());
    return count < 0 ? std::nullopt : std::optional<size_t>(count);
  }
  static int GetLastFileError() { return errno; }
  static std::string ErrorToString(int) { return {}; }

 private:
  fs::path path_;
  int file_ = -1;
};

class FileEnumerator {
 public:
  enum Type { FILES = 1 };
  FileEnumerator(const FilePath& folder, bool, int, const std::string& pattern) {
    const std::string start = pattern.substr(0, pattern.find('*'));
    if (!fs::exists(folder.path())) {
      return;
    }
    for (const auto& entry : fs::directory_iterator(folder.path())) {
      if (entry.path().filename().string().starts_with(start)) {
        found_.push_back(FilePath(entry.path()));
      }
    }
  }
  FilePath Next() {
    if (found_.empty()) {
      return {};
    }
    FilePath next = found_.back();
    found_.pop_back();
    return next;
  }

 private:
  std::vector<FilePath> found_;
};

struct TimeDelta {
  int64_t us = 0;
  int64_t InMicroseconds() const { return us; }
};
inline TimeDelta Microseconds(int64_t us) {
  return {us};
}
inline TimeDelta Seconds(int64_t seconds) {
  return {seconds * 1000000};
}
inline TimeDelta operator*(TimeDelta delta, int64_t times) {
  return {delta.us * times};
}
struct Time {
  int64_t us = 0;
  static Time FromDeltaSinceWindowsEpoch(TimeDelta delta) { return {delta.us}; }
  TimeDelta ToDeltaSinceWindowsEpoch() const { return {us}; }
  Time operator+(TimeDelta delta) const { return {us + delta.us}; }
  auto operator<=>(const Time&) const = default;
};
struct TimeTicks {
  static TimeTicks Now() { return {}; }
  TimeDelta operator-(const TimeTicks&) const { return {}; }
};
class Clock {
 public:
  Time Now() const {
    return {std::chrono::duration_cast<std::chrono::microseconds>(
                std::chrono::system_clock::now().time_since_epoch())
                .count()};
  }
};
class DefaultClock {
 public:
  static Clock* GetInstance() {
    static Clock clock;
    return &clock;
  }
};

template <typename E>
struct unexpected {
  explicit unexpected(E error) : error(error) {}
  E error;
};
template <typename T, typename E>
class expected {
 public:
  expected(T value) : value_(std::move(value)), error_{} {}
  expected(unexpected<E> error) : error_(error.error) {}
  explicit operator bool() const { return value_.has_value(); }
  const T* operator->() const { return &*value_; }
  E error() const { return error_; }

 private:
  std::optional<T> value_;
  E error_;
};

using OnceClosure = std::function<void()>;

template <typename T>
class WeakPtrFactory {
 public:
  explicit WeakPtrFactory(T* owner) : owner_(owner) {}
  T* GetWeakPtr() { return owner_; }
  void InvalidateWeakPtrs() { fake::later.clear(); }

 private:
  T* owner_;
};
template <typename T>
OnceClosure BindOnce(void (T::*method)(), T* owner) {
  return [=] { (owner->*method)(); };
}

inline std::string NumberToString(int64_t number) {
  return std::to_string(number);
}
inline bool StringToInt64(const std::string& text, int64_t* number) {
  char* end = nullptr;
  *number = std::strtoll(text.c_str(), &end, 10);
  return !text.empty() && *end == 0;
}
enum WhitespaceHandling { KEEP_WHITESPACE };
enum SplitResult { SPLIT_WANT_NONEMPTY };
inline std::vector<std::string> SplitString(const std::string& text, std::string_view at, WhitespaceHandling, SplitResult) {
  std::vector<std::string> parts;
  std::stringstream in(text);
  for (std::string part; std::getline(in, part, at[0]);) {
    if (!part.empty()) {
      parts.push_back(part);
    }
  }
  return parts;
}
template <typename T>
std::string JoinString(const std::vector<T>& parts, std::string_view with) {
  std::string joined;
  for (const auto& part : parts) {
    joined += (joined.empty() ? "" : std::string(with)) + std::string(part);
  }
  return joined;
}
inline std::string JoinString(std::initializer_list<std::string> parts, std::string_view with) {
  return JoinString(std::vector<std::string>(parts), with);
}
template <typename T>
void UmaHistogramEnumeration(const std::string&, T) {}
inline void UmaHistogramTimes(const std::string&, TimeDelta) {}
inline void UmaHistogramCounts10M(const std::string&, int64_t) {}
inline void UmaHistogramCounts100(const std::string&, int) {}

class SequencedTaskRunner {
 public:
  void PostTask(int, OnceClosure task) { task(); }
  void PostDelayedTask(int, OnceClosure task, TimeDelta delay) {
    fake::later.emplace_back(delay.us / 1000000, std::move(task));
  }
};
class SingleThreadTaskRunner {
 public:
  static scoped_refptr<SequencedTaskRunner> GetCurrentDefault() {
    return new SequencedTaskRunner;
  }
};
template <typename T>
class RefCountedDeleteOnSequence {
 public:
  explicit RefCountedDeleteOnSequence(scoped_refptr<SequencedTaskRunner>) {}
  SequencedTaskRunner* owning_task_runner() {
    static SequencedTaskRunner runner;
    return &runner;
  }
};
template <typename T>
struct DeleteHelper {
  static void Delete(T* object) { delete object; }
};

}

template <typename T>
using raw_ptr = T*;

namespace os_crypt_async {
class Encryptor {
 public:
  bool IsDecryptionAvailable() const { return true; }
  bool IsEncryptionAvailable() const { return true; }
};
}

namespace sessions {

inline constexpr base::FilePath::StringViewType kSessionsDirectory = "Sessions";
inline constexpr base::FilePath::StringViewType kEncryptedSessionsDirectory = "Encrypted Sessions";
inline const std::string kAppSessionFileNamePrefix = "Apps";
inline const std::string kTabSessionFileNamePrefix = "Tabs";
inline const std::string kSessionFileNamePrefix = "Session";
inline constexpr std::string_view kTimestampSeparator = "_";

class CommandStorageManager {
 public:
  enum class SessionType { kAppRestore, kSessionRestore, kTabRestore };
};

enum class CommandStorageReadStatus {
  kUnknown, kSuccess, kNoFile, kFileInvalid, kFileEmpty, kInvalidHeader, kInvalidCommand, kUnsupportedVersion, kDecryptionUnavailable
};
inline bool IsCommandStorageReadError(CommandStorageReadStatus status) {
  return status != CommandStorageReadStatus::kSuccess && status != CommandStorageReadStatus::kNoFile;
}

class SessionCommand {
 public:
  using id_type = uint8_t;
  using size_type = uint16_t;
  SessionCommand(id_type id, size_type size) : id_(id), text_(size, ' ') {}
  SessionCommand(id_type id, std::string text) : id_(id), text_(std::move(text)) {}
  id_type id() const { return id_; }
  const std::string& text() const { return text_; }
  std::vector<uint8_t> Serialize(os_crypt_async::Encryptor* encryptor) const {
    std::vector<uint8_t> bytes{static_cast<uint8_t>(text_.size() + 1), 0, id_};
    for (const char one : text_) {
      bytes.push_back(encryptor ? one ^ 0x55 : one);
    }
    return bytes;
  }
  static std::optional<size_t> GetSerializedSize(std::span<const uint8_t> data, bool) {
    return data.size() < 2 ? std::nullopt : std::optional<size_t>(2 + data[0]);
  }
  static std::unique_ptr<SessionCommand> Deserialize(std::span<const uint8_t> data, os_crypt_async::Encryptor* encryptor) {
    std::string text(data.begin() + 3, data.end());
    for (char& one : text) {
      one = encryptor ? one ^ 0x55 : one;
    }
    return std::make_unique<SessionCommand>(data[2], text);
  }

 private:
  id_type id_;
  std::string text_;
};

}
