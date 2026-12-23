from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
NAME = 'chromium-page-storage-open-retry.patch'
PATCH = REPO / 'engine/patches' / NAME

FIXTURE = r"""
#include <array>
#include <cassert>
#include <cstdint>
#include <functional>
#include <optional>
#include <sstream>
#include <string>
#include <utility>
#include <vector>

namespace base {
struct TimeDelta { int64_t ms; bool operator>=(TimeDelta other) const { return ms >= other.ms; } };
constexpr TimeDelta Milliseconds(int64_t ms) { return {ms}; }
constexpr TimeDelta Seconds(int64_t s) { return {s * 1000}; }
struct TimeTicks {
  int64_t ms = 0;
  static int64_t now_ms;
  static TimeTicks Now() { return {now_ms}; }
  TimeDelta operator-(TimeTicks other) const { return {ms - other.ms}; }
};
int64_t TimeTicks::now_ms = 1;
struct SequencedTaskRunner {
  std::vector<std::pair<int64_t, std::function<void()>>> tasks;
  static SequencedTaskRunner* GetCurrentDefault() { static SequencedTaskRunner runner; return &runner; }
  void PostDelayedTask(int, std::function<void()> task, TimeDelta delay) { tasks.push_back({delay.ms, task}); }
};
template <class C>
std::function<void()> BindOnce(void (C::*method)(bool, bool), C* self, bool a, bool b) {
  return [=] { (self->*method)(a, b); };
}
}
#define FROM_HERE 0

std::vector<std::string> logged;
struct Line { std::ostringstream text; ~Line() { logged.push_back(text.str()); } };
#define LOG(severity) Line().text

struct DbStatus {
  std::string message;
  bool corrupt = false;
  bool ok() const { return message.empty(); }
  bool IsCorruption() const { return corrupt; }
  std::string ToString() const { return message; }
};
struct AsyncDomStorageDatabase { struct OpenOutcome { DbStatus open_status; }; };
enum class DomStorageRecoveryReason { kOpenFailure };
struct Recovery {};

@HELPERS@

struct LocalStorageImpl {
  bool in_memory_ = false;
  std::optional<Recovery> recovery_state_;
  struct Factory { LocalStorageImpl* self; LocalStorageImpl* GetWeakPtr() { return self; } } weak_ptr_factory_{this};
  size_t open_retries_ = 0;
  base::TimeTicks first_open_failure_;
  std::vector<DbStatus> answers;
  int64_t each_open_takes_ms = 0;
  int opened = 0, deleted = 0, attempts = 0;

  void InitiateConnection(bool in_memory, bool destroy) {
    assert(!in_memory && !destroy);
    ++attempts;
    base::TimeTicks::now_ms += each_open_takes_ms;
    DbStatus status;
    if (!answers.empty()) {
      status = answers.front();
      if (answers.size() > 1) answers.erase(answers.begin());
    }
    OnDatabaseOpened({status});
  }
  void OnConnectionFinished() { ++opened; }
  void DeleteAndRecreateDatabase(DomStorageRecoveryReason) { ++deleted; }
  bool RetryOpenSoon(const DbStatus& status);
  void OnDatabaseOpened(AsyncDomStorageDatabase::OpenOutcome outcome);
};

void LocalStorageImpl::OnDatabaseOpened(AsyncDomStorageDatabase::OpenOutcome outcome) {
@DEFINED@

int64_t Settle() {
  auto& tasks = base::SequencedTaskRunner::GetCurrentDefault()->tasks;
  const int64_t began = base::TimeTicks::now_ms;
  while (!tasks.empty()) {
    assert(tasks.size() == 1);
    auto [delay, task] = tasks.front();
    tasks.clear();
    base::TimeTicks::now_ms += delay;
    task();
  }
  return base::TimeTicks::now_ms - began;
}

int main() {
  const DbStatus held{"IO error: /Users/someone/Profile 1/Local Storage/leveldb/LOCK: File in use (LockFile::4)"};
  const DbStatus held_on_windows{"IO error: C:\\Users\\someone\\leveldb\\LOCK: File in use (LockFile::4)"};
  const DbStatus damaged{"Corruption: /Users/someone/leveldb/MANIFEST-000004: bad record", true};
  const DbStatus fine;

  LocalStorageImpl healthy;
  healthy.InitiateConnection(false, false);
  assert(healthy.opened == 1 && healthy.attempts == 1 && Settle() == 0 && logged.empty());

  LocalStorageImpl briefly;
  briefly.answers = {held, held_on_windows, fine};
  briefly.InitiateConnection(false, false);
  assert(briefly.opened == 0 && briefly.deleted == 0);
  assert(Settle() == 200);
  assert(briefly.opened == 1 && briefly.deleted == 0 && briefly.attempts == 3 && briefly.open_retries_ == 0);
  assert(logged.size() == 3);
  for (const std::string& line : logged) assert(line.find("someone") == std::string::npos);
  assert(logged[0].find("LOCK: File in use") != std::string::npos);

  LocalStorageImpl for_good;
  for_good.answers = {held};
  for_good.InitiateConnection(false, false);
  assert(Settle() == 1000);
  assert(for_good.opened == 0 && for_good.deleted == 1 && for_good.attempts == 5);

  LocalStorageImpl slow;
  slow.answers = {held};
  slow.each_open_takes_ms = 1000;
  const int64_t began = base::TimeTicks::now_ms;
  slow.InitiateConnection(false, false);
  Settle();
  assert(slow.deleted == 1 && base::TimeTicks::now_ms - began < 5000);

  LocalStorageImpl broken;
  broken.answers = {damaged};
  broken.InitiateConnection(false, false);
  assert(broken.deleted == 1 && broken.attempts == 1 && Settle() == 0);

  LocalStorageImpl private_window;
  private_window.in_memory_ = true;
  private_window.answers = {held};
  private_window.InitiateConnection(false, false);
  assert(private_window.deleted == 1 && private_window.attempts == 1 && Settle() == 0);

  LocalStorageImpl recovering;
  recovering.recovery_state_.emplace();
  recovering.answers = {held};
  recovering.InitiateConnection(false, false);
  assert(recovering.deleted == 1 && recovering.attempts == 1 && Settle() == 0);
}
"""


