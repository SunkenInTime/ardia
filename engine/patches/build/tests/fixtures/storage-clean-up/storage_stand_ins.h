#pragma once

#include <array>
#include <cstdint>
#include <cstdlib>
#include <deque>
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
#include <type_traits>
#include <unordered_set>
#include <utility>
#include <vector>

#define CHECK(cond, ...) ((cond) ? (void)0 : std::abort())
#define FROM_HERE 0
#define BUILDFLAG(flag) flag
#define IS_POSIX 1
#define FILE_PATH_LITERAL(text) text
#define SCOPED_UMA_HISTOGRAM_TIMER(name)
#define LOG(level) fake::LogLine()
#define CONTENT_EXPORT

namespace fs = std::filesystem;

namespace fake {

struct LogLine {
  LogLine() { std::cout << "log "; }
  ~LogLine() { std::cout << "\n"; }
  LogLine& operator<<(std::string_view text) {
    std::cout << text;
    return *this;
  }
};

inline int looks = 0;
inline int steps_left = -1;
inline std::set<std::string> kept_by_disk;
inline std::set<std::string> refused_by_disk;
inline std::deque<std::function<void()>> tasks;

inline int holds = 0;
inline bool is_held = false;
inline std::map<fs::path, int> looked_at_note_in_hold;

inline void Require(bool ok, std::string_view rule) {
  if (!ok) {
    std::cerr << "LOCK: " << rule << "\n";
    std::abort();
  }
}

inline void TouchNote(const fs::path& path) {
  const std::string name = path.filename();
  if (name == "ardia-deleted" || name == "ardia-used-again") {
    Require(is_held, "a note was touched without the lock");
    looked_at_note_in_hold[path.parent_path()] = holds;
  }
}

inline void MoveFolder(const fs::path& path) {
  const std::string name = path.filename();
  if (name.starts_with("ardia-container-") && name.size() == 48 &&
      name.find_first_not_of("0123456789ABCDEFabcdef", 16) == std::string::npos) {
    Require(is_held, "a container's folder was moved without the lock");
    Require(looked_at_note_in_hold[path] == holds, "the lock was released between the look at the note and the move");
  }
}

inline void Step() {
  if (steps_left == 0) {
    std::cout.flush();
    std::_Exit(9);
  }
  if (steps_left > 0) {
    --steps_left;
  }
}

inline bool Exists(const fs::path& path) {
  return fs::symlink_status(path).type() != fs::file_type::not_found;
}

inline void RemoveAll(const fs::path& path) {
  if (fs::is_directory(fs::symlink_status(path))) {
    for (const fs::directory_entry& entry : fs::directory_iterator(path)) {
      RemoveAll(entry.path());
    }
  }
  Step();
  fs::remove(path);
}

}

template <class T>
class scoped_refptr : public std::shared_ptr<T> {
 public:
  using std::shared_ptr<T>::shared_ptr;
  scoped_refptr(std::shared_ptr<T> held) : std::shared_ptr<T>(std::move(held)) {}
};

namespace base {

enum class NotFatalUntil { M158, M160 };

class FilePath {
 public:
  using CharType = char;
  using StringType = std::string;
  FilePath() = default;
  explicit FilePath(fs::path path) : path_(std::move(path)) {}
  static FilePath FromUTF8Unsafe(const std::string& text) { return FilePath(fs::path(text)); }
  bool empty() const { return path_.empty(); }
  bool IsAbsolute() const { return path_.is_absolute(); }
  FilePath BaseName() const { return FilePath(path_.filename()); }
  std::string MaybeAsASCII() const { return path_.string(); }
  FilePath Append(const char* name) const { return FilePath(path_ / name); }
  FilePath Append(const std::string& name) const { return FilePath(path_ / name); }
  FilePath Append(const FilePath& name) const { return FilePath(path_ / name.path_); }
  FilePath AppendASCII(const std::string& name) const { return FilePath(path_ / name); }
  std::vector<std::string> GetComponents() const {
    std::vector<std::string> out;
    for (const fs::path& part : path_) {
      out.push_back(part.string());
    }
    return out;
  }
  bool AppendRelativePath(const FilePath& child, FilePath* out) const {
    const fs::path relative = child.path_.lexically_relative(path_);
    if (relative.empty() || relative == "." || *relative.begin() == "..") {
      return false;
    }
    *out = FilePath(relative);
    return true;
  }
  bool IsParent(const FilePath& child) const {
    FilePath relative;
    return AppendRelativePath(child, &relative);
  }
  bool operator==(const FilePath& other) const { return path_ == other.path_; }
  bool operator!=(const FilePath& other) const { return path_ != other.path_; }
  bool operator<(const FilePath& other) const { return path_ < other.path_; }
  const fs::path& value() const { return path_; }

 private:
  fs::path path_;
};

class FileEnumerator {
 public:
  static constexpr int FILES = 1;
  static constexpr int DIRECTORIES = 2;
  static constexpr int SHOW_SYM_LINKS = 4;
  FileEnumerator(const FilePath& root, bool, int) {
    std::set<fs::path> sorted;
    for (const fs::directory_entry& entry : fs::directory_iterator(root.value())) {
      sorted.insert(entry.path());
    }
    for (const fs::path& path : sorted) {
      found_.push_back(FilePath(path));
    }
  }
  FilePath Next() { return at_ < found_.size() ? found_[at_++] : FilePath(); }

