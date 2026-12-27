use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use ardia_engine::{PageHole, Rect};
use ardia_state::{TabId, WindowId};
use gpui::{EntityId, Window};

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

crate::window::forget::window_state! {
    static HOLED: HashMap<WindowId, Rc<RefCell<HoledViews>>>;
}

pub(super) fn send(
    host: &Arc<dyn UiHost>,
    id: WindowId,
    frames: Vec<(TabId, Rect)>,
    holes: Vec<(TabId, PageHole)>,
    window: &Window,
) {
    if let Some(holed) = HOLED.with_borrow(|holed| holed.get(&id).cloned()) {
        holed.borrow_mut().collecting = false;
    }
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

#[derive(Default)]
struct HoledViews {
    window: Option<gpui::WindowId>,
    collector: Option<EntityId>,
    collecting: bool,
    before: HashSet<EntityId>,
    now: HashSet<EntityId>,
}

impl HoledViews {
    fn begin(&mut self, collector: EntityId) -> Vec<EntityId> {
        self.collector = Some(collector);
        self.collecting = true;
        let older = std::mem::replace(&mut self.before, std::mem::take(&mut self.now));
        older.difference(&self.before).copied().collect()
    }

    fn starts_with(&mut self, view: EntityId) -> bool {
        self.collector != Some(view) && self.now.insert(view) && !self.before.contains(&view)
    }

    fn redraws(&self, view: EntityId) -> bool {
        self.collecting && self.before.contains(&view)
    }
}

pub(super) fn begin(id: &WindowId, window: &mut Window) {
    let holed = HOLED.with_borrow_mut(|holed| Rc::clone(holed.entry(id.clone()).or_default()));
    let mut views = holed.borrow_mut();
    views.window = Some(window.window_handle().window_id());
    for view in views.begin(window.current_view()) {
        window.splice_without_asking(view);
    }
}

pub(super) fn draw_with_the_window(
    window: &mut Window,
    pane: Option<EntityId>,
    parts: &[EntityId],
) {
    if pane.is_some() || !parts.is_empty() {
        return;
    }
    let (id, view) = (
        Some(window.window_handle().window_id()),
        window.current_view(),
    );
    let holed = HOLED.with_borrow(|holed| {
        let mut windows = holed.values();
        windows.find(|views| views.borrow().window == id).cloned()
    });
    if let Some(holed) = holed.filter(|holed| holed.borrow_mut().starts_with(view)) {
        window.splice_unless(view, move || holed.borrow().redraws(view));
    }
}

pub(super) fn shade_id(tab: &TabId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    tab.hash(&mut hasher);
    hasher.finish()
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

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    enum Shown {
        #[default]
        Gone,
        Plain,
        Holed,
    }

    type Ids = std::collections::BTreeSet<u64>;

    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
    struct Retention {
        before: Ids,
        now: Ids,
        probed: Ids,
        shown: [Shown; 2],
        plain_for: [u8; 2],
    }

    const ROOT: u64 = 1;
    const VIEWS: [u64; 2] = [2, 3];

    fn next_frame(from: &Retention, shown: [Shown; 2], collects: bool) -> Retention {
        let ids = |ids: &Ids| ids.iter().map(|id| EntityId::from(*id)).collect();
        let mut views = HoledViews {
            collector: Some(EntityId::from(ROOT)),
            before: ids(&from.before),
            now: ids(&from.now),
            ..HoledViews::default()
        };
        let mut probed = from.probed.clone();
        if collects {
            for view in views.begin(EntityId::from(ROOT)) {
                probed.remove(&view.as_u64());
            }
        }
        assert!(
            !views.starts_with(EntityId::from(ROOT)),
            "the window itself"
        );
        let mut plain_for = [0; 2];
        for (at, view) in VIEWS.into_iter().enumerate() {
            let (was, is) = (from.shown[at], shown[at]);
            let entity = EntityId::from(view);
            let view = entity.as_u64();
            let asked = probed.contains(&view) && views.redraws(entity);
            let drawn = is != Shown::Gone && (is != was || asked);
            if drawn && is == Shown::Holed && views.starts_with(entity) {
                probed.insert(view);
            }
            if collects && is == Shown::Holed {
                assert!(drawn, "{view} is copied without its hole: {from:?}");
            }
            if is != Shown::Holed {
                plain_for[at] = (from.plain_for[at] + u8::from(collects)).min(3);
            }
            if from.plain_for[at] >= 2 && is == was {
                assert!(!drawn, "{view} has no hole, so it is copied: {from:?}");
            }
        }
        let plain = |ids: &HashSet<EntityId>| ids.iter().map(|id| id.as_u64()).collect::<Ids>();
        let (before, now) = (plain(&views.before), plain(&views.now));
        let known: Ids = before.union(&now).copied().collect();
        assert_eq!(probed, known, "a probe lasts as long as its hole: {from:?}");
        Retention {
            before,
            now,
            probed,
            shown,
            plain_for,
        }
    }

    #[test]
    fn a_view_keeps_its_hole_and_its_probe_only_while_it_has_one_in_every_reachable_state() {
        let looks = [Shown::Gone, Shown::Plain, Shown::Holed];
        let mut seen = HashSet::from([Retention::default()]);
        let mut open = vec![Retention::default()];
        while let Some(from) = open.pop() {
            for first in looks {
                for second in looks {
                    for collects in [true, false] {
                        let next = next_frame(&from, [first, second], collects);
                        if seen.insert(next.clone()) {
                            open.push(next);
                        }
                    }
                }
            }
        }
        let forgotten = |state: &&Retention| state.plain_for == [3; 2] && !state.probed.is_empty();
        assert_eq!(seen.iter().find(forgotten), None);
        assert!(seen.len() > 50, "{} states", seen.len());
    }

    #[gpui::test]
    fn answered_questions_and_closed_windows_leave_nothing_behind(cx: &mut gpui::TestAppContext) {
        cx.update(crate::alert::install_prompt_builder);
        let browser = Browser::open_with(cx, |host| host.enable_page_slots());
        browser.redraw(cx);
        let probes = |cx: &mut gpui::TestAppContext| {
            browser.redraw(cx);
            browser.redraw(cx);
            browser.update(cx, |_, window, _| window.splice_probes())
        };
        let quiet = probes(cx);
        for _ in 0..3 {
            let answer = browser.update(cx, |_, window, cx| {
                let level = gpui::PromptLevel::Info;
                window.prompt(level, "Close 2 tabs?", None, &["Close", "Cancel"], cx)
            });
            assert_eq!(probes(cx), quiet + 1, "the open question");
            browser.keys(cx, "escape");
            drop(answer);
            assert_eq!(probes(cx), quiet, "it was answered");
        }
        let kept =
            || crate::window::forget::kept_named(browser.window.as_str(), "page_cuts::HOLED");
        assert_eq!(kept(), 1);
        cx.update(|cx| crate::window::forget::forget_window(&browser.window, cx));
        assert_eq!(kept(), 0);
    }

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
