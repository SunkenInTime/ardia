use std::rc::Rc;

use ardia_ui::chrome_slots::{
    self, Composition, Contribution, SlotId, native_slot, view_contribution,
    window_view_contribution,
};
use gpui::{
    AnyWindowHandle, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, TestAppContext, Window, div, point, px,
};

use super::{PAGE_A, click};
use crate::common::{Opened, handle_of};

const PANEL_WIDTH: f32 = 200.0;
const STEPS: usize = 3;

struct Beside {
    clicks: usize,
    keeps_page: bool,
}

impl Render for Beside {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = div()
            .id("beside-row")
            .debug_selector(|| "beside-row".to_owned())
            .h(px(40.0))
            .w_full()
            .on_click(cx.listener(|this, _, _, cx| {
                this.clicks += 1;
                cx.notify();
            }))
            .child(format!("{} clicks", self.clicks));
        div()
            .flex()
            .flex_row()
            .size_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(self.keeps_page.then(|| native_slot(None))),
            )
            .child(
                div()
                    .w(px(PANEL_WIDTH))
                    .flex_none()
                    .h_full()
                    .bg(gpui::white())
                    .child(row),
            )
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Click,
    Hide,
    Show,
}

const ALL: [Step; 3] = [Step::Click, Step::Hide, Step::Show];

fn page_takes_clicks(opened: &Opened, cx: &mut TestAppContext) -> bool {
    let page = opened
        .handle
        .read_with(cx, |view, _| view.chrome_layout().expect("a layout").page())
        .expect("the window is open");
    let window: AnyWindowHandle = opened.handle.into();
    cx.hit_test_native_view(window, point(px(page.x + 60.0), px(page.y + page.h / 2.0)))
        .is_some()
}

fn walk(cx: &mut TestAppContext, contribute: impl FnOnce(Entity<Beside>) -> Contribution) {
    let opened = Opened::open(cx, |_| {});
    opened
        .host
        .set_native_views(opened.active(), Some(handle_of(PAGE_A)), None);
    let beside = cx.update(|cx| {
        cx.new(|_| Beside {
            clicks: 0,
            keeps_page: true,
        })
    });
    let contribution = contribute(beside.clone());
    let registered = cx.update(|cx| chrome_slots::register(contribution, cx));
    opened.settle(cx);
    assert!(page_takes_clicks(&opened, cx), "the wrapped page shows");
    let mut clicks = 0;
    for code in 0..ALL.len().pow(STEPS as u32) {
        let path = [0, 1, 2].map(|at| ALL[code / ALL.len().pow(at) % ALL.len()]);
        for step in path {
            match step {
                Step::Click => {
                    click(&opened, cx, "beside-row");
                    clicks += 1;
                }
                Step::Hide | Step::Show => {
                    beside.update(cx, |this, cx| {
                        this.keeps_page = matches!(step, Step::Show);
                        cx.notify();
                    });
                    cx.run_until_parked();
                }
            }
            let (kept, clicked) = cx.read(|cx| {
                let beside = beside.read(cx);
                (beside.keeps_page, beside.clicks)
            });
            assert_eq!(clicked, clicks, "the panel keeps taking clicks: {path:?}");
            assert_eq!(
                page_takes_clicks(&opened, cx),
                kept,
                "right after {step:?} in {path:?}"
            );
        }
        opened.settle(cx);
        let kept = cx.read(|cx| beside.read(cx).keeps_page);
        assert_eq!(page_takes_clicks(&opened, cx), kept, "settled: {path:?}");
    }
    cx.update(|cx| assert!(registered.dispose(cx)));
    opened.settle(cx);
    assert!(page_takes_clicks(&opened, cx), "the stock page comes back");
}

#[gpui::test]
fn a_page_kept_by_a_wrapper_survives_every_change_of_the_wrapper(cx: &mut TestAppContext) {
    walk(cx, |beside| {
        view_contribution(
            "beside",
            SlotId::ContentRoot,
            Composition::Wrap,
            beside.into(),
        )
    });
}

