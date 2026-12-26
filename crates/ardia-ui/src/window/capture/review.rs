use std::sync::Arc;

use ardia_theme::tokens::{radius, shadow, space};
use gpui::{
    AnyElement, Context, ImageSource, KeyDownEvent, ObjectFit, RenderImage, SharedString, Window,
    div, img, prelude::*,
};

use super::adjust::{GRIP_REACH, Grip, HANDLES, Selection};
use super::model::{CaptureMsg, CapturePage, CapturePreview, CaptureRect, CaptureTo};
use super::overlay::RING;
use super::pane_points;
use crate::primitives::controls::{ButtonKind, CloseButton, IconButton, PushButton, spinner};
use crate::primitives::icons::Icon;
use crate::primitives::sheets::panel_surface;
use crate::primitives::tokens::typography::TextRole;
use crate::scale::px;
use crate::window::browser_window::BrowserWindowView;
use crate::window::chrome::Chrome;
use crate::window::layout::Rect;

pub const SELECT_HINT: &str = "Click or drag to select";
const BAR_HEIGHT: f32 = 40.0;
const BAR_TOP: f32 = space::L;
const BAR_GAP: f32 = space::M;
const BAR_ROOM: f32 = 340.0;
const HINT_ROOM: f32 = 460.0;
const COMPACT_BAR_ROOM: f32 = 200.0;
const HANDLE: f32 = 12.0;
const HANDLE_RIM: f32 = 2.0;
const PREVIEW_MARGIN: f32 = space::XXXL;
const PREVIEW_WIDEST: f32 = 960.0;
const PREVIEW_WAIT: f32 = 200.0;

pub enum Stage {
    Pick,
    Adjust {
        selection: CaptureRect,
        label: String,
        held: bool,
    },
    Preview(CapturePreview),
}

fn page_px(points: f32) -> gpui::Pixels {
    gpui::px(points)
}

pub(super) fn grip_reach() -> f32 {
    GRIP_REACH * crate::scale::current()
}

#[derive(Default)]
pub(super) struct Review {
    pub(super) selection: Option<Selection>,
    pub(super) grip: Option<Grip>,
    pub(super) previewed: Option<CapturePreview>,
    pub(super) over_controls: bool,
}

impl Review {
    pub(super) fn forget(&mut self) {
        self.selection = None;
        self.grip = None;
        self.over_controls = false;
    }
}

impl BrowserWindowView {
    pub(super) fn select_capture(
        &mut self,
        rect: CaptureRect,
        bounds: (f32, f32),
        block: bool,
        cx: &mut Context<Self>,
    ) {
        self.capture.press = None;
        self.capture.lookup_timer = None;
        self.capture.blocks.left(None);
        self.capture.review.grip = None;
        self.capture.review.selection = Some(Selection {
            rect,
            bounds,
            block,
            held: None,
        });
        self.hold_capture(true);
        cx.notify();
    }

    pub(super) fn hold_capture(&self, held: bool) {
        self.host
            .capture_command(crate::host::CaptureCommand::Hold {
                window: self.window_id.clone(),
                held,
            });
    }

    pub(super) fn deliver_capture(&mut self, to: CaptureTo, cx: &mut Context<Self>) {
        let review = &self.capture.review;
        let taken = match (&review.previewed, review.selection) {
            (Some(CapturePreview::Taking), _) | (None, None) => false,
            (Some(CapturePreview::Ready { .. }), _) => {
                self.host
                    .capture_command(crate::host::CaptureCommand::Deliver {
                        window: self.window_id.clone(),
                        to,
                    });
                true
            }
            (None, Some(selection)) => self.capture.painted.as_ref().is_some_and(|painted| {
                let area = selection.rect.in_frame(selection.bounds, painted.points);
                let (window, frame) = (&self.window_id, painted.frame);
                if selection.block && to == CaptureTo::Clipboard {
                    self.host.capture_block(window, frame, area)
                } else {
                    self.host.capture_area(window, frame, area, to)
                }
            }),
        };
        if taken {
            self.capture.ending = true;
            self.capture.lookup_timer = None;
            cx.notify();
        }
    }

