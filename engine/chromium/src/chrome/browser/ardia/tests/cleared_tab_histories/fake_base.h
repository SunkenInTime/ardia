#pragma once

#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <deque>
#include <functional>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <type_traits>
#include <utility>
#include <vector>

#define FROM_HERE 0

namespace base {

struct FilePath {
  using StringType = std::string;
  std::string path;
  FilePath AppendASCII(const std::string& name) const { return {path + "/" + name}; }
  FilePath AddExtensionASCII(const std::string& extension) const { return {path + "." + extension}; }
  FilePath DirName() const { return {path.substr(0, path.rfind('/'))}; }
  bool empty() const { return path.empty(); }
  auto operator<=>(const FilePath&) const = default;
};

struct Disk {
  std::map<std::string, std::string> files;
  std::set<std::string> stuck;
  std::set<std::string> locked;
  std::set<std::string> stuck_once_written;
  std::optional<int> writes_left;
  bool profile_exists = true;
  bool profile_goes_after_a_look = false;
};
inline Disk g_disk;

inline bool Held(const std::string& path) {
  return g_disk.stuck.contains(path) || g_disk.locked.contains(path);
}
inline bool CreateDirectory(const FilePath&) {
  g_disk.profile_exists = true;
  return true;
}
inline bool WriteFile(const FilePath& path, const std::string& data) {
  if (!g_disk.profile_exists) {
    return false;
  }
  if (g_disk.writes_left && (*g_disk.writes_left)-- <= 0) {
    g_disk.files[path.path] = data.substr(0, data.size() - 1);
    return false;
  }
  g_disk.files[path.path] = data;
  return true;
}
inline bool DeleteFile(const FilePath& path) {
  if (!g_disk.files.contains(path.path)) {
    return true;
  }
  return !Held(path.path) && g_disk.files.erase(path.path);
}
inline bool ReplaceFile(const FilePath& from, const FilePath& to, void*) {
  if (Held(to.path)) {
    return false;
  }
  g_disk.files[to.path] = g_disk.files[from.path];
  g_disk.files.erase(from.path);
  if (g_disk.stuck_once_written.erase(to.path)) {
    g_disk.stuck.insert(to.path);
  }
  return true;
}
inline bool ReadFileToString(const FilePath& path, std::string* data) {
  auto found = g_disk.files.find(path.path);
  if (found == g_disk.files.end() || g_disk.locked.contains(path.path)) {
    return false;
  }
  *data = found->second;
  return true;
}
inline bool ReadFileToStringWithMaxSize(const FilePath& path, std::string* data, size_t) {
  return ReadFileToString(path, data);
}
inline std::vector<FilePath> FilesIn(const FilePath& dir) {
  std::vector<FilePath> found;
  for (const auto& [path, data] : g_disk.files) {
    if (path.starts_with(dir.path + "/")) {
      found.push_back({path});
    }
  }
  return found;
}
enum TrimPositions { TRIM_ALL };
inline std::string TrimWhitespaceASCII(const std::string& text, TrimPositions) {
  const size_t first = text.find_first_not_of(" \n");
  return first == std::string::npos ? "" : text.substr(first, text.find_last_not_of(" \n") - first + 1);
}

inline uint64_t g_random = 0;
inline uint64_t RandUint64() {
  return ++g_random;
}
inline std::string NumberToString(uint64_t number) {
  return "g" + std::to_string(number);
}

class File {
 public:
  enum Error { FILE_OK, FILE_ERROR_NOT_FOUND, FILE_ERROR_ACCESS_DENIED };
  enum Flags { FLAG_OPEN = 1, FLAG_READ = 2 };
  File(const FilePath& path, int) {
    const bool profile = path.path.find('/') == std::string::npos;
    if (g_disk.locked.contains(path.path)) {
      error_ = FILE_ERROR_ACCESS_DENIED;
    } else if (profile ? !g_disk.profile_exists : !g_disk.files.contains(path.path)) {
      error_ = FILE_ERROR_NOT_FOUND;
    }
    if (profile && std::exchange(g_disk.profile_goes_after_a_look, false)) {
      g_disk = {};
      g_disk.profile_exists = false;
    }
  }
  Error error_details() const { return error_; }

