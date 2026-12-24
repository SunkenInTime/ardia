import pathlib
import shutil
import subprocess
import tempfile
import unittest

PATCHES = pathlib.Path(__file__).resolve().parents[2]
VIEW = 'chrome/browser/ui/views/webid/fedcm_account_selection_view_desktop'

STEP3_SOURCE = r'''std::unique_ptr<views::Widget> FedCmAccountSelectionView::CreateDialogWidget() {
  std::unique_ptr<views::Widget> dialog_widget;
  CHECK(account_selection_view_);
  if (dialog_type_ == DialogType::BUBBLE) {
    widget_delegate_ = std::make_unique<AccountSelectionBubbleDelegate>(
        base::WrapUnique(views::AsViewClass<AccountSelectionBubbleView>(
            parked_dialog_view_.release())),
        GetAnchorView());
    dialog_widget =
        base::WrapUnique(views::BubbleDialogDelegate::CreateBubbleDeprecated(
            widget_delegate_.get()->AsBubbleDialogDelegate(),
            views::Widget::InitParams::CLIENT_OWNS_WIDGET));
  } else {
    // Create and show the dialog widget. This is functionally a tab-modal
    // dialog.
    widget_delegate_ = std::make_unique<AccountSelectionModalDelegate>(
        base::WrapUnique(views::AsViewClass<AccountSelectionModalView>(
            parked_dialog_view_.release())));
    gfx::NativeWindow top_level_native_window =
        web_contents()->GetTopLevelNativeWindow();
    views::Widget* top_level_widget =
        views::Widget::GetWidgetForNativeWindow(top_level_native_window);
    dialog_widget = base::WrapUnique(views::DialogDelegate::CreateDialogWidget(
        widget_delegate_.get()->AsDialogDelegate(),
        /*context=*/gfx::NativeWindow(),
        /*parent=*/top_level_widget->GetNativeView()));
  }

  extensions::SecurityDialogTracker::GetInstance()->AddSecurityDialog(
      dialog_widget.get());
  pip_occlusion_observation_ =
      std::make_unique<ScopedPictureInPictureOcclusionObservation>(this);
  pip_occlusion_observation_->Observe(dialog_widget.get());
  return dialog_widget;
}

void FedCmAccountSelectionView::PrimaryMainFrameWasResized(bool width_changed) {
  UpdateDialogVisibilityAndPosition();
}

void FedCmAccountSelectionView::HideDialogWidget() {
  UpdateDialogVisibility(false);
  scoped_ignore_input_events_.reset();

void FedCmAccountSelectionView::ShouldShowDialog(bool& should_show) {
  if (!can_show_ui_) {
    should_show = false;
    return;
  }

  if (dialog_type_ == DialogType::BUBBLE) {
    should_show = false;
    return;
  }
}

content::WebContents* FedCmAccountSelectionView::ShowPopupWindow(
'''

STEP3_HEADER = r'''      blink::mojom::RpMode rp_mode,
      content::IdentityRequestDialogController::ShownModalAsyncCallback
          on_shown_async) override;
  void CloseModalDialog() override;
  void PrimaryMainFrameWasResized(bool width_changed) override;

  // views::WidgetObserver:
  void OnWidgetVisibilityChanged(views::Widget* widget, bool visible) override;

'''

