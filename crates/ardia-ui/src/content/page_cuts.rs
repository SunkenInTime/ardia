use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use ardia_engine::{PageHole, PageSlot};
use ardia_state::{TabId, WindowId};
use gpui::{EntityId, Window};

use crate::UiHost;

type CutPages = (Vec<(TabId, PageSlot)>, Vec<(TabId, PageHole)>);

const LONGEST_WAIT: u8 = 6;
const LONGEST_HOLD: u8 = 4;

#[derive(Default)]
#[cfg_attr(test, derive(Clone))]
struct Cuts {
    open: CutPages,
    waiting: Vec<Waiting>,
    ticking: bool,
    closing: u8,
}

#[cfg_attr(test, derive(Clone))]
struct Waiting {
    tab: TabId,
    hole: PageHole,
    position: usize,
    frames: u8,
}

impl Cuts {
    fn draw(&mut self, frames: Vec<(TabId, PageSlot)>, holes: Vec<(TabId, PageHole)>) -> bool {
        let before = std::mem::take(&mut self.waiting);
        let mut ready = Vec::new();
        for (position, (tab, hole)) in holes.into_iter().enumerate() {
            if appears(&self.open, &tab, &hole) {
                let frames = before
                    .iter()
                    .filter(|old| old.tab == tab && meets(&old.hole, &hole))
                    .map(|old| old.frames)
                    .min()
                    .unwrap_or(0);
                self.waiting.push(Waiting {
                    tab,
                    hole,
                    position,
                    frames,
                });
            } else {
                ready.push((tab, hole));
            }
        }
        let drawn = (frames, ready);
        if closes(&self.open, &drawn) {
            self.closing = LONGEST_HOLD;
        }
        self.open = drawn;
        !self.waiting.is_empty() && !std::mem::replace(&mut self.ticking, true)
    }

