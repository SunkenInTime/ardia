// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_TAB_HISTORY_FILES_H_
#define CHROME_BROWSER_ARDIA_AC_TAB_HISTORY_FILES_H_

#include <optional>
#include <string>

#include "base/files/file_path.h"
#include "base/functional/callback.h"
#include "base/memory/scoped_refptr.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"

namespace ardia {

struct TabHistoryPaths {
  explicit TabHistoryPaths(const base::FilePath& profile);
  base::FilePath profile;
  base::FilePath files;
  base::FilePath marker;
  base::FilePath note;
};

scoped_refptr<base::SequencedTaskRunner> TabHistoryFiles();

bool WriteTabHistory(base::FilePath path, std::string data);

bool DeleteTabHistoryFile(const base::FilePath& path);

std::optional<std::string> TabHistoryGeneration(const base::FilePath& dir);

void AskTabHistoryGeneration(
    base::FilePath dir,
    base::OnceCallback<void(std::optional<std::string>)> then);

void ClearTabHistory(base::FilePath dir);

void LoadTabHistoryGeneration(base::FilePath dir, base::TimeDelta wait);

}

#endif
