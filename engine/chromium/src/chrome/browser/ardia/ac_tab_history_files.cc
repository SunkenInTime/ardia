// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_tab_history_files.h"

#include <map>
#include <optional>
#include <string>
#include <utility>

#include "base/files/file.h"
#include "base/files/file_enumerator.h"
#include "base/files/file_util.h"
#include "base/functional/bind.h"
#include "base/functional/callback.h"
#include "base/functional/callback_helpers.h"
#include "base/json/json_reader.h"
#include "base/no_destructor.h"
#include "base/rand_util.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/task/thread_pool.h"
#include "base/values.h"

namespace ardia {

namespace {

constexpr char kTabHistoryDir[] = "Ardia Tab History";
constexpr char kTabHistoryCleared[] = "Ardia Tab History Cleared";
constexpr char kTabHistoryUncleared[] = "Ardia Tab History Uncleared";
constexpr size_t kMarkerBytes = 64;
constexpr size_t kNoteBytes = 2 * kMarkerBytes;

struct KnownTabHistory {
  std::string generation;
  bool marked = false;
};

std::map<base::FilePath, KnownTabHistory>& KnownTabHistories() {
  static base::NoDestructor<std::map<base::FilePath, KnownTabHistory>> known;
  return *known;
}

KnownTabHistory* LatestTabHistory(const base::FilePath& dir,
                                  const std::string& generation) {
  auto known = KnownTabHistories().find(dir);
  return known != KnownTabHistories().end() &&
                 known->second.generation == generation
             ? &known->second
             : nullptr;
}

struct SavedClear {
  bool counts() const {
    return note.empty() || note == marker ||
           (!marker.empty() &&
            (written || (replaced && *replaced != marker)));
  }
  std::string marker;
  bool leftovers = false;
  std::string note;
  bool written = false;
  std::optional<std::string> replaced;
};

std::string Trimmed(const std::string& text) {
  return std::string(base::TrimWhitespaceASCII(text, base::TRIM_ALL));
}

bool IsMissing(const base::FilePath& path) {
  return base::File(path, base::File::FLAG_OPEN | base::File::FLAG_READ)
             .error_details() == base::File::FILE_ERROR_NOT_FOUND;
}

std::optional<std::string> ReadTabHistoryFile(const base::FilePath& path,
                                              size_t most) {
  std::string text;
  if (!base::ReadFileToStringWithMaxSize(path, &text, most) &&
      !IsMissing(path)) {
    return std::nullopt;
  }
  return text;
}

std::optional<SavedClear> ReadSavedClear(TabHistoryPaths paths) {
  const std::optional<std::string> marker =
      ReadTabHistoryFile(paths.marker, kMarkerBytes);
  const std::optional<std::string> note =
      ReadTabHistoryFile(paths.note, kNoteBytes);
  if (!marker || !note) {
    return std::nullopt;
  }
  SavedClear saved;
  saved.marker = Trimmed(*marker);
  saved.leftovers = saved.marker != *marker;
  const size_t line = note->find("\n=");
  saved.note = Trimmed(note->substr(0, line));
  if (line == std::string::npos) {
    saved.written = saved.note != *note;
  } else {
    saved.replaced = Trimmed(note->substr(line + 2));
  }
  return saved;
}

base::FilePath UnfinishedTabHistoryFile(const base::FilePath& path) {
  return path.AddExtensionASCII("new");
}

bool ReplaceTabHistoryFile(const base::FilePath& path,
                           const std::string& data) {
  const base::FilePath temp = UnfinishedTabHistoryFile(path);
  if (!base::WriteFile(temp, data) ||
      !base::ReplaceFile(temp, path, nullptr)) {
    base::DeleteFile(temp);
    return false;
  }
  return true;
}

bool IsTabHistoryFrom(const std::string& data, const std::string& generation) {
  std::optional<base::DictValue> saved =
      base::JSONReader::ReadDict(data, base::JSON_PARSE_RFC);
  const std::string* written = saved ? saved->FindString("generation") : nullptr;
  return written && *written == generation;
}

struct ClearProgress {
  bool marked = false;
  bool finished = false;
};

ClearProgress ClearTabHistoryFiles(TabHistoryPaths paths,
                                   KnownTabHistory clear) {
  if (IsMissing(paths.profile)) {
    return {true, true};
  }
  bool marked = clear.marked;
  if (!marked) {
    const std::optional<std::string> marker =
        ReadTabHistoryFile(paths.marker, kMarkerBytes);
    ReplaceTabHistoryFile(paths.note,
                          marker ? clear.generation + "\n=" + Trimmed(*marker)
                                 : clear.generation);
    ReplaceTabHistoryFile(paths.marker, clear.generation + "\n");
    const std::optional<SavedClear> saved = ReadSavedClear(paths);
    marked = saved && saved->counts() && saved->marker == clear.generation;
  }
  if (marked &&
      !ReplaceTabHistoryFile(paths.note, clear.generation + "\n")) {
    const std::optional<std::string> marker =
        ReadTabHistoryFile(paths.marker, kMarkerBytes);
    if (marker && Trimmed(*marker) != *marker) {
      base::DeleteFile(paths.note);
    }
  }
  bool deleted = true;
  base::FileEnumerator files(paths.files, false, base::FileEnumerator::FILES,
                             base::FilePath::StringType(),
                             base::FileEnumerator::FolderSearchPolicy::MATCH_ONLY,
                             base::FileEnumerator::ErrorPolicy::STOP_ENUMERATION);
  for (base::FilePath path = files.Next(); !path.empty(); path = files.Next()) {
    std::string data;
    if (clear.marked && !base::ReadFileToString(path, &data)) {
      deleted = false;
    } else if (!clear.marked || !IsTabHistoryFrom(data, clear.generation)) {
      deleted = base::DeleteFile(path) && deleted;
    }
  }
  const base::File::Error error = files.GetError();
  return {marked, marked && deleted &&
                      (error == base::File::FILE_OK ||
                       error == base::File::FILE_ERROR_NOT_FOUND) &&
                      base::DeleteFile(paths.note) &&
                      ReplaceTabHistoryFile(paths.marker, clear.generation)};
}

void AfterTabHistoryWait(base::TimeDelta wait,
                         base::OnceCallback<void(base::TimeDelta)> then) {
  const base::TimeDelta next = wait.is_positive() ? 2 * wait : base::Minutes(1);
  base::SequencedTaskRunner::GetCurrentDefault()->PostDelayedTask(
      FROM_HERE, base::BindOnce(std::move(then), next), next);
}

void FinishClearingTabHistory(base::FilePath dir,
                              std::string generation,
                              base::TimeDelta wait) {
  const KnownTabHistory* clear = LatestTabHistory(dir, generation);
  if (!clear) {
    return;
  }
  TabHistoryFiles()->PostTaskAndReplyWithResult(
      FROM_HERE,
      base::BindOnce(&ClearTabHistoryFiles, TabHistoryPaths(dir), *clear),
      base::BindOnce(
          [](base::FilePath dir, std::string generation, base::TimeDelta wait,
             ClearProgress progress) {
            if (KnownTabHistory* clear = LatestTabHistory(dir, generation)) {
              clear->marked = progress.marked;
            }
            if (!progress.finished) {
              AfterTabHistoryWait(wait, base::BindOnce(&FinishClearingTabHistory,
                                                       dir, generation));
            }
          },
          dir, generation, wait));
}

}

TabHistoryPaths::TabHistoryPaths(const base::FilePath& profile)
    : profile(profile),
      files(profile.AppendASCII(kTabHistoryDir)),
      marker(profile.AppendASCII(kTabHistoryCleared)),
      note(profile.AppendASCII(kTabHistoryUncleared)) {}

scoped_refptr<base::SequencedTaskRunner> TabHistoryFiles() {
  static base::NoDestructor<scoped_refptr<base::SequencedTaskRunner>> runner(
      base::ThreadPool::CreateSequencedTaskRunner(
          {base::MayBlock(), base::TaskPriority::USER_VISIBLE,
           base::TaskShutdownBehavior::BLOCK_SHUTDOWN}));
  return *runner;
}

bool WriteTabHistory(base::FilePath path, std::string data) {
  return base::CreateDirectory(path.DirName()) &&
         ReplaceTabHistoryFile(path, data);
}

bool DeleteTabHistoryFile(const base::FilePath& path) {
  const bool deleted = base::DeleteFile(path);
  return base::DeleteFile(UnfinishedTabHistoryFile(path)) && deleted;
}

std::optional<std::string> TabHistoryGeneration(const base::FilePath& dir) {
  auto known = KnownTabHistories().find(dir);
  return known != KnownTabHistories().end() && known->second.marked
             ? std::optional<std::string>(known->second.generation)
             : std::nullopt;
}

void AskTabHistoryGeneration(
    base::FilePath dir,
    base::OnceCallback<void(std::optional<std::string>)> then) {
  if (std::optional<std::string> generation = TabHistoryGeneration(dir)) {
    return std::move(then).Run(std::move(generation));
  }
  LoadTabHistoryGeneration(dir, base::TimeDelta());
  TabHistoryFiles()->PostTaskAndReply(
      FROM_HERE, base::DoNothing(),
      base::BindOnce(
          [](base::FilePath dir,
             base::OnceCallback<void(std::optional<std::string>)> then) {
            std::move(then).Run(TabHistoryGeneration(dir));
          },
          dir, std::move(then)));
}

void ClearTabHistory(base::FilePath dir) {
  const std::string generation = base::NumberToString(base::RandUint64());
  KnownTabHistories()[dir] = {generation, false};
  FinishClearingTabHistory(dir, generation, base::TimeDelta());
}

void LoadTabHistoryGeneration(base::FilePath dir, base::TimeDelta wait) {
  if (KnownTabHistories().contains(dir)) {
    return;
  }
  TabHistoryFiles()->PostTaskAndReplyWithResult(
      FROM_HERE, base::BindOnce(&ReadSavedClear, TabHistoryPaths(dir)),
      base::BindOnce(
          [](base::FilePath dir, base::TimeDelta wait,
             std::optional<SavedClear> saved) {
            if (KnownTabHistories().contains(dir)) {
              return;
            }
            if (!saved) {
              return AfterTabHistoryWait(
                  wait, base::BindOnce(&LoadTabHistoryGeneration, dir));
            }
            if (!saved->counts()) {
              return ClearTabHistory(dir);
            }
            KnownTabHistories()[dir] = {saved->marker, true};
            if (saved->leftovers || !saved->note.empty()) {
              FinishClearingTabHistory(dir, saved->marker, base::TimeDelta());
            }
          },
          dir, wait));
}

}