def between(source, start, end):
    offset = source.index(start)
    return source[offset:source.index(end, offset)]


class PageStorageOpenRetryTests(unittest.TestCase):
    def setUp(self):
        self.after = '\n'.join(
            line[1:] for line in PATCH.read_text().splitlines()
            if line.startswith((' ', '+')) and not line.startswith('+++'))

    def run_with(self, change):
        compiler = shutil.which('c++') or shutil.which('clang++')
        self.assertIsNotNone(compiler, 'needs a C++ compiler')
        program = FIXTURE.replace(
            '@HELPERS@', between(self.after, 'constexpr std::array<base::TimeDelta', 'StorageAreaImpl::Options')).replace(
            '@DEFINED@', between(self.after, '  if (!outcome.open_status.ok()) {', 'void LocalStorageImpl::OnConnectionFinished('))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'retry.cc'
            path.write_text(change(program))
            binary = Path(directory) / 'retry'
            subprocess.run([compiler, '-std=c++20', '-UNDEBUG', '-Wall', '-Werror', path, '-o', binary], check=True)
            return subprocess.run([binary], capture_output=True).returncode

    def test_every_desktop_platform_gets_the_patch(self):
        self.assertIn(f'chromium {NAME}', (REPO / 'engine/patches/series').read_text().splitlines())

    def test_a_short_failure_keeps_the_data_and_a_lasting_one_still_ends(self):
        self.assertEqual(self.run_with(lambda program: program), 0)

    def test_without_the_retry_a_short_failure_deletes_the_data(self):
        def without(program):
            self.assertIn('if (RetryOpenSoon(outcome.open_status))', program)
            return program.replace('if (RetryOpenSoon(outcome.open_status))', 'if (false)')
        self.assertNotEqual(self.run_with(without), 0)


if __name__ == '__main__':
    unittest.main()