STUBS = r'''
#include <cstdio>
#include <memory>
#define CHECK(x) (void)(x)

namespace gfx { struct Window; using NativeWindow = Window*; }
namespace content { enum class Visibility { HIDDEN, OCCLUDED, VISIBLE }; struct WebContents; }
namespace views {
struct Widget {
  struct InitParams { enum Ownership { CLIENT_OWNS_WIDGET }; };
  static Widget* GetWidgetForNativeWindow(gfx::NativeWindow window);
  void* GetNativeView() { return nullptr; }
};
struct View {
  Widget* widget = nullptr;
  Widget* GetWidget() { return widget; }
  virtual ~View() = default;
};
template <class T> T* AsViewClass(View* view) { return static_cast<T*>(view); }
struct BubbleDialogDelegate {
  View* anchor_view = nullptr;
  Widget* anchor_widget = nullptr;
  void SetAnchorWidget(Widget* widget) { anchor_widget = widget; anchor_view = nullptr; }
  static Widget* CreateBubbleDeprecated(BubbleDialogDelegate*, Widget::InitParams::Ownership) { return new Widget; }
};
struct DialogDelegate {
  static Widget* CreateDialogWidget(DialogDelegate*, gfx::NativeWindow, void*) { return new Widget; }
};
struct WidgetDelegate {
  virtual ~WidgetDelegate() = default;
  virtual BubbleDialogDelegate* AsBubbleDialogDelegate() { return nullptr; }
  virtual DialogDelegate* AsDialogDelegate() { return nullptr; }
};
}
namespace gfx { struct Window { views::Widget* widget; }; }
views::Widget* views::Widget::GetWidgetForNativeWindow(gfx::NativeWindow window) { return window->widget; }
namespace base { template <class T> std::unique_ptr<T> WrapUnique(T* p) { return std::unique_ptr<T>(p); } }

struct AccountSelectionBubbleView : views::View {};
struct AccountSelectionModalView : views::View {};
struct AccountSelectionBubbleDelegate : views::WidgetDelegate, views::BubbleDialogDelegate {
  AccountSelectionBubbleDelegate(std::unique_ptr<AccountSelectionBubbleView>, views::View* view) { anchor_view = view; }
  views::BubbleDialogDelegate* AsBubbleDialogDelegate() override { return this; }
};
struct AccountSelectionModalDelegate : views::WidgetDelegate, views::DialogDelegate {
  explicit AccountSelectionModalDelegate(std::unique_ptr<AccountSelectionModalView>) {}
  views::DialogDelegate* AsDialogDelegate() override { return this; }
};
namespace extensions {
struct SecurityDialogTracker {
  static SecurityDialogTracker* GetInstance() { static SecurityDialogTracker tracker; return &tracker; }
  void AddSecurityDialog(views::Widget*) {}
};
}
struct ScopedPictureInPictureOcclusionObservation {
  template <class T> explicit ScopedPictureInPictureOcclusionObservation(T*) {}
  void Observe(views::Widget*) {}
};
struct BrowserWindowInterface { views::Widget* primary; };
struct BrowserElementsViews {
  views::Widget* primary;
  static BrowserElementsViews* From(BrowserWindowInterface* window) {
    static BrowserElementsViews elements;
    elements.primary = window->primary;
    return &elements;
  }
  views::Widget* GetPrimaryWindowWidget() { return primary; }
};
namespace tabs {
struct TabInterface {
  BrowserWindowInterface* window = nullptr;
  bool activated = true;
  bool CanShowModalUI() { return true; }
  bool IsActivated() { return activated; }
  BrowserWindowInterface* GetBrowserWindowInterface() { return window; }
};
}
namespace content {
struct WebContents {
  gfx::NativeWindow window = nullptr;
  Visibility visibility = Visibility::VISIBLE;
  gfx::NativeWindow GetTopLevelNativeWindow() { return window; }
  Visibility GetVisibility() { return visibility; }
};
}

struct FedCmAccountSelectionView {
  enum class DialogType { BUBBLE, MODAL };
  DialogType dialog_type_ = DialogType::BUBBLE;
  bool can_show_ui_ = true;
  bool fits = true;
  bool popup_window_ = false;
  bool hide_dialog_widget_after_idp_login_popup_ = false;
  bool managed = true;
  int revisions = 0;
  int creations = 0;
  tabs::TabInterface* tab_ = nullptr;
  content::WebContents* contents = nullptr;
  views::View* anchor = nullptr;
  std::unique_ptr<views::View> account_selection_view_ = std::make_unique<views::View>();
  std::unique_ptr<views::View> parked_dialog_view_ = std::make_unique<AccountSelectionBubbleView>();
  std::unique_ptr<views::WidgetDelegate> widget_delegate_;
  std::unique_ptr<views::Widget> dialog_widget_;
  std::unique_ptr<ScopedPictureInPictureOcclusionObservation> pip_occlusion_observation_;

  content::WebContents* web_contents() { return contents; }
  views::View* GetAnchorView() { return anchor; }
  bool CanFitInWebContents() { return fits; }
  bool IsDialogManaged(views::Widget*) { return managed; }
  void UpdateDialogVisibility(bool) { ++revisions; }
  void UpdateDialogVisibilityAndPosition() { ++creations; }
  std::unique_ptr<views::Widget> CreateDialogWidget();
  void ShouldShowDialog(bool& should_show);
  void OnVisibilityChanged(content::Visibility visibility);
};
'''

