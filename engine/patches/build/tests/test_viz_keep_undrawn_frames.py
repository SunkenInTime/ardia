from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
NAME = 'chromium-viz-keep-undrawn-frames.patch'
PATCH = REPO / 'engine/patches' / NAME
SERIES = REPO / 'engine/patches/series'
MANAGER = 'components/viz/service/frame_sinks/frame_sink_manager_impl.cc'
SUPPORT = 'components/viz/service/frame_sinks/compositor_frame_sink_support.cc'
HOST = 'components/viz/host/host_frame_sink_manager.cc'
WIDGET = 'content/browser/renderer_host/render_widget_host_impl.cc'

HARNESS = r'''#include <cassert>
#include <cstdio>
#include <functional>
#include <map>
#include <set>
#include <string>
#include <vector>

namespace base {
template <class T>
struct flat_set : std::set<T> {
  flat_set() = default;
  explicit flat_set(const std::vector<T>& v) : std::set<T>(v.begin(), v.end()) {}
};
}

using FrameSinkId = int;

struct Support {
  bool kept = false;
  int cleared = 0;
  void SetKeepUndrawnFrames(bool keep) {
    kept = keep;
    cleared += !keep;
  }
};

struct FrameSinkManagerImpl {
  std::map<FrameSinkId, Support*> support_map_;
  std::map<FrameSinkId, std::set<FrameSinkId>> children_;
  base::flat_set<FrameSinkId> frame_sink_ids_kept_undrawn_;

  Support* GetFrameSinkForId(FrameSinkId id) {
    auto it = support_map_.find(id);
    return it == support_map_.end() ? nullptr : it->second;
  }
  void RecurseChildren(FrameSinkId id, std::function<void(const FrameSinkId&)> f) {
    f(id);
    for (FrameSinkId child : children_[id]) RecurseChildren(child, f);
  }
  void KeepUndrawnFrames(const std::vector<FrameSinkId>& ids);
  void ApplyKeptUndrawnFrames();
};

@BODY@

constexpr int kSinks = 3;

struct World {
  Support sinks[kSinks];
  bool alive[kSinks] = {};
  int parent[kSinks] = {-1, -1, -1};
  std::vector<FrameSinkId> named;
  FrameSinkManagerImpl viz;

  bool Above(int id, int top) const {
    for (; id >= 0; id = parent[id])
      if (id == top) return true;
    return false;
  }

  bool Step(int step) {
    if (step < 8) {
      named.clear();
      for (int i = 0; i < kSinks; ++i)
        if (step & (1 << i)) named.push_back(i);
      for (Support& sink : sinks) sink.cleared = 0;
      viz.KeepUndrawnFrames(named);
      for (int i = 0; i < kSinks; ++i) {
        if (sinks[i].cleared != alive[i]) {
          std::printf("naming %zu sinks cleared sink %d %d times\n", named.size(), i, sinks[i].cleared);
          std::exit(1);
        }
      }
      return true;
    }
    step -= 8;
    if (step < kSinks) {
      if (alive[step]) {
        alive[step] = false;
        viz.support_map_.erase(step);
      } else {
        alive[step] = true;
        sinks[step] = Support();
        viz.support_map_[step] = &sinks[step];
        viz.ApplyKeptUndrawnFrames();
      }
      return true;
    }
    step -= kSinks;
    const int child = step / kSinks, top = step % kSinks;
    if (child == top) return false;
    if (parent[child] == top) {
      parent[child] = -1;
      viz.children_[top].erase(child);
    } else {
      if (parent[child] >= 0 || Above(top, child)) return false;
      parent[child] = top;
      viz.children_[top].insert(child);
    }
    viz.ApplyKeptUndrawnFrames();
    return true;
  }

  void Check() const {
    for (int i = 0; i < kSinks; ++i) {
      if (!alive[i]) continue;
      bool wanted = false;
      for (int top : named) wanted |= Above(i, top);
      if (sinks[i].kept != wanted) {
        std::printf("sink %d kept=%d wanted=%d\n", i, sinks[i].kept, wanted);
        std::exit(1);
      }
    }
  }
};

constexpr int kSteps = 8 + kSinks + kSinks * kSinks;
long walked = 0;

void Walk(std::vector<int>& path, int left) {
  World world;
  for (int step : path)
    if (!world.Step(step)) return;
  world.Check();
  ++walked;
  if (!left) return;
  for (int step = 0; step < kSteps; ++step) {
    path.push_back(step);
    Walk(path, left - 1);
    path.pop_back();
  }
}

int main() {
  std::vector<int> path;
  Walk(path, 5);
  std::printf("ok %ld\n", walked);
}
'''