    pub(super) fn preview_capture(&mut self, page: CapturePage) {
        self.capture.forget_blocks();
        self.host
            .capture_command(crate::host::CaptureCommand::Preview {
                window: self.window_id.clone(),
                page,
            });
    }

    pub(super) fn retake_capture(&mut self) {
        self.capture.forget_blocks();
        self.host
            .capture_command(crate::host::CaptureCommand::Retake(self.window_id.clone()));
    }

    pub(super) fn capture_stage(
        &mut self,
        preview: Option<CapturePreview>,
        fits: bool,
        label: impl FnOnce(&Selection) -> String,
    ) -> Stage {
        if !fits && self.capture.review.selection.take().is_some() {
            self.hold_capture(false);
        }
        match (preview, &self.capture.review.selection) {
            (Some(preview), _) => Stage::Preview(preview),
            (None, Some(selection)) => Stage::Adjust {
                selection: selection.rect,
                label: label(selection),
                held: selection.held.is_some(),
            },
            (None, None) => Stage::Pick,
        }
    }

    pub(super) fn hold_preview(&mut self, preview: Option<&CapturePreview>, window: &mut Window) {
        let last = std::mem::replace(&mut self.capture.review.previewed, preview.cloned());
        let kept = self.capture.review.previewed.as_ref();
        let painted = self.capture.painted.as_ref();
        let gone = last
            .as_ref()
            .and_then(CapturePreview::picture)
            .filter(|old| {
                let kept = kept.and_then(CapturePreview::picture);
                let painted = painted.map(|painted| &painted.picture);
                !kept
                    .into_iter()
                    .chain(painted)
                    .any(|shown| Arc::ptr_eq(shown, old))
            })
            .cloned();
        if let Some(picture) = gone {
            let _ = window.drop_image(picture);
        }
    }