 private:
  std::vector<FilePath> found_;
  size_t at_ = 0;
};

inline bool PathExists(const FilePath& path) {
  fake::TouchNote(path.value());
  ++fake::looks;
  return fs::exists(path.value());
}
inline bool DirectoryExists(const FilePath& path) {
  ++fake::looks;
  return fs::is_directory(path.value());
}
inline bool IsLink(const FilePath& path) {
  fake::TouchNote(path.value());
  ++fake::looks;
  return fs::is_symlink(path.value());
}
inline bool DeleteFile(const FilePath& path) {
  fake::TouchNote(path.value());
  ++fake::looks;
  if (!fake::Exists(path.value())) {
    return true;
  }
  if (fake::kept_by_disk.contains(path.value().filename())) {
    return false;
  }
  fake::Step();
  std::error_code error;
  return fs::remove(path.value(), error);
}
inline bool DeletePathRecursively(const FilePath& path) {
  if (fake::Exists(path.value())) {
    fake::RemoveAll(path.value());
  }
  return true;
}
inline bool WriteFile(const FilePath& path, std::string_view text) {
  fake::TouchNote(path.value());
  ++fake::looks;
  if (fake::refused_by_disk.contains(path.value().filename())) {
    return false;
  }
  fake::Step();
  std::ofstream(path.value()) << text.substr(0, text.size() / 2);
  fake::Step();
  std::ofstream(path.value()) << text;
  return true;
}
inline bool ReadFileToStringWithMaxSize(const FilePath& path, std::string* text, size_t most) {
  fake::TouchNote(path.value());
  ++fake::looks;
  std::ifstream file(path.value());
  std::stringstream all;
  all << file.rdbuf();
  *text = all.str();
  return file.is_open() && text->size() <= most;
}
inline FilePath MakeAbsoluteFilePath(const FilePath& path) { return FilePath(fs::canonical(path.value())); }
inline bool CreateTemporaryDirInDir(const FilePath& root, const std::string& name, FilePath* out) {
  for (int number = 1;; ++number) {
    *out = root.Append(name + std::to_string(number));
    if (!fake::Exists(out->value())) {
      fake::Step();
      return fs::create_directory(out->value());
    }
  }
}
inline bool Move(const FilePath& from, const FilePath& to) {
  fake::MoveFolder(from.value());
  fake::Step();
  fs::rename(from.value(), to.value());
  return true;
}

inline bool IsStringUTF8(const std::string&) { return true; }
inline std::string HexEncode(std::span<const uint8_t> bytes) {
  std::string text;
  for (uint8_t byte : bytes) {
    text += "0123456789ABCDEF"[byte >> 4];
    text += "0123456789ABCDEF"[byte & 15];
  }
  return text;
}
template <class T, size_t N>
struct ArrayView {
  template <size_t Count>
  std::span<const T> first() const { return std::span<const T>(held).template first<Count>(); }
  const std::array<T, N>& held;
};
template <class T, size_t N>
ArrayView<T, N> span(const std::array<T, N>& held) { return {held}; }

using OnceClosure = std::function<void()>;
template <class F, class... A>
auto BindOnce(F&& f, A&&... a) { return std::bind_front(std::forward<F>(f), std::forward<A>(a)...); }
inline OnceClosure DoNothing() { return [] {}; }
inline OnceClosure BarrierClosure(int count, OnceClosure done) {
  auto left = std::make_shared<int>(count);
  return [left, done] {
    if (--*left == 0) {
      done();
    }
  };
}
template <class F>
using FunctionRef = std::function<F>;
inline OnceClosure GetDeletePathRecursivelyCallback(const FilePath& path) {
  return [path] { DeletePathRecursively(path); };
}

enum class TaskPriority { BEST_EFFORT, USER_VISIBLE };
struct MayBlock {};
struct TaskTraits {
  TaskTraits(MayBlock, TaskPriority) {}
};
class TaskRunner {
 public:
  void PostTask(int, OnceClosure task) { fake::tasks.push_back(std::move(task)); }
  void PostTaskAndReply(int, OnceClosure task, OnceClosure reply) {
    PostTask(0, [task, reply] {
      task();
      reply();
    });
  }
};
using SequencedTaskRunner = TaskRunner;
struct SingleThreadTaskRunner {
  static scoped_refptr<TaskRunner> GetCurrentDefault() { return std::make_shared<TaskRunner>(); }
};
struct ThreadPool {
  static scoped_refptr<TaskRunner> CreateSequencedTaskRunner(TaskTraits) { return std::make_shared<TaskRunner>(); }
  static void PostTask(int, TaskTraits, OnceClosure task) { TaskRunner().PostTask(0, std::move(task)); }
  static void PostTaskAndReply(int, TaskTraits, OnceClosure task, OnceClosure reply) {
    TaskRunner().PostTaskAndReply(0, std::move(task), std::move(reply));
  }
};

class Lock {};
class AutoLock {
 public:
  explicit AutoLock(Lock&) {
    fake::Require(!fake::is_held, "the lock was taken twice, which would hang");
    fake::is_held = true;
    ++fake::holds;
  }
  AutoLock(const AutoLock&) = delete;
  AutoLock& operator=(const AutoLock&) = delete;
  ~AutoLock() { fake::is_held = false; }
};
template <class T>
class NoDestructor {
 public:
  T& operator*() {
    if constexpr (!std::is_same_v<T, Lock>) {
      fake::Require(fake::is_held, "a container's state was touched without the lock");
    }
    return held_;
  }