def sections():
    text = PATCH.read_text()
    out = {}
    for part in text.split('diff --git a/')[1:]:
        name = part.split(' ', 1)[0]
        out[name] = part
    return out


def added(section):
    return '\n'.join(line[1:] for line in section.splitlines() if line.startswith('+') and not line.startswith('+++'))


class KeepUndrawnFrames(unittest.TestCase):
    def test_the_patch_is_in_the_series_for_every_platform(self):
        self.assertIn(f'chromium {NAME}', SERIES.read_text().splitlines())

    def test_only_the_undrawn_limit_is_lifted(self):
        support = sections()[SUPPORT]
        removed = [line for line in support.splitlines() if line.startswith('-') and not line.startswith('---')]
        self.assertEqual(removed, ['-        can_throttle_if_unresponsive_or_excessive &&'])
        self.assertEqual(added(support).split(), '!keep_undrawn_frames_ && can_throttle_if_unresponsive_or_excessive &&'.split())

    def test_the_browser_sends_the_set_again_after_the_gpu_process_restarts(self):
        host = sections()[HOST]
        self.assertEqual(host.count('+    frame_sink_manager_->KeepUndrawnFrames('), 2)
        restart = host[host.index('data.children'):] if 'data.children' in host else host[host.index('@@', host.index('frame_sink_ids_kept_undrawn_ = ids')):]
        self.assertIn('+    frame_sink_manager_->KeepUndrawnFrames(frame_sink_ids_kept_undrawn_);', restart)

    def test_only_a_named_page_is_captured_without_waiting_for_a_presented_frame(self):
        self.assertIn('return std::ranges::contains(frame_sink_ids_kept_undrawn_, id);', added(sections()[HOST]))
        self.assertEqual(' '.join(added(sections()[WIDGET]).split()),
                         'if (GetHostFrameSinkManager()->KeepsUndrawnFrames(frame_sink_id_) || '
                         'base::FeatureList::IsEnabled(features::kCDPScreenshotNewSurface)) {')

    def test_every_hierarchy_change_applies_the_set(self):
        body = added(sections()[MANAGER])
        head = body[:body.index('void FrameSinkManagerImpl::KeepUndrawnFrames(')]
        self.assertEqual(head.count('ApplyKeptUndrawnFrames();'), 3)

    @unittest.skipUnless(shutil.which('c++'), 'needs a C++ compiler')
    def test_a_sink_is_exempt_exactly_while_it_or_a_parent_is_named(self):
        body = added(sections()[MANAGER])
        body = body[body.index('void FrameSinkManagerImpl::KeepUndrawnFrames('):]
        with tempfile.TemporaryDirectory() as scratch:
            source = Path(scratch, 'kept.cc')
            source.write_text(HARNESS.replace('@BODY@', body))
            binary = Path(scratch, 'kept')
            built = subprocess.run(['c++', '-std=c++20', '-O1', str(source), '-o', str(binary)], capture_output=True, text=True)
            self.assertEqual(built.returncode, 0, built.stderr)
            ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=300)
            self.assertEqual(ran.returncode, 0, ran.stdout)
            self.assertRegex(ran.stdout, r'^ok \d{5,}')


if __name__ == '__main__':
    unittest.main()