#[gpui::test]
fn a_page_kept_by_a_replacement_survives_every_change_of_the_replacement(cx: &mut TestAppContext) {
    walk(cx, |beside| {
        view_contribution(
            "beside",
            SlotId::ContentRoot,
            Composition::Replace,
            beside.into(),
        )
    });
}

#[gpui::test]
fn a_page_kept_by_a_wrapper_made_for_its_window_survives_every_change(cx: &mut TestAppContext) {
    walk(cx, |beside| {
        window_view_contribution(
            "beside",
            SlotId::ContentRoot,
            Composition::Wrap,
            Rc::new(move |_, _| beside.clone().into()),
        )
    });
}

#[derive(Clone, Copy, Debug)]
enum Change {
    PanelClick,
    PageClick,
    Title,
    Hover,
    Redraw,
}

const CHANGES: [Change; 5] = [
    Change::PanelClick,
    Change::PageClick,
    Change::Title,
    Change::Hover,
    Change::Redraw,
];

fn why_unseen(opened: &Opened) -> Option<String> {
    let tab = opened.active();
    let slots = opened.host.measured_page_slots();
    let Some((_, page)) = slots.iter().find(|(shown, _)| *shown == tab) else {
        return Some(format!("the page isn't among the shown pages {slots:?}"));
    };
    let (x, y) = (page.x + page.width / 2.0, page.y + page.height / 2.0);
    let holes = opened.host.measured_page_holes_for(&tab);
    holes
        .iter()
        .any(|hole| {
            let frame = hole.frame;
            x >= frame.x && x < frame.x + frame.width && y >= frame.y && y < frame.y + frame.height
        })
        .then(|| format!("page {page:?}, holes {holes:?}"))
}

#[gpui::test]
fn a_page_kept_by_a_wrapper_stays_shown_through_every_redraw(cx: &mut TestAppContext) {
    let opened = Opened::open(cx, |host| host.enable_page_slots());
    let tab = opened.active();
    let beside = cx.update(|cx| {
        cx.new(|_| Beside {
            clicks: 0,
            keeps_page: true,
        })
    });
    let _registered = cx.update(|cx| {
        chrome_slots::register(
            view_contribution(
                "beside",
                SlotId::ContentRoot,
                Composition::Wrap,
                beside.into(),
            ),
            cx,
        )
    });
    opened.settle(cx);
    assert_eq!(why_unseen(&opened), None, "at the start");
    let mut wrong = Vec::new();
    for code in 0..CHANGES.len().pow(2) {
        for change in [CHANGES[code % 5], CHANGES[code / 5]] {
            let page = opened.host.measured_page_slots();
            let scale = opened.visual(cx).update(|window, _| window.scale_factor());
            let middle = page.first().map(|(_, frame)| {
                point(
                    px((frame.x + frame.width / 2.0) as f32 / scale),
                    px((frame.y + frame.height / 2.0) as f32 / scale),
                )
            });
            match change {
                Change::PanelClick => click(&opened, cx, "beside-row"),
                Change::PageClick => {
                    if let Some(at) = middle {
                        opened
                            .visual(cx)
                            .simulate_click(at, gpui::Modifiers::none());
                    }
                }
                Change::Title => opened.act(
                    cx,
                    ardia_state::Action::UpdatePage {
                        tab: tab.clone(),
                        update: ardia_state::PageUpdate {
                            title: Some(format!("title {code}")),
                            ..Default::default()
                        },
                    },
                ),
                Change::Hover => {
                    let row = opened.drawn(cx, "beside-row").center();
                    opened
                        .visual(cx)
                        .simulate_mouse_move(row, None, gpui::Modifiers::none());
                }
                Change::Redraw => opened.redraw(cx),
            }
            cx.run_until_parked();
            if let Some(why) = why_unseen(&opened) {
                wrong.push(format!("{change:?} in run {code}: {why}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "unseen {} times, first {:?}",
        wrong.len(),
        wrong.first()
    );
}