 private:
  Error error_ = FILE_OK;
};
class FileEnumerator {
 public:
  enum FileType { FILES };
  enum class FolderSearchPolicy { MATCH_ONLY };
  enum class ErrorPolicy { STOP_ENUMERATION };
  FileEnumerator(const FilePath& dir, bool, int, const std::string&, FolderSearchPolicy, ErrorPolicy) : files_(FilesIn(dir)) {}
  FilePath Next() { return at_ < files_.size() ? files_[at_++] : FilePath(); }
  File::Error GetError() const { return files_.empty() ? File::FILE_ERROR_NOT_FOUND : File::FILE_OK; }

 private:
  std::vector<FilePath> files_;
  size_t at_ = 0;
};

struct DictValue {
  std::string generation;
  const std::string* FindString(const std::string& key) const { return key == "generation" ? &generation : nullptr; }
};
constexpr int JSON_PARSE_RFC = 0;
struct JSONReader {
  static std::optional<DictValue> ReadDict(const std::string& data, int) {
    const size_t end = data.find('|');
    return end == std::string::npos ? std::nullopt : std::optional<DictValue>({data.substr(0, end)});
  }
};

inline std::vector<std::function<void()>> g_forget_statics;
template <typename T>
class NoDestructor {
 public:
  NoDestructor() {
    g_forget_statics.push_back([this] { value_ = T(); });
  }
  explicit NoDestructor(T value) : value_(std::move(value)) {}
  T& operator*() { return value_; }

 private:
  T value_;
};

struct TimeDelta {
  int minutes = 0;
  bool is_positive() const { return minutes > 0; }
};
inline TimeDelta operator*(int times, TimeDelta delta) {
  return {times * delta.minutes};
}
inline TimeDelta Minutes(int minutes) {
  return {minutes};
}

template <typename F, typename... Bound>
auto BindOnce(F function, Bound... bound) {
  return [function, ... bound = std::move(bound)](auto... args) mutable { return function(std::move(bound)..., args...); };
}

inline auto DoNothing() {
  return [] {};
}

template <typename Signature>
class OnceCallback;
template <typename Argument>
class OnceCallback<void(Argument)> {
 public:
  template <typename F>
    requires(!std::is_same_v<std::decay_t<F>, OnceCallback>)
  OnceCallback(F f) : held_(std::move(f)) {}
  void Run(Argument argument) && { held_(std::move(argument)); }
  void operator()(Argument argument) { held_(std::move(argument)); }

 private:
  std::function<void(Argument)> held_;
};

struct SequencedTaskRunner {
  static SequencedTaskRunner* GetCurrentDefault() {
    static SequencedTaskRunner runner;
    return &runner;
  }
  template <typename Task, typename Reply>
  void PostTaskAndReplyWithResult(int, Task task, Reply reply) {
    tasks.push_back([this, task, reply]() mutable { replies.push_back([reply, result = task()]() mutable { reply(result); }); });
  }
  template <typename Task, typename Reply>
  void PostTaskAndReply(int, Task task, Reply reply) {
    tasks.push_back([this, task, reply]() mutable {
      task();
      replies.push_back(reply);
    });
  }
  template <typename Task>
  void PostDelayedTask(int, Task task, TimeDelta wait) {
    delayed.push_back({wait.minutes, std::move(task)});
  }
  std::deque<std::function<void()>> tasks;
  std::deque<std::function<void()>> replies;
  std::vector<std::pair<int, std::function<void()>>> delayed;
};

struct MayBlock {};
enum class TaskPriority { USER_VISIBLE };
enum class TaskShutdownBehavior { BLOCK_SHUTDOWN };
struct TaskTraits {
  TaskTraits(MayBlock, TaskPriority, TaskShutdownBehavior) {}
};
struct ThreadPool {
  static SequencedTaskRunner* CreateSequencedTaskRunner(TaskTraits) { return SequencedTaskRunner::GetCurrentDefault(); }
};

}

template <typename T>
using scoped_refptr = T*;