    pub(super) fn review_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.capture.review.selection.is_none() && self.capture.review.previewed.is_none() {
            return false;
        }
        let held = event.keystroke.modifiers;
        let copies = match event.keystroke.key.as_str() {
            "enter" => !held.modified(),
            "c" => crate::keybindings::primary_held(&held),
            _ => false,
        };
        if copies {
            cx.stop_propagation();
            self.deliver_capture(CaptureTo::Clipboard, cx);
        }
        true
    }

    fn sends_capture(
        msg: CaptureMsg,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |view, _: &gpui::ClickEvent, window, cx| {
            view.capture(msg.clone(), window, cx)
        })
    }

    fn capture_controls(
        &self,
        id: &'static str,
        c: &Chrome,
        across: f32,
        controls: Vec<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let edges = 2.0 * BAR_GAP * crate::scale::current();
        div()
            .id(id)
            .debug_selector(move || id.into())
            .occlude()
            .flex_none()
            .on_hover(cx.listener(|view, over: &bool, _, cx| {
                view.capture.review.over_controls = *over;
                if *over {
                    view.capture_left(cx);
                }
            }))
            .child(
                panel_surface(c.p, radius::card(), shadow::POPOVER)
                    .min_h(px(BAR_HEIGHT))
                    .max_w(page_px(across - edges))
                    .px(px(space::S))
                    .py(px(space::XS))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(space::S))
                    .children(controls),
            )
            .into_any_element()
    }

    fn icon_action(
        id: &'static str,
        icon: Icon,
        label: &'static str,
        msg: CaptureMsg,
        c: &Chrome,
        cx: &Context<Self>,
    ) -> AnyElement {
        IconButton::new(id, icon, c.p)
            .selector(id)
            .tooltip(label, c.p)
            .on_click(Self::sends_capture(msg, cx))
            .into_any_element()
    }

    fn deliver_buttons(&self, c: &Chrome, compact: bool, cx: &Context<Self>) -> [AnyElement; 2] {
        if compact {
            let copy = CaptureMsg::Deliver(CaptureTo::Clipboard);
            let save = CaptureMsg::Deliver(CaptureTo::File);
            return [
                Self::icon_action("capture-copy", Icon::Copy, "Copy", copy, c, cx),
                Self::icon_action("capture-download", Icon::Download, "Download", save, c, cx),
            ];
        }
        [
            PushButton::new("capture-copy", "Copy", c.p)
                .selector("capture-copy")
                .icon(Icon::Copy)
                .on_click(Self::sends_capture(
                    CaptureMsg::Deliver(CaptureTo::Clipboard),
                    cx,
                ))
                .into_any_element(),
            PushButton::new("capture-download", "Download", c.p)
                .selector("capture-download")
                .kind(ButtonKind::Primary)
                .icon(Icon::Download)
                .on_click(Self::sends_capture(
                    CaptureMsg::Deliver(CaptureTo::File),
                    cx,
                ))
                .into_any_element(),
        ]
    }

    fn cancel_button(&self, c: &Chrome, cx: &Context<Self>) -> AnyElement {
        CloseButton::new("capture-cancel", c.p)
            .tooltip("Cancel")
            .on_click(Self::sends_capture(CaptureMsg::Cancel, cx))
            .into_any_element()
    }

    pub(super) fn start_bar(&self, c: &Chrome, pane: Rect, cx: &Context<Self>) -> AnyElement {
        let mut controls = Vec::new();
        if pane.w >= HINT_ROOM {
            controls.push(note(c, crate::i18n::shared(SELECT_HINT.into())));
        }
        let pages = [
            ("capture-whole", "Full Page", CapturePage::Whole),
            ("capture-visible", "Visible Area", CapturePage::Visible),
        ];
        for (id, label, page) in pages {
            controls.push(
                PushButton::new(id, label, c.p)
                    .selector(id)
                    .on_click(Self::sends_capture(CaptureMsg::Preview(page), cx))
                    .into_any_element(),
            );
        }
        controls.push(self.cancel_button(c, cx));
        div()
            .absolute()
            .top(px(BAR_TOP))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(self.capture_controls("capture-start-bar", c, pane_points(pane).0, controls, cx))
            .into_any_element()
    }

    pub(super) fn selection_bar(
        &self,
        c: &Chrome,
        selection: CaptureRect,
        label: String,
        pane: (f32, f32),
        cx: &Context<Self>,
    ) -> AnyElement {
        let scale = crate::scale::current();
        let compact = pane.0 < BAR_ROOM * scale;
        let room = if compact { COMPACT_BAR_ROOM } else { BAR_ROOM };
        let mut controls = vec![note(c, label.into()), self.cancel_button(c, cx)];
        controls.extend(self.deliver_buttons(c, compact, cx));
        let right = selection.x + selection.w;
        let bar = div()
            .absolute()
            .top(page_px(bar_top(selection, pane.1, scale)))
            .flex();
        let bar = if right >= room * scale {
            bar.right(page_px(pane.0 - right))
        } else {
            bar.left(page_px(selection.x.min(BAR_GAP * scale)))
        };
        bar.child(self.capture_controls("capture-selection-bar", c, pane.0, controls, cx))
            .into_any_element()
    }

    pub(super) fn preview_card(
        &self,
        c: &Chrome,
        pane: Rect,
        preview: CapturePreview,
        cx: &Context<Self>,
    ) -> AnyElement {
        let size = pane_points(pane);
        let scale = crate::scale::current();
        let margin = PREVIEW_MARGIN * scale;
        let width = (size.0 - 2.0 * margin).min(PREVIEW_WIDEST * scale).max(0.0);
        let tallest = (size.1 - 2.0 * margin).max(0.0);
        let compact = size.0 < BAR_ROOM * scale;
        let mut header = Vec::new();
        let body = match preview {
            CapturePreview::Taking => {
                if !compact {
                    header.push(note(
                        c,
                        crate::i18n::shared("Capturing the full page…".into()),
                    ));
                }
                header.push(div().flex_1().into_any_element());
                header.push(self.cancel_button(c, cx));
                div()
                    .h(px(PREVIEW_WAIT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .debug_selector(|| "capture-preview-wait".into())
                    .child(spinner(space::XL, c.p.icon))
                    .into_any_element()
            }
            CapturePreview::Ready {
                picture,
                size: (across, down),
            } => {
                if !compact {
                    header.push(note(c, format!("{across} \u{d7} {down}").into()));
                }
                header.push(div().flex_1().into_any_element());
                header.push(Self::icon_action(
                    "capture-retake",
                    Icon::Reload,
                    "Retake",
                    CaptureMsg::Retake,
                    c,
                    cx,
                ));
                header.push(self.cancel_button(c, cx));
                header.extend(self.deliver_buttons(c, compact, cx));
                let shown = width - 2.0 * space::M * scale;
                pictured(picture, shown, shown * down as f32 / across.max(1) as f32)
            }
        };
        div()
            .absolute()
            .inset_0()
            .pt(px(PREVIEW_MARGIN))
            .flex()
            .justify_center()
            .items_start()
            .child(
                div()
                    .id("capture-preview")
                    .debug_selector(|| "capture-preview".into())
                    .occlude()
                    .child(
                        panel_surface(c.p, radius::card(), shadow::DIALOG)
                            .w(page_px(width))
                            .max_h(page_px(tallest))
                            .p(px(space::M))
                            .flex()
                            .flex_col()
                            .gap(px(space::M))
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(space::S))
                                    .children(header),
                            )
                            .child(body),
                    ),
            )
            .into_any_element()
    }
}