 private:
  T held_;
};
template <class Map, class Key>
auto FindPtrOrNull(const Map& map, const Key& key) {
  const auto found = map.find(key);
  return found == map.end() ? nullptr : found->second.get();
}

}

template <>
struct std::hash<base::FilePath> {
  size_t operator()(const base::FilePath& path) const { return fs::hash_value(path.value()); }
};

namespace crypto::hash {
inline std::array<uint8_t, 32> Sha256(const std::string& text) {
  std::array<uint8_t, 32> digest{};
  for (size_t at = 0; at < text.size(); ++at) {
    digest[at % 32] ^= static_cast<uint8_t>(text[at]);
  }
  return digest;
}
}

namespace blink {
struct StorageKey {};
}

namespace base {
struct Time {
  static Time Max() { return {}; }
};
}

namespace content {

class BrowserContext {
 public:
  explicit BrowserContext(base::FilePath path) : path_(std::move(path)) {}
  const base::FilePath& GetPath() const { return path_; }
  int TakeDefaultProtoDatabaseProvider() { return 0; }

 private:
  base::FilePath path_;
};

class StoragePartitionConfig {
 public:
  explicit StoragePartitionConfig(std::string domain) : domain_(std::move(domain)) {}
  const std::string& partition_domain() const { return domain_; }
  std::string partition_name() const { return std::string(); }
  bool in_memory() const { return false; }
  bool is_default() const { return domain_.empty(); }
  std::optional<StoragePartitionConfig> GetFallbackForBlobUrls() const { return std::nullopt; }
  bool operator<(const StoragePartitionConfig& other) const { return domain_ < other.domain_; }
  bool operator==(const StoragePartitionConfig& other) const { return domain_ == other.domain_; }

 private:
  std::string domain_;
};

class StoragePartition {
 public:
  static constexpr uint32_t REMOVE_DATA_MASK_SHADER_CACHE = 1;
};

struct CookieStoreManager {
  void ListenToCookieChanges(int, base::OnceClosure) {}
};
struct BackgroundFetchContext {
  void Initialize() {}
};

class StoragePartitionImpl : public StoragePartition {
 public:
  static std::unique_ptr<StoragePartitionImpl> Create(BrowserContext* context,
                                                      const StoragePartitionConfig& config,
                                                      const base::FilePath& relative) {
    auto made = std::make_unique<StoragePartitionImpl>(config);
    made->path_ = context->GetPath().Append(relative);
    return made;
  }
  explicit StoragePartitionImpl(StoragePartitionConfig config) : config_(std::move(config)) {}
  void SetProtoDatabaseProvider(int) {}
  void Initialize(StoragePartitionImpl*) {}
  CookieStoreManager* GetCookieStoreManager() { return &cookies_; }
  int GetNetworkContext() { return 0; }
  BackgroundFetchContext* GetBackgroundFetchContext() { return &fetches_; }
  const base::FilePath& GetPath() const { return path_; }
  const StoragePartitionConfig& GetConfig() const { return config_; }
  void ClearData(uint32_t, blink::StorageKey, base::Time, base::Time, base::OnceClosure done) {
    fake::tasks.push_back([this, done] {
      if (fake::Exists(path_.value() / "Cookies")) {
        fake::Step();
        std::ofstream(path_.value() / "Cookies") << "";
      }
      done();
    });
  }

 private:
  StoragePartitionConfig config_;
  base::FilePath path_;
  CookieStoreManager cookies_;
  BackgroundFetchContext fetches_;
};

class StoragePartitionImplMap {
 public:
  explicit StoragePartitionImplMap(BrowserContext* context);
  ~StoragePartitionImplMap();
  StoragePartitionImpl* Get(const StoragePartitionConfig& config, bool can_create);
  void AsyncObliterate(const std::string& domain, base::OnceClosure on_gc_required, base::OnceClosure done);
  void GarbageCollect(std::unordered_set<base::FilePath> active_paths, base::OnceClosure done);
  void ForEach(base::FunctionRef<void(StoragePartition*)> fn);

 private:
  static base::FilePath GetStoragePartitionPath(const std::string& domain, const std::string& name);
  void PostCreateInitialization(StoragePartitionImpl* partition, bool in_memory);
  BrowserContext* browser_context_;
  scoped_refptr<base::SequencedTaskRunner> file_access_runner_;
  std::map<StoragePartitionConfig, std::unique_ptr<StoragePartitionImpl>> partitions_;
  using PartitionMap = decltype(partitions_);
};

}
