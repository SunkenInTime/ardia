import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

from support import ROOT

PATCH = ROOT.parent / 'patches/chromium-linux-page-status.patch'
FILE = 'chrome/browser/ui/views/hung_renderer_view.cc'
BASE = '''#include "ui/views/controls/scroll_view.h"
#include "ui/views/layout/box_layout.h"
#include "ui/views/widget/widget.h"

using content::WebContents;

namespace {

enum class HungRendererDialogUserAction {
  kAccept = 0,
  kCancel = 1,
  kClose = 2,
  kMaxValue = kClose,
};

}  // namespace

///////////////////////////////////////////////////////////////////////////////
// HungPagesTableModel, public:

void HungRendererDialogView::ForceCrashHungRenderer() {
  content::RenderProcessHost* rph =
      hung_pages_table_model_->GetRenderWidgetHost()->GetProcess();
  if (rph) {
#if BUILDFLAG(IS_LINUX) || BUILDFLAG(IS_CHROMEOS)
    // A generic |CrashDumpHungChildProcess()| is not implemented for Linux.
    // Instead we send an explicit IPC to crash on the renderer's IO thread.
    rph->CrashHungProcess();
#else
    // Try to generate a crash report for the hung process.
    CrashDumpHungChildProcess(rph->GetProcess().Handle());
    rph->Shutdown(content::RESULT_CODE_HUNG);
#endif
  }
  ResetWebContentsAssociation();
}
'''
STAND_INS = r'''
#pragma once
#include <sys/types.h>
#include <cstddef>
#include <cstdlib>
#include <functional>
#include <map>
#include <string>
#include <tuple>
#include <utility>
#include <vector>
#define BUILDFLAG(name) BUILDFLAG_##name
#define BUILDFLAG_IS_LINUX LINUX_BUILD
#define BUILDFLAG_IS_CHROMEOS 0
#define FROM_HERE 0
#define kill RecordKill
extern "C" int RecordKill(pid_t pid, int number);

namespace fake {
struct Task {
  long at;
  std::function<void()> run;
};
inline long now = 0;
inline std::vector<Task> tasks;
inline std::map<std::string, std::string> files;
inline int reads = 0;
inline std::function<void()> before_read;
}

namespace base {
using ProcessId = pid_t;
struct TimeDelta {
  long ms = 0;
  constexpr bool operator>=(TimeDelta other) const { return ms >= other.ms; }
};
constexpr TimeDelta Milliseconds(long value) { return {value}; }
constexpr TimeDelta Seconds(long value) { return {value * 1000}; }
struct TimeTicks {
  long ms = 0;
  static TimeTicks Now() { return {fake::now}; }
  TimeDelta operator-(TimeTicks other) const { return {ms - other.ms}; }
};
struct FilePath {
  std::string path;
  explicit FilePath(std::string text) : path(std::move(text)) {}
  FilePath Append(const std::string& part) const { return FilePath(path + "/" + part); }
};
inline bool ReadFileToString(const FilePath& file, std::string* text) {
  ++fake::reads;
  if (fake::before_read) fake::before_read();
  auto found = fake::files.find(file.path);
  if (found == fake::files.end()) {
    *text = "partial";
    return false;
  }
  *text = found->second;
  return true;
}
inline std::string NumberToString(int value) { return std::to_string(value); }
enum { KEEP_WHITESPACE, SPLIT_WANT_ALL };
inline std::vector<std::string> SplitString(const std::string& text, const char* by, int, int) {
  std::vector<std::string> out;
  for (size_t from = 0;;) {
    const size_t to = text.find(by, from);
    out.push_back(text.substr(from, to - from));
    if (to == std::string::npos) return out;
    from = to + 1;
  }
}
struct MayBlock {};
template <typename F, typename... Args>
std::function<void()> BindOnce(F call, Args... args) {
  return [call, bound = std::make_tuple(std::move(args)...)] { std::apply(call, bound); };
}
struct ThreadPool {
  static void PostTask(int, std::initializer_list<MayBlock>, std::function<void()> run) { fake::tasks.push_back({fake::now, std::move(run)}); }
  static void PostDelayedTask(int, std::initializer_list<MayBlock>, std::function<void()> run, TimeDelta delay) {
    fake::tasks.push_back({fake::now + delay.ms, std::move(run)});
  }
};
struct Process {
  pid_t pid;
  bool IsValid() const { return pid > 0; }
  pid_t Pid() const {
    if (!IsValid()) std::abort();
    return pid;
  }
  pid_t Handle() const { return pid; }
};
}

namespace content {
class WebContents;
constexpr int RESULT_CODE_HUNG = 2;
struct RenderProcessHost {
  base::Process process{41};
  int crash_requests = 0;
  int shutdowns = 0;
  void CrashHungProcess() { ++crash_requests; }
  void Shutdown(int) { ++shutdowns; }
  const base::Process& GetProcess() const { return process; }
};
struct RenderWidgetHost {
  RenderProcessHost* process;
  RenderProcessHost* GetProcess() { return process; }
};
}
inline void CrashDumpHungChildProcess(pid_t) {}
struct HungPagesTableModel {
  content::RenderWidgetHost* host;
  content::RenderWidgetHost* GetRenderWidgetHost() { return host; }
};
struct HungRendererDialogView {
  HungPagesTableModel* hung_pages_table_model_;
  int resets = 0;
  void ForceCrashHungRenderer();
  void ResetWebContentsAssociation() { ++resets; }
};
'''
CASES = r'''
#include <csignal>
#include <cstdio>
#include <cstring>

struct Kill { long at; pid_t pid; int number; };
std::vector<Kill> kills;
extern "C" int RecordKill(pid_t pid, int number) {
  kills.push_back({fake::now, pid, number});
  return 0;
}

void Page(const char* start, bool dumping, int tracer = 0) {
  std::string stat = "41 (a page) with) S 7";
  for (int field = 2; field < 19; ++field) stat += " 0";
  fake::files["/proc/41/stat"] = stat + " " + start + " 0 0\n";
  fake::files["/proc/41/status"] = "Name:\tardia\nTracerPid:\t" + std::to_string(tracer) + "\nCoreDumping:\t" + (dumping ? "1" : "0") + "\nThreads:\t9\n";
}

void Gone() { fake::files.clear(); }

void RunUntil(long end) {
  for (;;) {
    size_t next = fake::tasks.size();
    for (size_t at = 0; at < fake::tasks.size(); ++at)
      if (fake::tasks[at].at <= end && (next == fake::tasks.size() || fake::tasks[at].at < fake::tasks[next].at)) next = at;
    if (next == fake::tasks.size()) break;
    fake::Task task = fake::tasks[next];
    fake::tasks.erase(fake::tasks.begin() + next);
    if (task.at > fake::now) fake::now = task.at;
    task.run();
  }
  fake::now = end;
}

int main(int, char** argv) {
  const std::string name = argv[1];
  content::RenderProcessHost process;
  content::RenderWidgetHost widget{&process};
  HungPagesTableModel model{&widget};
  HungRendererDialogView dialog{&model};
  Page("5000", false);
  if (name == "waits-for-the-choice") {
    Page("5000", true);
    RunUntil(60000);
  } else if (name == "dead") {
    Page("5000", true);
    dialog.ForceCrashHungRenderer();
    RunUntil(60000);
  } else if (name == "stuck-then-dumping") {
    dialog.ForceCrashHungRenderer();
    RunUntil(1100);
    Page("5000", false, 88);
    RunUntil(3100);
    Page("5000", true);
    RunUntil(60000);
  } else if (name == "stuck") {
    dialog.ForceCrashHungRenderer();
    RunUntil(60000);
  } else if (name == "slow-report") {
    dialog.ForceCrashHungRenderer();
    RunUntil(1100);
    Page("5000", false, 88);
    RunUntil(12100);
    Page("5000", true);
    RunUntil(60000);
  } else if (name == "traced-forever") {
    Page("5000", false, 88);
    dialog.ForceCrashHungRenderer();
    RunUntil(60000);
  } else if (name == "ended-in-time") {
    dialog.ForceCrashHungRenderer();
    RunUntil(2100);
    Gone();
    RunUntil(60000);
  } else if (name == "ended-before-the-first-look") {
    dialog.ForceCrashHungRenderer();
    Gone();
    RunUntil(60000);
  } else if (name == "number-reused") {
    dialog.ForceCrashHungRenderer();
    RunUntil(2100);
    Page("5001", true);
    RunUntil(60000);
  } else if (name == "number-reused-between-the-reads") {
    dialog.ForceCrashHungRenderer();
    RunUntil(2100);
    Page("5000", true);
    const int seen = fake::reads;
    fake::before_read = [seen] { if (fake::reads == seen + 2) Page("5001", true); };
    RunUntil(60000);
  } else if (name == "no-process") {
    process.process.pid = 0;
    dialog.ForceCrashHungRenderer();
    RunUntil(60000);
  } else {
    return 2;
  }
  std::printf("crash=%d shutdown=%d resets=%d left=%zu kills=", process.crash_requests, process.shutdowns, dialog.resets, fake::tasks.size());
  for (const Kill& one : kills) std::printf("%d:%s@%ld ", one.pid, one.number == SIGKILL ? "KILL" : "other", one.at);
  std::printf("\n");
}
'''
ASKED = 'crash=1 shutdown=0 resets=1 left=0 kills='


