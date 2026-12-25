#include "chrome/browser/ardia/ac_pip_captions.h"

#include <algorithm>
#include <optional>
#include <utility>
#include <vector>

#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/time/time.h"
#include "build/build_config.h"
#include "content/public/browser/web_contents.h"
#include "third_party/skia/include/core/SkColor.h"
#include "ui/compositor/layer.h"
#include "ui/gfx/animation/animation.h"
#include "ui/gfx/animation/tween.h"
#include "ui/gfx/font.h"
#include "ui/gfx/font_list.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"
#include "ui/gfx/geometry/transform.h"
#include "ui/gfx/geometry/vector2d.h"
#include "ui/gfx/shadow_value.h"
#include "ui/gfx/text_constants.h"
#include "ui/views/animation/animation_builder.h"
#include "ui/views/background.h"
#include "ui/views/controls/label.h"
#include "ui/views/view.h"
#include "ui/views/view_class_properties.h"

namespace {

using ardia_pip_captions::Controls;
using ardia_pip_captions::Style;
using ardia_pip_captions::Weight;

constexpr base::TimeDelta kSlide = base::Milliseconds(160);

Style& TheStyle() {
  static base::NoDestructor<Style> style;
  return *style;
}

gfx::Font::Weight FontWeight(Weight weight) {
  switch (weight) {
    case Weight::kRegular:
      return gfx::Font::Weight::NORMAL;
    case Weight::kMedium:
      return gfx::Font::Weight::MEDIUM;
    case Weight::kBold:
      return gfx::Font::Weight::BOLD;
  }
}

Controls ControlsIn(int height) {
#if BUILDFLAG(IS_WIN)
  return ardia_pip_captions::ChromeControls(height);
#else
  return ardia_pip_captions::ArdiaControls(height);
#endif
}

class CaptionsView : public views::View {
 public:
  static std::vector<raw_ptr<CaptionsView>>& All() {
    static base::NoDestructor<std::vector<raw_ptr<CaptionsView>>> all;
    return *all;
  }

  explicit CaptionsView(content::WebContents* contents)
      : contents_(contents ? contents->GetWeakPtr()
                           : base::WeakPtr<content::WebContents>()) {
    SetPaintToLayer();
    layer()->SetFillsBoundsOpaquely(false);
    layer()->SetName("ArdiaPipCaptions");
    SetCanProcessEventsWithinSubtree(false);
    bubble_ = AddChildView(std::make_unique<views::View>());
    label_ = bubble_->AddChildView(std::make_unique<views::Label>());
    label_->SetMultiLine(true);
    label_->SetAutoColorReadabilityEnabled(false);
    label_->SetSubpixelRenderingEnabled(false);
    label_->SetEnabledColor(SK_ColorWHITE);
    label_->SetHorizontalAlignment(gfx::ALIGN_CENTER);
    label_->SetVerticalAlignment(gfx::ALIGN_TOP);
    bubble_->SetVisible(false);
    All().push_back(this);
  }
  CaptionsView(const CaptionsView&) = delete;
  CaptionsView& operator=(const CaptionsView&) = delete;
  ~CaptionsView() override { std::erase(All(), this); }

  bool Shows(const content::WebContents* contents) const {
    return contents && contents_.get() == contents;
  }

  void SetText(const std::u16string& text) {
    if (text == label_->GetText()) {
      return;
    }
    label_->SetText(text);
    Arrange(false);
  }

  void Place(const gfx::Size& window, bool controls_visible) {
    const bool moved_only =
        window == window_ && controls_visible != controls_visible_;
    if (window == window_ && !moved_only) {
      return;
    }
    window_ = window;
    controls_visible_ = controls_visible;
    SetBoundsRect(gfx::Rect(window));
    Arrange(moved_only);
  }

  void Restyle() { Arrange(false); }