fn pictured(picture: Arc<RenderImage>, width: f32, height: f32) -> AnyElement {
    div()
        .id("capture-preview-picture")
        .debug_selector(|| "capture-preview-picture".into())
        .min_h_0()
        .overflow_y_scroll()
        .child(
            img(ImageSource::Render(picture))
                .w(page_px(width))
                .h(page_px(height))
                .object_fit(ObjectFit::Fill),
        )
        .into_any_element()
}

fn note(c: &Chrome, text: SharedString) -> AnyElement {
    TextRole::SupportingStrong
        .apply(div())
        .px(px(space::S))
        .text_color(c.p.text)
        .whitespace_nowrap()
        .child(text)
        .into_any_element()
}

fn bar_top(selection: CaptureRect, tall: f32, scale: f32) -> f32 {
    let (height, gap) = (BAR_HEIGHT * scale, (RING + BAR_GAP) * scale);
    let bottom = selection.y + selection.h;
    let above = selection.y - gap - height;
    if bottom + gap + height <= tall {
        bottom + gap
    } else if above >= 0.0 {
        above
    } else {
        bottom - gap - height
    }
}

pub(super) fn handles(c: &Chrome, selection: CaptureRect) -> Vec<AnyElement> {
    let side = HANDLE * crate::scale::current();
    HANDLES
        .iter()
        .map(|handle: &Grip| {
            let (x, y) = handle.center(selection);
            div()
                .absolute()
                .left(page_px(x - side / 2.0))
                .top(page_px(y - side / 2.0))
                .size(page_px(side))
                .debug_selector(|| "capture-handle".into())
                .rounded_full()
                .bg(c.p.text)
                .border(px(HANDLE_RIM))
                .border_color(c.p.panel)
                .shadow(crate::primitives::tokens::shadows(
                    &shadow::CONTACT,
                    c.look.dark,
                ))
                .into_any_element()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_bar_stays_on_the_page() {
        let selection = |y: f32, h: f32| CaptureRect {
            x: 100.0,
            y,
            w: 300.0,
            h,
        };
        let below = bar_top(selection(100.0, 200.0), 600.0, 1.0);
        assert!(below > 300.0);
        let above = bar_top(selection(100.0, 490.0), 600.0, 1.0);
        assert!(above + BAR_HEIGHT < 100.0 && above >= 0.0);
        let within = bar_top(selection(0.0, 600.0), 600.0, 1.0);
        assert!(within > 0.0 && within + BAR_HEIGHT <= 600.0);
        for scale in [0.8, 1.0, 1.5] {
            for y in 0..60 {
                for h in 1..(60 - y) {
                    let (y, h) = (y as f32 * 10.0, h as f32 * 10.0);
                    let top = bar_top(selection(y, h), 600.0, scale);
                    assert!(top + BAR_HEIGHT * scale <= 600.0, "{y} {h} at {scale}");
                    assert!(top >= 0.0, "{y} {h} at {scale}");
                }
            }
        }
    }
}
