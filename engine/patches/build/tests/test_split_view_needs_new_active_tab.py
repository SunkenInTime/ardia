from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
NAME = 'chromium-split-view-needs-new-active-tab.patch'
COMPILER = shutil.which('clang++') or shutil.which('g++')
START = '  if (!Navigate(&params)) {'
END = 'void MultiContentsViewDelegateImpl::HandleTabDrop('

STUBS = r'''
#include <cassert>
#include <cstring>
#include <initializer_list>
#include <vector>
struct Tab {};
struct NavigateParams {};
enum class Outcome { kFailed, kActive, kBackground, kOtherWindow };
Outcome outcome;
struct MultiContentsDropTargetView {
  enum class DropSide { START, END, BOTTOM };
};
namespace split_tabs {
enum class SplitTabCreatedSource { kDragAndDropLink };
struct SplitTabVisualData {};
}
struct TabStrip {
  std::vector<Tab*> tabs;
  int active = 0;
  int splits = 0;
  bool paired_with_itself = false;
  Tab* GetActiveTab() { return tabs[active]; }
  void AddToNewSplit(std::initializer_list<int> indices, split_tabs::SplitTabVisualData,
                     split_tabs::SplitTabCreatedSource) {
    ++splits;
    paired_with_itself = *indices.begin() == active;
  }
};
Tab old_tab, new_tab, before, after;
TabStrip strip;
int insert_at;
bool Navigate(NavigateParams*) {
  if (outcome == Outcome::kFailed) return false;
  if (outcome == Outcome::kOtherWindow) return true;
  strip.tabs.insert(strip.tabs.begin() + insert_at, &new_tab);
  if (outcome == Outcome::kActive) {
    strip.active = insert_at;
  } else if (insert_at <= strip.active) {
    ++strip.active;
  }
  return true;
}
void Drop(MultiContentsDropTargetView::DropSide side) {
  TabStrip* tab_strip_model_ = &strip;
  [[maybe_unused]] Tab* active_tab = strip.GetActiveTab();
  const int new_tab_idx = strip.active + (side == MultiContentsDropTargetView::DropSide::START ? 0 : 1);
  insert_at = new_tab_idx;
  NavigateParams params;
  split_tabs::SplitTabVisualData split_data;
'''

REST = r'''
int main(int, char** argv) {
  using Side = MultiContentsDropTargetView::DropSide;
  const bool patched = !std::strcmp(argv[1], "patched");
  for (Side side : {Side::START, Side::END, Side::BOTTOM}) {
    for (Outcome next : {Outcome::kFailed, Outcome::kActive, Outcome::kBackground, Outcome::kOtherWindow}) {
      outcome = next;
      strip = TabStrip{{&before, &old_tab, &after}, 1};
      Drop(side);
      const bool opened = next == Outcome::kActive || next == Outcome::kBackground;
      assert(strip.tabs.size() == (opened ? 4u : 3u));
      if (next == Outcome::kActive) {
        assert(strip.splits == 1 && !strip.paired_with_itself && strip.GetActiveTab() == &new_tab);
      } else {
        assert(strip.GetActiveTab() == &old_tab);
        assert(strip.splits == (!patched && next != Outcome::kFailed));
      }
      if (next == Outcome::kBackground) assert(strip.paired_with_itself == !patched);
    }
  }
}
'''


def function(sign):
    lines = [line[1:] for line in (REPO / 'engine/patches' / NAME).read_text().splitlines()
             if line.startswith((' ', sign)) and not line.startswith(('+++', '---'))]
    text = '\n'.join(lines)
    return text[text.index(START):text.index(END)]


class SplitViewNeedsNewActiveTabTests(unittest.TestCase):
    def test_every_engine_applies_it(self):
        self.assertIn(f'chromium {NAME}', (REPO / 'engine/patches/series').read_text().splitlines())
        self.assertIn(NAME, (REPO / 'scripts/windows/engine/accepted-patches.txt').read_text().splitlines())

    @unittest.skipUnless(COMPILER, 'needs a C++ compiler')
    def test_only_a_tab_that_became_active_gets_a_split_view(self):
        with tempfile.TemporaryDirectory(prefix='ardia-split-view-') as root:
            for name, sign in (('upstream', '-'), ('patched', '+')):
                with self.subTest(name):
                    source, binary = Path(root, f'{name}.cc'), Path(root, name)
                    source.write_text(STUBS + function(sign) + REST)
                    subprocess.run([COMPILER, '-std=c++20', '-Wall', '-Werror', str(source), '-o', str(binary)], check=True)
                    subprocess.run([str(binary), name], check=True, timeout=10)


if __name__ == '__main__':
    unittest.main()