 private:
  void Arrange(bool slide) {
    const Style& style = TheStyle();
    const std::optional<int> earlier =
        bubble_->GetVisible() ? std::optional<int>(bubble_->y()) : std::nullopt;
    const int height = window_.height();
    const int font_pixels = ardia_pip_captions::FontPixels(
        window_.width(), height, style.size);
    if (label_->GetText().empty() || window_.IsEmpty()) {
      Clear();
      return;
    }
    const gfx::FontList base;
    label_->SetFontList(base.Derive(font_pixels - base.GetFontSize(),
                                    gfx::Font::NORMAL,
                                    FontWeight(style.weight)));
    const int pad_x = ardia_pip_captions::PadX(font_pixels);
    const int pad_y = ardia_pip_captions::PadY(font_pixels);
    const Controls controls = ControlsIn(height);
    const Controls* const shown = controls_visible_ ? &controls : nullptr;
    const int lines = ardia_pip_captions::LinesThatFit(
        style, height, label_->GetLineHeight(), pad_y, shown);
    if (lines == 0) {
      Clear();
      return;
    }
    label_->SetMaxLines(static_cast<size_t>(lines));
    const float shadow = std::max(0.0f, 1.0f - style.opacity / 50.0f);
    label_->SetShadows(
        shadow > 0
            ? gfx::ShadowValues{gfx::ShadowValue(
                  gfx::Vector2d(0, 1), 3,
                  SkColorSetA(SK_ColorBLACK,
                              static_cast<U8CPU>(shadow * 255)))}
            : gfx::ShadowValues());
    const int width = ardia_pip_captions::TextWidth(window_.width(), font_pixels);
    gfx::Size text =
        label_->GetPreferredSize(views::SizeBounds(width, views::SizeBound()));
    text.set_width(std::min(text.width(), width));
    const gfx::Size bubble(text.width() + 2 * pad_x, text.height() + 2 * pad_y);
    const int top = ardia_pip_captions::TopOf(style, height, bubble.height(),
                                              shown);
    label_->SetBoundsRect(gfx::Rect(gfx::Point(pad_x, pad_y), text));
    bubble_->SetBoundsRect(gfx::Rect(
        gfx::Point((window_.width() - bubble.width()) / 2, top), bubble));
    bubble_->SetBackground(views::CreateRoundedRectBackground(
        SkColorSetA(SK_ColorBLACK,
                    static_cast<U8CPU>(style.opacity * 255 / 100)),
        static_cast<float>(font_pixels) * 0.45f));
    bubble_->SetVisible(true);
    if (slide && earlier && *earlier != top) {
      Slide(*earlier - top);
    } else {
      Settle();
    }
  }

  void Clear() {
    bubble_->SetVisible(false);
    Settle();
  }

  void Settle() {
    views::AnimationBuilder()
        .SetPreemptionStrategy(
            ui::LayerAnimator::IMMEDIATELY_SET_NEW_TARGET)
        .Once()
        .SetDuration(base::TimeDelta())
        .SetTransform(layer(), gfx::Transform());
  }

  void Slide(int from) {
    if (gfx::Animation::PrefersReducedMotion()) {
      Settle();
      return;
    }
    gfx::Transform start;
    start.Translate(0, from);
    views::AnimationBuilder()
        .SetPreemptionStrategy(
            ui::LayerAnimator::IMMEDIATELY_ANIMATE_TO_NEW_TARGET)
        .Once()
        .SetDuration(base::TimeDelta())
        .SetTransform(layer(), start)
        .Then()
        .SetDuration(kSlide)
        .SetTransform(layer(), gfx::Transform(), gfx::Tween::EASE_IN_OUT);
  }

  const base::WeakPtr<content::WebContents> contents_;
  raw_ptr<views::View> bubble_ = nullptr;
  raw_ptr<views::Label> label_ = nullptr;
  gfx::Size window_;
  bool controls_visible_ = false;
};

}

namespace ardia_pip_captions {

void SetStyle(const Style& style) {
  if (!Allowed(style) || style == TheStyle()) {
    return;
  }
  TheStyle() = style;
  for (CaptionsView* view : CaptionsView::All()) {
    view->Restyle();
  }
}

void SetText(content::WebContents* contents, const std::u16string& text) {
  for (CaptionsView* view : CaptionsView::All()) {
    if (view->Shows(contents)) {
      view->SetText(text);
    }
  }
}

}

std::unique_ptr<views::View> NewArdiaPipCaptions(
    content::WebContents* contents) {
  return std::make_unique<CaptionsView>(contents);
}

void PlaceArdiaPipCaptions(views::View* captions,
                           const gfx::Size& window,
                           bool controls_visible) {
  if (captions) {
    static_cast<CaptionsView*>(captions)->Place(window, controls_visible);
  }
}