def section():
    parts = re.split(r'(?m)^(?=--- a/)', PATCH.read_text())
    return next((part for part in parts if part.startswith(f'--- a/{FILE}\n')), None)


class ExitPageTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.compiler = shutil.which('clang++') or shutil.which('g++')
        if not cls.compiler or not shutil.which('patch'):
            raise unittest.SkipTest('needs a C++ compiler and patch')
        cls.folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.folder.cleanup)
        cls.root = pathlib.Path(cls.folder.name)
        cls.program = cls.build('patched', linux=1)

    @classmethod
    def build(cls, name, linux):
        folder = cls.root / name
        source = folder / FILE
        source.parent.mkdir(parents=True)
        source.write_text(BASE)
        if section():
            applied = subprocess.run(['patch', '--batch', '--forward', '-p1', '--fuzz=0', '-d', str(folder)], input=section(), text=True, capture_output=True, timeout=30)
            if applied.returncode:
                raise AssertionError(applied.stdout + applied.stderr)
        text = source.read_text()
        for header in re.findall(r'(?m)^#include "([^"]+)"', text):
            path = folder / header
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('#pragma once\n')
        (folder / 'stand_ins.h').write_text(STAND_INS)
        source.write_text('#include <signal.h>\n#include "stand_ins.h"\n' + text + CASES)
        program = folder / 'program'
        built = subprocess.run([cls.compiler, '-std=c++20', '-Wall', '-Werror', '-Wno-unused-function', f'-DLINUX_BUILD={linux}', '-I', str(folder), str(source), '-o', str(program)],
                               text=True, capture_output=True, timeout=120)
        if built.returncode:
            raise AssertionError(built.stderr)
        return program

    def run_case(self, name, program=None):
        ran = subprocess.run([str(program or self.program), name], text=True, capture_output=True, timeout=30)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        return ran.stdout.strip()

    def test_nothing_happens_before_the_person_chooses_exit_page(self):
        self.assertEqual(self.run_case('waits-for-the-choice'), 'crash=0 shutdown=0 resets=0 left=0 kills=')

    def test_a_dead_page_that_is_writing_its_core_dump_ends_at_once(self):
        self.assertEqual(self.run_case('dead'), f'{ASKED}41:KILL@0')

    def test_a_stuck_page_ends_when_its_core_dump_starts_after_the_crash_report(self):
        self.assertEqual(self.run_case('stuck-then-dumping'), f'{ASKED}41:KILL@3250')

    def test_a_page_that_is_only_stuck_ends_after_eight_seconds(self):
        self.assertEqual(self.run_case('stuck'), f'{ASKED}41:KILL@8000')

    def test_a_slow_crash_report_is_never_cut_off_by_the_eight_seconds(self):
        self.assertEqual(self.run_case('slow-report'), f'{ASKED}41:KILL@12250')
        self.assertEqual(self.run_case('traced-forever'), f'{ASKED}41:KILL@30000')

    def test_a_page_that_ends_in_time_is_left_alone(self):
        for name in ('ended-in-time', 'ended-before-the-first-look', 'no-process'):
            with self.subTest(name=name):
                self.assertEqual(self.run_case(name), ASKED)

    def test_another_process_with_the_same_number_is_never_hit(self):
        for name in ('number-reused', 'number-reused-between-the-reads'):
            with self.subTest(name=name):
                self.assertEqual(self.run_case(name), ASKED)

    def test_other_systems_keep_chromiums_own_exit(self):
        program = self.build('elsewhere', linux=0)
        self.assertEqual(self.run_case('dead', program), 'crash=0 shutdown=1 resets=1 left=0 kills=')


if __name__ == '__main__':
    unittest.main()
