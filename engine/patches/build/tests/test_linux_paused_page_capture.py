from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
NAME = 'chromium-linux-paused-page-capture.patch'
PATCH = REPO / 'engine/patches' / NAME

FIXTURE = r"""
#include <cassert>

#define CHECK_GT(a, b, ...) assert((a) > (b))
struct Compositor {
  bool visible = true;
  int redraws = 0;
  void SetVisible(bool value) { visible = value; }
  bool IsVisible() const { return visible; }
  void ScheduleFullRedraw() { ++redraws; }
};
struct WindowTreeHostPlatform {
  void OnVideoCaptureLockCreated() {}
  void OnVideoCaptureLockDestroyed() {}
};
struct DesktopWindowTreeHostPlatform : WindowTreeHostPlatform {
  Compositor drawing;
  bool has_compositor = true;
  bool minimized = false;
  int video_capture_count_ = 0;
  bool page_paused_ = false;
  Compositor* compositor() { return has_compositor ? &drawing : nullptr; }
  bool IsMinimized() const { return minimized; }
  void SetPagePaused(bool paused);
  void OnVideoCaptureLockCreated();
  void OnVideoCaptureLockDestroyed();
};

@FUNCTIONS@

int main() {
  DesktopWindowTreeHostPlatform page;
  page.OnVideoCaptureLockCreated();
  page.OnVideoCaptureLockDestroyed();
  assert(page.drawing.visible);

  page.SetPagePaused(true);
  assert(!page.drawing.visible);
  page.OnVideoCaptureLockCreated();
  assert(page.drawing.visible);
  page.OnVideoCaptureLockCreated();
  page.OnVideoCaptureLockDestroyed();
  assert(page.drawing.visible);
  page.OnVideoCaptureLockDestroyed();
  assert(!page.drawing.visible);
  assert(page.drawing.redraws == 0);
  page.SetPagePaused(false);
  assert(page.drawing.visible && page.drawing.redraws == 1);
  page.SetPagePaused(false);
  assert(page.drawing.redraws == 1);

  page.OnVideoCaptureLockCreated();
  page.SetPagePaused(true);
  assert(page.drawing.visible);
  page.OnVideoCaptureLockDestroyed();
  assert(!page.drawing.visible);
  page.OnVideoCaptureLockCreated();
  page.SetPagePaused(false);
  page.OnVideoCaptureLockDestroyed();
  assert(page.drawing.visible);

  DesktopWindowTreeHostPlatform hidden;
  hidden.drawing.visible = false;
  hidden.SetPagePaused(true);
  hidden.SetPagePaused(false);
  assert(!hidden.drawing.visible && hidden.drawing.redraws == 0);

  DesktopWindowTreeHostPlatform closed;
  closed.has_compositor = false;
  closed.SetPagePaused(true);
  closed.OnVideoCaptureLockCreated();
  closed.OnVideoCaptureLockDestroyed();
}
"""


class LinuxPausedPageCaptureTests(unittest.TestCase):
    def test_only_linux_gets_the_patch(self):
        self.assertIn(f'chromium {NAME} linux', (REPO / 'engine/patches/series').read_text().splitlines())

    def test_a_paused_page_draws_only_while_something_captures_it(self):
        compiler = shutil.which('c++') or shutil.which('clang++')
        self.assertIsNotNone(compiler, 'needs a C++ compiler')
        after = '\n'.join(line[1:] for line in PATCH.read_text().splitlines()
                          if line.startswith((' ', '+')) and not line.startswith('+++'))
        start = after.index('void DesktopWindowTreeHostPlatform::SetPagePaused(')
        last = after.index('void DesktopWindowTreeHostPlatform::OnVideoCaptureLockDestroyed()')
        functions = after[start:after.index('\n}\n', last) + 3]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'paused_page.cc'
            path.write_text(FIXTURE.replace('@FUNCTIONS@', functions))
            binary = Path(directory) / 'paused_page'
            subprocess.run([compiler, '-std=c++20', '-UNDEBUG', path, '-o', binary], check=True)
            subprocess.run([binary], check=True)


if __name__ == '__main__':
    unittest.main()
