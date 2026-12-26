use std::collections::HashMap;
use std::sync::Arc;

use ardia_engine::{PageHole, Rect};
use ardia_state::{TabId, WindowId};
use gpui::Window;

use crate::UiHost;

type CutPages = (Vec<(TabId, Rect)>, Vec<(TabId, PageHole)>);

const LONGEST_WAIT: u8 = 6;
const LONGEST_HOLD: u8 = 4;

#[derive(Default)]
struct Cuts {
    open: CutPages,
    waiting: Option<Waiting>,
    ticking: bool,
    closing: u8,
}

enum Tick {
    Idle,
    Wait,
    Cut(CutPages),
}

struct Waiting {
    pages: CutPages,
    frames: u8,
}

impl Waiting {
    fn frame_passed(&mut self, on_screen: Option<bool>) -> bool {
        self.frames = self.frames.saturating_add(1);
        on_screen != Some(false) || self.frames >= LONGEST_WAIT
    }
}

impl Cuts {
    fn draw(&mut self, frames: Vec<(TabId, Rect)>, holes: Vec<(TabId, PageHole)>) -> bool {
        let ready: Vec<_> = holes
            .iter()
            .filter(|(tab, hole)| !appears(&self.open, tab, hole))
            .cloned()
            .collect();
        let before = self.waiting.take();
        if ready.len() < holes.len() {
            self.waiting = Some(Waiting {
                frames: before.as_ref().map_or(0, |waiting| waiting.frames),
                pages: (frames.clone(), holes),
            });
        }
        let drawn = (frames, ready);
        if closes(&self.open, &drawn) {
            self.closing = LONGEST_HOLD;
        }
        self.open = drawn;
        self.waiting.is_some() && !std::mem::replace(&mut self.ticking, true)
    }

    fn tick(&mut self, on_screen: Option<bool>) -> Tick {
        if let Some(waiting) = &mut self.waiting
            && !waiting.frame_passed(on_screen)
        {
            return Tick::Wait;
        }
        self.ticking = false;
        let Some(waiting) = self.waiting.take() else {
            return Tick::Idle;
        };
        self.open = waiting.pages;
        Tick::Cut(self.open.clone())
    }

    fn holds(&mut self, drawn: Option<CutPages>, closed: impl FnOnce() -> bool) -> bool {
        if drawn.is_some_and(|drawn| closes(&self.open, &drawn)) {
            self.closing = LONGEST_HOLD;
            return true;
        }
        if self.closing > 0 {
            self.closing = if closed() { 0 } else { self.closing - 1 };
        }
        self.closing > 0
    }
}

crate::window::forget::window_state! {
    static CUTS: HashMap<WindowId, Cuts>;
}

pub(super) fn send(
    host: &Arc<dyn UiHost>,
    id: WindowId,
    frames: Vec<(TabId, Rect)>,
    holes: Vec<(TabId, PageHole)>,
    window: &Window,
) {
    if window.frame_on_screen().is_none() {
        host.page_slots(id, frames, holes);
        return;
    }
    let (now, starts) = CUTS.with_borrow_mut(|cuts| {
        let cuts = cuts.entry(id.clone()).or_default();
        let starts = cuts.draw(frames, holes);
        (cuts.open.clone(), starts)
    });
    host.page_slots(id.clone(), now.0, now.1);
    if starts {
        cut_once_drawn(Arc::clone(host), id, window);
    }
}

fn cut_once_drawn(host: Arc<dyn UiHost>, id: WindowId, window: &Window) {
    window.on_next_frame(move |window, _| {
        let on_screen = window.frame_on_screen();
        let tick = CUTS.with_borrow_mut(|cuts| {
            cuts.get_mut(&id)
                .map_or(Tick::Idle, |cuts| cuts.tick(on_screen))
        });
        match tick {
            Tick::Cut((frames, holes)) => host.page_slots(id, frames, holes),
            Tick::Wait => cut_once_drawn(host, id, window),
            Tick::Idle => {}
        }
    });
}

pub(super) fn hold_while_closing(
    host: &Arc<dyn UiHost>,
    id: &WindowId,
    window: &Window,
    drawn: impl FnOnce() -> CutPages + 'static,
) {
    let (host, id, mut drawn) = (Arc::clone(host), id.clone(), Some(drawn));
    window.hold_present_while(move || {
        let drawn = drawn.take().map(|drawn| drawn());
        CUTS.with_borrow_mut(|cuts| {
            cuts.get_mut(&id)
                .is_some_and(|cuts| cuts.holds(drawn, || host.page_holes_closed(&id)))
        })
    });
}

pub(super) fn holes_by_tab(
    frames: &[(TabId, Rect)],
    holes: &[(usize, PageHole)],
) -> Vec<(TabId, PageHole)> {
    holes
        .iter()
        .flat_map(|(below, hole)| {
            frames
                .iter()
                .take(*below)
                .map(move |(tab, _)| (tab.clone(), *hole))
        })
        .collect()
}