MAIN = r'''
static int failures = 0;
static void expect(bool ok, const char* what) {
  if (!ok) {
    std::fprintf(stderr, "FAILED: %s\n", what);
    ++failures;
  }
}

static bool shown(FedCmAccountSelectionView& view) {
  bool should_show = true;
  view.ShouldShowDialog(should_show);
  return should_show;
}

int main() {
  views::Widget page_window_widget, hidden_window_widget;
  gfx::Window page_window{&page_window_widget};
  BrowserWindowInterface browser{&page_window_widget}, companion{&hidden_window_widget};
  tabs::TabInterface tab;
  tab.window = &browser;
  content::WebContents contents;
  contents.window = &page_window;
  FedCmAccountSelectionView view;
  view.tab_ = &tab;
  view.contents = &contents;

  expect(shown(view), "the passive sign-in prompt is never shown over a visible page");
  view.fits = false;
  expect(!shown(view), "a prompt that cannot fit is shown");
  view.fits = true;
  view.popup_window_ = true;
  expect(!shown(view), "the prompt covers the provider's sign-in popup");
  view.popup_window_ = false;
  contents.visibility = content::Visibility::HIDDEN;
  expect(!shown(view), "the prompt stays up after its page is hidden");
  contents.visibility = content::Visibility::OCCLUDED;
  expect(shown(view) || view.popup_window_, "a covered window loses its prompt");
  contents.visibility = content::Visibility::VISIBLE;

  auto anchoring = [&](views::View* anchor, BrowserWindowInterface* window) {
    view.anchor = anchor;
    tab.window = window;
    view.parked_dialog_view_ = std::make_unique<AccountSelectionBubbleView>();
    view.CreateDialogWidget();
    return view.widget_delegate_->AsBubbleDialogDelegate();
  };
  auto* bubble = anchoring(nullptr, &browser);
  expect(bubble->anchor_widget == &page_window_widget, "with no toolbar view the prompt has no parent window");
  views::View hidden_anchor;
  hidden_anchor.widget = &hidden_window_widget;
  bubble = anchoring(&hidden_anchor, &companion);
  expect(!bubble->anchor_view && bubble->anchor_widget == &page_window_widget,
         "another profile's prompt is parented to its hidden window");
  views::View visible_anchor;
  visible_anchor.widget = &page_window_widget;
  bubble = anchoring(&visible_anchor, &browser);
  expect(bubble->anchor_view == &visible_anchor, "Chrome's own anchor view is dropped");

#ifdef HAS_VISIBILITY_CHANGED
  view.dialog_widget_ = std::make_unique<views::Widget>();
  view.OnVisibilityChanged(content::Visibility::HIDDEN);
  expect(view.revisions == 1, "hiding the page does not re-check the prompt");
  view.managed = false;
  view.dialog_widget_.reset();
  view.OnVisibilityChanged(content::Visibility::VISIBLE);
  expect(view.creations == 1, "a prompt that arrived while the page was hidden never appears");
  tab.activated = false;
  view.OnVisibilityChanged(content::Visibility::VISIBLE);
  expect(view.creations == 1, "a background tab's prompt disturbs the front tab's dialog");
#else
  expect(false, "the prompt does not follow its page being hidden or shown");
#endif
  return failures ? 1 : 0;
}
'''


def function(source, signature):
    start = source.find(signature)
    return source[start:source.index('\n}\n', start) + 3] if start >= 0 else ''


def series_patches():
    for line in (PATCHES / 'series').read_text().splitlines():
        fields = line.split()
        if fields[:1] == ['chromium'] and VIEW in (PATCHES / fields[1]).read_text():
            yield PATCHES / fields[1]


@unittest.skipUnless(shutil.which('clang++') and shutil.which('git'), 'requires clang++ and git')
class FedCmSignInPromptTests(unittest.TestCase):
    def test_the_passive_prompt_shows_in_the_window_that_holds_its_page(self):
        with tempfile.TemporaryDirectory(prefix='ardia-fedcm-') as directory:
            root = pathlib.Path(directory)
            (root / VIEW).parent.mkdir(parents=True)
            (root / f'{VIEW}.cc').write_text(STEP3_SOURCE)
            (root / f'{VIEW}.h').write_text(STEP3_HEADER)
            for patch in series_patches():
                subprocess.run(['git', 'apply', f'--include={VIEW}.*', str(patch)], cwd=root,
                               check=True)
            source = (root / f'{VIEW}.cc').read_text()
            visibility = function(source, 'void FedCmAccountSelectionView::OnVisibilityChanged(')
            program = STUBS + ''.join(function(source, signature) for signature in (
                'std::unique_ptr<views::Widget> FedCmAccountSelectionView::CreateDialogWidget(',
                'void FedCmAccountSelectionView::ShouldShowDialog(')) + visibility
            if visibility:
                program = '#define HAS_VISIBILITY_CHANGED\n' + program
            (root / 'prompt.cc').write_text(program + MAIN)
            subprocess.run(['clang++', '-std=c++20', str(root / 'prompt.cc'), '-o', str(root / 'prompt')], check=True)
            ran = subprocess.run([str(root / 'prompt')], capture_output=True, text=True, timeout=30)
            self.assertEqual(ran.returncode, 0, ran.stderr)


if __name__ == '__main__':
    unittest.main()
