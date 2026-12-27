from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
PATCH = REPO / 'engine/patches/chromium-hosted-link-preview.patch'

FIXTURE = r"""
#include <cassert>
#include <memory>
#include <string>

struct GURL {
  std::string text;
  bool is_empty() const { return text.empty(); }
};
struct Size {
  bool IsEmpty() const { return false; }
};
struct Popup {
  bool visible = false;
  bool IsVisible() const { return visible; }
};
struct StatusView {
  enum class BubbleState { kHidden, kPreFadeIn, kFadingIn, kShown, kPreFadeOut, kFadingOut };
  Popup* popup;
  BubbleState state = BubbleState::kHidden;
  int hides = 0;
  std::string shown;
  BubbleState GetState() const { return state; }
  void HideInstantly() {
    ++hides;
    state = BubbleState::kHidden;
    popup->visible = false;
  }
  void AnimateForText(const std::string& text) {
    if (text.empty()) {
      if (state == BubbleState::kShown) state = BubbleState::kPreFadeOut;
      return;
    }
    shown = text;
    if (state == BubbleState::kHidden) {
      popup->visible = true;
      state = BubbleState::kPreFadeIn;
    } else if (state == BubbleState::kPreFadeOut) {
      state = BubbleState::kShown;
    } else if (state == BubbleState::kFadingOut) {
      state = BubbleState::kFadingIn;
    }
  }
};
struct Expander {
  bool running = false;
  void Stop() { running = false; }
};
struct StatusBubbleViews {
  GURL url_;
  Size size_;
  std::string status_text_;
  std::unique_ptr<Popup> popup_;
  std::unique_ptr<StatusView> view_;
  std::unique_ptr<Expander> expand_view_;
  bool page_visible = true;
  bool expand_timer = false;
  void CancelExpandTimer() { expand_timer = false; }
  bool IsFrameVisible() const { return page_visible; }
  void InitPopup() {
    if (popup_) return;
    popup_ = std::make_unique<Popup>();
    view_ = std::make_unique<StatusView>(popup_.get());
    expand_view_ = std::make_unique<Expander>();
  }
  void HidePage() {
    page_visible = false;
    popup_->visible = false;
  }
  void SetStatus(const std::string& status_text);
  void SetURL(const GURL& url);
};

@SET_STATUS@
  InitPopup();
  view_->AnimateForText(status_text_);
}

@SET_URL@
  if (IsFrameVisible()) view_->AnimateForText(url.is_empty() ? status_text_ : url.text);
}

int main() {
  using State = StatusView::BubbleState;
  const GURL link{"https://example.test/"};
  const GURL none;
  for (State left : {State::kPreFadeIn, State::kFadingIn, State::kShown, State::kPreFadeOut, State::kFadingOut}) {
    for (bool told_while_hidden : {false, true}) {
      StatusBubbleViews bubble;
      bubble.SetURL(none);
      assert(!bubble.popup_);
      bubble.SetURL(link);
      assert(bubble.popup_->visible && bubble.view_->hides == 0);
      bubble.view_->state = left;
      bubble.expand_timer = bubble.expand_view_->running = true;
      bubble.HidePage();
      if (told_while_hidden) {
        bubble.SetURL(none);
        assert(bubble.view_->state == State::kHidden && !bubble.popup_->visible);
      }
      bubble.page_visible = true;
      bubble.SetURL(link);
      assert(bubble.popup_->visible && bubble.view_->state == State::kPreFadeIn);
      assert(bubble.view_->hides == 1);
      assert(!bubble.expand_timer && !bubble.expand_view_->running);
    }
    StatusBubbleViews stays;
    stays.SetURL(link);
    stays.view_->state = left;
    stays.SetURL(link);
    assert(stays.popup_->visible && stays.view_->hides == 0);
  }
  StatusBubbleViews loading;
  loading.SetStatus("Waiting");
  assert(loading.view_->shown == "Waiting");
  loading.HidePage();
  loading.SetStatus("Still waiting");
  assert(loading.status_text_ == "Waiting");
  loading.SetStatus("");
  loading.page_visible = true;
  loading.SetURL(link);
  loading.SetURL(none);
  assert(loading.view_->shown == link.text);
}
"""


class HostedLinkPreviewTests(unittest.TestCase):
    def test_an_address_shows_again_and_an_old_message_does_not_after_the_page_was_hidden(self):
        compiler = shutil.which('c++') or shutil.which('clang++')
        self.assertIsNotNone(compiler, 'needs a C++ compiler')
        after = '\n'.join('' if not line else line[1:] for line in PATCH.read_text().splitlines()
                          if (not line or line.startswith((' ', '+'))) and not line.startswith('+++'))

        def function(name, end):
            start = after.index(f'void StatusBubbleViews::{name}(')
            return after[start:after.index(end, start)]

        set_status = function('SetStatus', '  status_text_ = status_text;\n') + '  status_text_ = status_text;'
        set_url = function('SetURL', '  // If we want to clear a displayed URL')
        source = FIXTURE.replace('@SET_STATUS@', set_status.replace('std::u16string', 'std::string'))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'link_preview.cc'
            path.write_text(source.replace('@SET_URL@', set_url))
            binary = Path(directory) / 'link_preview'
            subprocess.run([compiler, '-std=c++20', '-UNDEBUG', path, '-o', binary], check=True)
            subprocess.run([binary], check=True)


if __name__ == '__main__':
    unittest.main()
