from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


CORE = Path(__file__).resolve().parents[3] / "engine/ardiacore/src/ardia/core"


class SilentPage(unittest.TestCase):
    def test_only_an_unanswered_exclusive_document_can_end(self):
        self.run_fixture(CASES)

    def test_two_silent_closes_complete_without_killing_the_shared_renderer(self):
        self.run_fixture(SHARED)

    def run_fixture(self, cases):
        source = (CORE / "ac_tab_bridge_leaving.mm").read_text()
        declarations = (CORE / "ac_browser.h").read_text()
        shown = next(line for line in declarations.splitlines() if "void LeaveQuestionShown()" in line)
        body = source[source.index("namespace ardiacore {"):]
        close = next(line for line in declarations.splitlines() if "void CloseAfterLeaveAsk()" in line)
        bridge = (CORE / "ac_tab_bridge.mm").read_text()
        unload = bridge[bridge.index("void TabBridge::StartUnload()"):bridge.index("void TabBridge::AskBeforeLeaving(")]
        program = STUBS.replace("QUESTION_SHOWN", shown).replace("DEFER_CLOSE", close)
        answer = bridge[bridge.index("void TabBridge::AnswerLeaveAsk(bool leave) {"):]
        cancel = answer[answer.index("{") + 1:answer.index("base::SingleThreadTaskRunner")]
        program = program.replace("CANCEL_DEADLINE", cancel)
        program += body + "namespace ardiacore {\n" + unload + "}\n" + cases
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "shutdown"
            compiler = shutil.which("clang++") or "g++"
            subprocess.run([compiler, "-std=c++20", "-Wall", "-Wextra", "-Werror",
                            "-x", "c++", "-", "-o", binary], input=program, text=True, check=True)
            subprocess.run([binary], check=True)


STUBS = r"""
#include <cassert>
#include <functional>
#include <optional>
#include <utility>
#include <vector>
#define FROM_HERE 0
#define DCHECK_CURRENTLY_ON(thread) static_assert(true)
namespace base {
struct TimeTicks { static int Now() { return 2; } };
struct OneShotTimer {
  std::function<void()> task;
  bool IsRunning() const { return !!task; }
  void Start(int, int delay, auto* receiver, auto method) {
    assert(delay == 2);
    task = [=] { (receiver->*method)(); };
  }
  void Stop() { task = {}; }
  void Fire() { if (task) std::exchange(task, {})(); }
};
auto BindOnce(auto method, auto* receiver, bool value) {
  return [=] { (receiver->*method)(value); };
}
struct SingleThreadTaskRunner {
  static SingleThreadTaskRunner* GetCurrentDefault() {
    static SingleThreadTaskRunner runner;
    return &runner;
  }
  std::vector<std::function<void()>> queue;
  void PostDelayedTask(int, auto task, int delay) {
    assert(delay == 2);
    queue.push_back(task);
  }
  void Advance() {
    for (auto task : std::exchange(queue, {})) task();
  }
};
}
namespace blink { struct DedicatedWorkerToken {}; }
namespace url { struct Origin {}; }
struct GURL {};
namespace content {
using ChildProcessId = int;
struct DedicatedWorkerCreator {};
struct DedicatedWorkerService {
  struct Observer {
    virtual ~Observer() = default;
    virtual void OnWorkerCreated(const blink::DedicatedWorkerToken&, ChildProcessId,
                                 const url::Origin&, DedicatedWorkerCreator) = 0;
    virtual void OnBeforeWorkerDestroyed(const blink::DedicatedWorkerToken&,
                                         DedicatedWorkerCreator) = 0;
    virtual void OnFinalResponseURLDetermined(const blink::DedicatedWorkerToken&, const GURL&) = 0;
  };
  int worker_host = 8;
  Observer* observer = nullptr;
  void AddObserver(Observer* o) { observer = o; }
  void EnumerateDedicatedWorkers(Observer* o) {
    assert(o == observer);
    o->OnWorkerCreated({}, worker_host, {}, {});
  }
  void RemoveObserver(Observer* o) { assert(o == observer); observer = nullptr; }
  DedicatedWorkerService* GetDedicatedWorkerService() { return this; }
};
struct RenderProcessHost;
struct RenderFrameHost {
  RenderProcessHost* host;
  RenderFrameHost* main = this;
  bool live = true;
  bool active = true;
  bool IsActive() { return active; }
  bool IsRenderFrameLive() { return live; }
  RenderFrameHost* GetMainFrame() { return main; }
  RenderProcessHost* GetProcess() { return host; }
};
struct RenderProcessHost {
  int id = 7;
  int pid = 192;
  std::vector<RenderFrameHost*> frames;
  DedicatedWorkerService workers;
  bool missing_partition = false, blocked = false, ready = true, disabled = false;
  bool shared_worker = false, pending_view = false, speculative = false;
  bool ended = false;
  bool IsReady() { return ready; }
  bool IsBlocked() { return blocked; }
  bool AreRefCountsDisabled() { return disabled; }
  int GetID() { return id; }
  int GetRenderFrameHostCount() { return frames.size() + speculative; }
  void ForEachRenderFrameHost(auto visit) { for (auto* frame : frames) visit(frame); }
  DedicatedWorkerService* GetStoragePartition() { return missing_partition ? nullptr : &workers; }
  bool FastShutdownIfPossible(int pages, bool skip_handlers) {
    assert(pages == 1 && skip_handlers && !workers.observer);
    return ended = !shared_worker && !pending_view;
  }
};
}
namespace ardiacore {
struct TabBridge {
  struct Document {
    content::RenderFrameHost* frame = nullptr;
    auto* AsRenderFrameHostIfValid() { return frame; }
  } leave_document_;
  int document_commits_ = 12, leave_deadline_ = 2;
  bool leave_answer_ = true;
  content::RenderFrameHost* primary = nullptr;
  auto* GetPrimaryMainFrame() { return primary; }
  auto* web_contents() { return this; }
  static constexpr int kCloseStepDeadline = 2;
  enum class CloseStep { kOpen, kUnloading };
  CloseStep close_step_ = CloseStep::kOpen;
  struct Factory {
    TabBridge* owner;
    auto* GetWeakPtr() { return owner; }
  } weak_factory_{this};
  bool close_after_leave_ask_ = false;
  std::optional<int> silent_close_document_;
  bool unloading = false, deleted = false;
  base::OneShotTimer silent_close_timer_;
  void ClosePage() { unloading = true; }
  void AnswerLeaveAsk(bool leave) {
    CANCEL_DEADLINE
    assert(!leave);
    leave_answer_ = false;
  }
  void StartUnload();
  void EnforceCloseDeadline(bool);
  void FinishSilentClose();
  DEFER_CLOSE
  QUESTION_SHOWN
  void EndSilentPage(int document);
};
void DeleteTabClosedByHost(TabBridge* tab) { tab->deleted = true; }
}
"""