    fn tick(&mut self, on_screen: Option<bool>) -> Option<CutPages> {
        let mut skipped = 0;
        let previous = self.open.1.len();
        self.waiting.retain_mut(|waiting| {
            waiting.frames += 1;
            if on_screen == Some(false) && waiting.frames < LONGEST_WAIT {
                skipped += 1;
                return true;
            }
            self.open.1.insert(
                waiting.position - skipped,
                (waiting.tab.clone(), waiting.hole),
            );
            false
        });
        self.ticking = !self.waiting.is_empty();
        (self.open.1.len() != previous).then(|| self.open.clone())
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
    frames: Vec<(TabId, PageSlot)>,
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
        let (cut, again) = CUTS.with_borrow_mut(|cuts| {
            cuts.get_mut(&id)
                .map_or((None, false), |cuts| (cuts.tick(on_screen), cuts.ticking))
        });
        if let Some((frames, holes)) = cut {
            host.page_slots(id.clone(), frames, holes);
        }
        if again {
            cut_once_drawn(host, id, window);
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
    frames: &[(TabId, PageSlot)],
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

fn meets(a: &PageHole, b: &PageHole) -> bool {
    let (a, b) = (&a.frame, &b.frame);
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

fn meets_any(holes: &[(TabId, PageHole)], tab: &TabId, hole: &PageHole) -> bool {
    holes
        .iter()
        .any(|(cut, known)| cut == tab && meets(known, hole))
}

fn shows(frames: &[(TabId, PageSlot)], tab: &TabId) -> bool {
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
    use ardia_engine::Rect;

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

    fn overlay_pages(positions: [Option<bool>; 2]) -> CutPages {
        let tab = TabId::new("a");
        let page = vec![(tab.clone(), Rect::new(0.0, 0.0, 800.0, 600.0).into())];
        let holes = positions
            .into_iter()
            .enumerate()
            .filter_map(|(index, moved)| {
                let x = if index == 0 { 0.0 } else { 300.0 };
                let rect = if moved? {
                    Rect::new(x + 60.0, 15.0, 130.0, 60.0)
                } else {
                    Rect::new(x, 10.0, 100.0, 50.0)
                };
                Some((tab.clone(), PageHole::new(rect, 4.0)))
            })
            .collect();
        (page, holes)
    }

    #[test]
    fn a_disjoint_overlay_gets_its_own_full_wait() {
        for first in [None, Some(true)] {
            let mut cuts = Cuts {
                open: overlay_pages([None, None]),
                ..Cuts::default()
            };
            let (frames, holes) = overlay_pages([Some(false), None]);
            assert!(cuts.draw(frames, holes));
            for _ in 1..LONGEST_WAIT {
                assert!(cuts.tick(Some(false)).is_none());
            }
            let (frames, holes) = overlay_pages([first, Some(false)]);
            assert!(!cuts.draw(frames, holes));
            for _ in 1..LONGEST_WAIT {
                let _ = cuts.tick(Some(false));
                assert_eq!(cuts.open, overlay_pages([first, None]));
                assert!(cuts.ticking);
            }
            assert_eq!(
                cuts.tick(Some(false)),
                Some(overlay_pages([first, Some(false)]))
            );
            assert!(!cuts.ticking);
        }
    }

    #[test]
    fn matching_bounds_on_another_tab_do_not_inherit_a_wait() {
        let (mut pages, holes) = overlay_pages([Some(false), None]);
        let other = TabId::new("b");
        pages.push((other.clone(), pages[0].1));
        let mut cuts = Cuts::default();
        cuts.draw(pages.clone(), Vec::new());
        cuts.draw(pages.clone(), holes.clone());
        for _ in 1..LONGEST_WAIT {
            assert!(cuts.tick(Some(false)).is_none());
        }
        cuts.draw(pages, vec![(other, holes[0].1)]);
        assert!(cuts.tick(Some(false)).is_none());
        assert!(cuts.open.1.is_empty());
    }

    #[test]
    fn every_order_of_drawing_opening_and_closing_keeps_the_page_covered() {
        #[derive(Clone, Copy, Debug)]
        enum Step {
            Draw([Option<bool>; 2]),
            Frame(bool),
        }

        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        struct Model {
            positions: [Option<bool>; 2],
            ages: [u8; 2],
            ticking: bool,
        }

        impl Model {
            fn ready(self) -> CutPages {
                overlay_pages(std::array::from_fn(|i| {
                    self.positions[i].filter(|_| self.ages[i] == LONGEST_WAIT)
                }))
            }

            fn pending(self) -> bool {
                (0..2).any(|i| self.positions[i].is_some() && self.ages[i] < LONGEST_WAIT)
            }
        }

        let positions = [None, Some(false), Some(true)];
        let mut steps = vec![Step::Frame(false), Step::Frame(true)];
        for a in positions {
            for b in positions {
                steps.push(Step::Draw([a, b]));
            }
        }
        let initial = Model::default();
        let cuts = Cuts {
            open: initial.ready(),
            ..Cuts::default()
        };
        let mut seen = HashSet::from([initial]);
        let mut todo = vec![(initial, cuts)];
        while let Some((from, cuts)) = todo.pop() {
            for &step in &steps {
                let mut cuts = cuts.clone();
                let mut next = from;
                match step {
                    Step::Draw(positions) => {
                        let pages = overlay_pages(positions);
                        let closes =
                            (0..2).any(|i| from.ages[i] == LONGEST_WAIT && positions[i].is_none());
                        assert_eq!(cuts.holds(Some(pages.clone()), || true), closes);
                        next.positions = positions;
                        for (i, position) in positions.iter().enumerate() {
                            if position.is_none() {
                                next.ages[i] = 0;
                            }
                        }
                        let starts = cuts.draw(pages.0, pages.1);
                        assert_eq!(starts, next.pending() && !from.ticking, "{from:?} {step:?}");
                        next.ticking |= next.pending();
                    }
                    Step::Frame(shown) if from.ticking => {
                        for (i, age) in next.ages.iter_mut().enumerate() {
                            if from.positions[i].is_some() {
                                *age = if shown {
                                    LONGEST_WAIT
                                } else {
                                    (*age + 1).min(LONGEST_WAIT)
                                };
                            }
                        }
                        next.ticking = next.pending();
                        let update = (next.ready() != from.ready()).then(|| next.ready());
                        assert_eq!(cuts.tick(Some(shown)), update, "{from:?} {step:?}");
                    }
                    Step::Frame(_) => continue,
                }
                assert_eq!(cuts.ticking, next.ticking, "{from:?} {step:?}");
                assert_eq!(cuts.open, next.ready(), "{from:?} {step:?}");
                let mut waiting = cuts.waiting.iter();
                let (_, holes) = overlay_pages(next.positions);
                let ages = next
                    .ages
                    .into_iter()
                    .zip(next.positions)
                    .filter_map(|(age, position)| position.map(|_| age));
                for (position, ((tab, hole), age)) in holes.into_iter().zip(ages).enumerate() {
                    if age < LONGEST_WAIT {
                        let pending = waiting.next().expect("each pending overlay keeps a wait");
                        assert_eq!(
                            (&pending.tab, pending.hole, pending.position, pending.frames),
                            (&tab, hole, position, age),
                            "{from:?} {step:?}"
                        );
                    }
                }
                assert!(waiting.next().is_none());
                if seen.insert(next) {
                    todo.push((next, cuts));
                }
            }
        }
        let per_overlay = 1 + 2 * (usize::from(LONGEST_WAIT) + 1);
        let cancelled_callbacks = seen
            .iter()
            .filter(|state| state.ticking && !state.pending())
            .count();
        assert_eq!(cancelled_callbacks, 5);
        assert_eq!(seen.len(), per_overlay.pow(2) + cancelled_callbacks);
    }

    #[test]
    fn a_frame_without_a_closed_overlay_is_held_until_the_page_covers_its_hole() {
        let tab = TabId::new("a");
        let page = vec![(tab.clone(), Rect::new(0.0, 0.0, 800.0, 600.0).into())];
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
            (vec![(tab("a"), frame.into())], holes)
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