fn meets_any(holes: &[(TabId, PageHole)], tab: &TabId, hole: &PageHole) -> bool {
    let a = &hole.frame;
    holes.iter().any(|(cut, known)| {
        let b = &known.frame;
        cut == tab
            && a.x < b.x + b.width
            && b.x < a.x + a.width
            && a.y < b.y + b.height
            && b.y < a.y + a.height
    })
}

fn shows(frames: &[(TabId, Rect)], tab: &TabId) -> bool {
    frames.iter().any(|(shown, _)| shown == tab)
}

fn appears((frames, open): &CutPages, tab: &TabId, hole: &PageHole) -> bool {
    shows(frames, tab) && !meets_any(open, tab, hole)
}

fn closes((_, open): &CutPages, (frames, holes): &CutPages) -> bool {
    open.iter()
        .any(|(tab, hole)| shows(frames, tab) && !meets_any(holes, tab, hole))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::msg::{MenuTarget, Msg};
    use crate::tests::support::Browser;

    #[gpui::test]
    fn a_page_is_cut_only_once_the_overlay_that_fills_the_hole_was_drawn(
        cx: &mut gpui::TestAppContext,
    ) {
        let browser = Browser::open_with(cx, |host| {
            host.enable_page_slots();
        });
        let on_screen = |cx: &mut gpui::TestAppContext, shown: bool| {
            cx.set_frame_on_screen(browser.handle.into(), Some(shown));
        };
        on_screen(cx, false);
        browser
            .visual(cx)
            .simulate_resize(gpui::size(gpui::px(1150.0), gpui::px(820.0)));
        browser.redraw(cx);
        let next_frame = |cx: &mut gpui::TestAppContext| {
            cx.show_next_frame(browser.handle.into());
            cx.run_until_parked();
        };
        let menu = |cx: &mut gpui::TestAppContext, at: Option<(f32, f32)>| {
            let menu = at.map(|(x, y)| {
                (
                    MenuTarget::SidebarOverflow,
                    gpui::point(gpui::px(x), gpui::px(y)),
                )
            });
            browser
                .handle
                .update(cx, |view, window, cx| {
                    view.handle(Msg::Menu(menu), window, cx)
                })
                .expect("the window is open");
            browser.redraw(cx);
            browser.host.measured_page_holes()
        };
        next_frame(cx);

        let first = menu(cx, Some((400.0, 200.0)));
        assert!(first.is_empty(), "the menu isn't on screen yet: {first:?}");
        browser.redraw(cx);
        assert!(browser.host.measured_page_holes().is_empty());
        next_frame(cx);
        assert!(
            browser.host.measured_page_holes().is_empty(),
            "the GPU still draws the menu"
        );
        on_screen(cx, true);
        next_frame(cx);
        let opened = browser.host.measured_page_holes();
        assert!(!opened.is_empty(), "the menu is on screen: cut the page");

        let moved = menu(cx, Some((410.0, 206.0)));
        assert!(!moved.is_empty(), "a menu that moves keeps its hole");
        assert_ne!(moved, opened, "and the hole follows it at once");
        assert!(
            menu(cx, None).is_empty(),
            "a closed menu gives the page back"
        );

        assert!(menu(cx, Some((400.0, 200.0))).is_empty());
        assert!(menu(cx, None).is_empty());
        for _ in 0..LONGEST_WAIT {
            next_frame(cx);
        }
        assert!(
            browser.host.measured_page_holes().is_empty(),
            "a menu closed before its hole opened never cuts the page"
        );
    }

    #[test]
    fn every_order_of_drawing_opening_and_closing_keeps_the_page_covered() {
        #[derive(Clone, Copy, Debug)]
        enum Step {
            Draw(u8),
            Frame(bool),
        }
        let steps: Vec<Step> = (0..4)
            .map(Step::Draw)
            .chain([false, true].map(Step::Frame))
            .collect();
        let tab = TabId::new("a");
        let page = vec![(tab.clone(), Rect::new(0.0, 0.0, 800.0, 600.0))];
        let pages = |overlays: u8| -> CutPages {
            let at = |x: u8| Rect::new(f64::from(x) * 300.0, 10.0, 100.0, 50.0);
            let holes = (0..2)
                .filter(|x| overlays & (1 << x) != 0)
                .map(|x| (tab.clone(), PageHole::new(at(x), 4.0)))
                .collect();
            (page.clone(), holes)
        };
        let overlays = |(_, holes): &CutPages| -> u8 {
            holes
                .iter()
                .map(|(_, hole)| if hole.frame.x < 100.0 { 1 } else { 2 })
                .sum()
        };
        const LENGTH: u32 = 7;
        for order in 0..steps.len().pow(LENGTH) {
            let mut cuts = Cuts {
                open: pages(0),
                ..Cuts::default()
            };
            let mut drawn = 0;
            let mut chains = 0;
            let mut seen = [0u8; 2];
            let mut left = order;
            for _ in 0..LENGTH {
                let step = steps[left % steps.len()];
                left /= steps.len();
                let open = overlays(&cuts.open);
                match step {
                    Step::Draw(next) => {
                        let held = cuts.holds(Some(pages(next)), || true);
                        assert_eq!(held, open & !next != 0, "{order}: {step:?} from {open}");
                        let (frames, holes) = pages(next);
                        chains += u8::from(cuts.draw(frames, holes));
                        assert!(chains <= 1, "{order}: two waits count one frame twice");
                        assert!(
                            cuts.waiting.is_none() || chains == 1,
                            "{order}: no wait runs"
                        );
                        let kept = overlays(&cuts.open);
                        assert_eq!(kept, open & next, "{order}: only known holes stay");
                        for (x, seen) in seen.iter_mut().enumerate() {
                            if next & !drawn & (1 << x) != 0 {
                                *seen = 0;
                            }
                        }
                        drawn = next;
                    }
                    Step::Frame(on_screen) => {
                        for seen in &mut seen {
                            *seen += u8::from(on_screen);
                        }
                        let waited = cuts.waiting.as_ref().map(|waiting| waiting.frames + 1);
                        if chains == 1 {
                            match cuts.tick(Some(on_screen)) {
                                Tick::Wait => {}
                                Tick::Idle | Tick::Cut(_) => chains = 0,
                            }
                        }
                        let cut = overlays(&cuts.open);
                        if cuts.waiting.is_none() {
                            assert_eq!(cut, drawn, "{order}: the newest overlays are cut");
                        }
                        let capped = waited.is_some_and(|frames| frames >= LONGEST_WAIT);
                        for (x, seen) in seen.iter().enumerate() {
                            let opened = cut & !open & (1 << x) != 0;
                            assert!(!opened || capped || *seen > 0, "{order}: cut too early");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_frame_without_a_closed_overlay_is_held_until_the_page_covers_its_hole() {
        let tab = TabId::new("a");
        let page = vec![(tab.clone(), Rect::new(0.0, 0.0, 800.0, 600.0))];
        let hole = PageHole::new(Rect::new(0.0, 10.0, 100.0, 50.0), 4.0);
        let open = (page.clone(), vec![(tab, hole)]);
        let mut cuts = Cuts {
            open: open.clone(),
            ..Cuts::default()
        };
        let empty = (page, Vec::new());
        let next = || Some(empty.clone());
        assert!(cuts.holds(next(), || true), "first it closes");
        cuts.draw(empty.0.clone(), Vec::new());
        assert!(cuts.holds(None, || false), "the engine hasn't covered it");
        assert!(cuts.holds(next(), || false), "nor for a newer frame");
        assert!(!cuts.holds(None, || true), "covered: show the frame");
        assert!(!cuts.holds(next(), || false), "nothing closes any more");
        cuts.open = open.clone();
        cuts.draw(empty.0.clone(), Vec::new());
        let reported = Some((Vec::new(), Vec::new()));
        assert!(
            cuts.holds(reported, || false),
            "a frame drawn but not shown still closes when it is shown"
        );
        assert!(!cuts.holds(None, || true), "covered: show that one, too");
        cuts.open = open;
        cuts.draw(empty.0.clone(), Vec::new());
        let held = (0..20).take_while(|_| cuts.holds(next(), || false)).count();
        assert!(held < usize::from(LONGEST_HOLD), "held {held} times");
        assert!(
            !cuts.holds(next(), || false),
            "a hole that never closes doesn't slow later frames"
        );
        assert!(
            !Cuts::default().holds(Some((Vec::new(), Vec::new())), || false),
            "a hidden page holds nothing"
        );
    }

    #[test]
    fn only_an_overlay_new_to_a_shown_page_waits_for_its_hole() {
        let tab = |id: &str| TabId::new(id);
        let rect = |x: f64| Rect::new(x, 10.0, 100.0, 50.0);
        let hole = |x: f64| PageHole::new(rect(x), 4.0);
        let shown = |holes: &[f64]| -> CutPages {
            let frame = Rect::new(0.0, 0.0, 800.0, 600.0);
            let holes = holes.iter().map(|x| (tab("a"), hole(*x))).collect();
            (vec![(tab("a"), frame)], holes)
        };
        assert!(appears(&shown(&[]), &tab("a"), &hole(0.0)));
        assert!(appears(&shown(&[300.0]), &tab("a"), &hole(0.0)));
        assert!(!appears(&shown(&[60.0]), &tab("a"), &hole(0.0)), "it moved");
        assert!(
            !appears(&shown(&[]), &tab("b"), &hole(0.0)),
            "a page shown under an open menu is cut from the start"
        );
    }
}
