from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parent.parent
PATCH = ROOT.parents[4] / "patches/chromium-web-app-tab-without-click-stays-behind.patch"

HARNESS = r"""
#include <cstdio>
#include <initializer_list>

namespace ui::mojom {
enum class WindowOpenDisposition { kNewForegroundTab, kNewBackgroundTab, kNewWindow };
}

struct BrowserWindowInterface {
  enum Type { TYPE_NORMAL, TYPE_APP, TYPE_DEVTOOLS };
  Type type;
  Type GetType() const { return type; }
};

struct NavigateParams {
  enum class WindowAction { kNoAction, kShowWindow, kShowWindowInactive };
  WindowAction window_action;
  ui::mojom::WindowOpenDisposition disposition;
  BrowserWindowInterface* browser;
  bool user_gesture;
  bool original_user_gesture;
};

void Decide(NavigateParams* params, BrowserWindowInterface* source_browser) {
@CONDITION@
}

int main() {
  using Action = NavigateParams::WindowAction;
  using Open = ui::mojom::WindowOpenDisposition;
  using Browser = BrowserWindowInterface;
  int wrong = 0;
  int walked = 0;
  for (Action action : {Action::kNoAction, Action::kShowWindow, Action::kShowWindowInactive})
    for (Open open : {Open::kNewForegroundTab, Open::kNewBackgroundTab, Open::kNewWindow})
      for (int from = 0; from < 5; ++from)
        for (bool gesture : {false, true})
          for (bool original : {false, true}) {
            Browser target{Browser::TYPE_NORMAL};
            Browser sources[] = {{Browser::TYPE_NORMAL}, {Browser::TYPE_APP}, {Browser::TYPE_DEVTOOLS}};
            Browser* source = from < 3 ? &sources[from] : from == 3 ? &target : nullptr;
            NavigateParams params{action, open, &target, gesture, original};
            Decide(&params, source);
            const bool behind = action == Action::kShowWindow && open == Open::kNewForegroundTab &&
                                from == 1 && !(gesture && original);
            wrong += params.window_action != (behind ? Action::kShowWindowInactive : action);
            ++walked;
          }
  std::printf("%d wrong of %d\n", wrong, walked);
  return wrong || walked != 180;
}
"""


class WebAppTabWithoutClickTest(unittest.TestCase):
    def outcome(self, change=lambda condition: condition):
        added = [line[1:] for line in PATCH.read_text().splitlines()
                 if line.startswith("+") and not line.startswith("+++")]
        source = HARNESS.replace("@CONDITION@", change("\n".join(added)))
        with tempfile.TemporaryDirectory() as folder:
            file, binary = Path(folder) / "decide.cc", Path(folder) / "decide"
            file.write_text(source)
            subprocess.run(["c++", "-std=c++20", str(file), "-o", str(binary)], check=True)
            return subprocess.run([str(binary)], capture_output=True, text=True)

    def test_only_a_web_apps_tab_without_a_click_shows_its_window_inactive(self):
        result = self.outcome()
        self.assertEqual(result.returncode, 0, result.stdout)

    def test_each_part_of_the_condition_counts(self):
        for part in ("!params->user_gesture", "!params->original_user_gesture",
                     "source_browser->GetType() == BrowserWindowInterface::TYPE_APP"):
            with self.subTest(part=part):
                value = "false" if part.startswith("!") else "true"
                result = self.outcome(lambda text: text.replace(part, value, 1))
                self.assertNotEqual(result.returncode, 0, part)


if __name__ == "__main__":
    unittest.main()