CASES = r"""
int main() {
  using namespace content;
  for (unsigned mask = 0; mask < (1u << 17); ++mask) {
    RenderProcessHost original, recycled;
    recycled.id = 9;
    assert(original.pid == recycled.pid);
    RenderFrameHost page{&original}, child{&original, &page}, other{&original}, replacement{&recycled};
    original.frames = {&page, &child};
    recycled.frames = {&replacement};
    ardiacore::TabBridge bridge;
    bridge.leave_document_.frame = &page;
    bridge.primary = &page;
    if (mask & 1) bridge.leave_answer_ = false;
    if (mask & 2) bridge.LeaveQuestionShown();
    if (mask & 4) ++bridge.document_commits_;
    if (mask & 8) bridge.primary = &replacement;
    if (mask & 16) original.frames.push_back(&other);
    if (mask & 32) original.workers.worker_host = original.id;
    if (mask & 64) original.shared_worker = true;
    if (mask & 128) original.pending_view = true;
    if (mask & 256) original.speculative = true;
    if (mask & 512) original.blocked = true;
    if (mask & 1024) original.ready = false;
    if (mask & 2048) original.disabled = true;
    if (mask & 4096) original.missing_partition = true;
    if (mask & 8192) page.live = false;
    if (mask & 16384) child.active = false;
    if (mask & 32768) bridge.leave_document_.frame = nullptr;
    if (mask & 65536) ++bridge.leave_deadline_;
    bridge.EndSilentPage(12);
    assert(!recycled.ended);
    assert(original.ended == (mask == 0));
  }
}
"""


SHARED = r"""
int main() {
  using namespace content;
  for (unsigned mask = 0; mask < 1024; ++mask) {
    RenderProcessHost shared;
    RenderFrameHost a{&shared}, b{&shared}, replacement{&shared};
    shared.frames = {&a, &b};
    ardiacore::TabBridge first, second;
    first.leave_document_.frame = first.primary = &a;
    second.leave_document_.frame = second.primary = &b;
    if (mask & 1) first.CloseAfterLeaveAsk();
    if (!(mask & 2)) first.EndSilentPage(12);
    second.EndSilentPage(12);
    if (!(mask & 1) && !(mask & 128)) first.CloseAfterLeaveAsk();
    second.CloseAfterLeaveAsk();
    if (mask & 4) first.LeaveQuestionShown();
    if (mask & 8) {
      first.AnswerLeaveAsk(false);
      assert(!first.silent_close_timer_.IsRunning());
      assert(!first.silent_close_document_);
    }
    if (mask & 16) first.primary = &replacement;
    if (mask & 32) first.leave_document_.frame = nullptr;
    if (mask & 64) second.CloseAfterLeaveAsk();
    if (mask & 256) ++first.document_commits_;
    if (mask & 512) a.active = false;
    assert(!first.unloading && !second.unloading && !shared.ended);
    first.silent_close_timer_.Fire();
    second.silent_close_timer_.Fire();
    bool first_closing = (mask & 1) || !(mask & 128);
    bool both = first_closing && !(mask & (2 | 4 | 8 | 16 | 32 | 256 | 512));
    assert(second.unloading && !second.leave_answer_);
    assert(first.unloading == both);
    assert(!second.deleted && !first.deleted);
    base::SingleThreadTaskRunner::GetCurrentDefault()->Advance();
    assert(second.deleted && first.deleted == both);
    assert(!shared.ended);
  }
}
"""
