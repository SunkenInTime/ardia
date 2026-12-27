use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use ardia_state::actions::GroupPatch;
use ardia_state::model::{Orientation, TabPin};
use ardia_state::windows::WindowKind;
use ardia_state::{Action, NewTab, TabId, WindowId};
use ardia_theme::layout::sidebar;
use gpui::{Pixels, TestAppContext, point};

use super::build_counts::incoming_aims;
use super::{DropContext, Incoming, incoming_before};
use crate::UiHost;
use crate::sidebar::list_motion::{self, PlaceShot};
use crate::sidebar::strip_drag::{self, ScreenRect};
use crate::sidebar::tab_row::rows_built;
use crate::tests::support::{Browser, SteppedClock, order};
use crate::window::chrome::Chrome;

type Between = Rc<dyn Fn(&str)>;

thread_local! {
    static CHECKING: Cell<bool> = const { Cell::new(false) };
    static SEEN: RefCell<Vec<(WindowId, Incoming)>> = const { RefCell::new(Vec::new()) };
    static BETWEEN: RefCell<Option<Between>> = const { RefCell::new(None) };
}

fn scanned(c: &Chrome) -> Option<(Incoming, Option<usize>)> {
    let state = c.host.store().snapshot();
    let (_, y) = strip_drag::incoming(&c.window.id, &state.focus_order)?;
    let drops = DropContext::new(c);
    let window = c.window.id.as_str();
    let rows: Vec<(TabId, f32)> = drops
        .order
        .iter()
        .filter(|id| !matches!(drops.pins.get(*id), Some(Some(pin)) if pin.is_tile()))
        .filter_map(|id| {
            list_motion::row_top(window, id)
                .map(|top| (id.clone(), crate::scale::points(Pixels::from(top))))
        })
        .collect();
    let spot = incoming_before(&rows, y, sidebar::row_height());
    let index = match &spot {
        Incoming::Before(id) => c.window.tab_ids.iter().position(|t| t == id),
        Incoming::End => None,
    };
    Some((spot, index))
}

pub(super) fn check(c: &Chrome, spot: &Incoming) {
    if !CHECKING.with(Cell::get) {
        return;
    }
    let insert = strip_drag::with(|drag| drag.inserts.remove(&c.window.id));
    assert_eq!(Some((spot.clone(), insert)), scanned(c));
    SEEN.with_borrow_mut(|seen| seen.push((c.window.id.clone(), spot.clone())));
    if let Some(between) = BETWEEN.with_borrow(Clone::clone) {
        between(c.window.id.as_str());
    }
}

struct Over {
    source: WindowId,
    tab: TabId,
    _clock: SteppedClock,
}

impl Over {
    fn start() -> Self {
        let clock = SteppedClock::start();
        CHECKING.with(|on| on.set(true));
        SEEN.with_borrow_mut(Vec::clear);
        Over {
            source: WindowId::new("incoming-source"),
            tab: TabId::new("carried"),
            _clock: clock,
        }
    }

    fn at(&self, browser: &Browser, y: f32) {
        let rect = strip_drag::with(|drag| drag.windows[&browser.window]);
        let away = ScreenRect {
            x: rect.x + 9_000.,
            ..rect
        };
        strip_drag::note_bounds(&self.source, away);
        strip_drag::moved(&self.source, &self.tab, (rect.x + 40., rect.y + y));
    }

    fn sweep(&self, browser: &Browser, cx: &mut TestAppContext, step: usize) -> Vec<Incoming> {
        SEEN.with_borrow_mut(Vec::clear);
        let height = strip_drag::with(|drag| drag.windows[&browser.window].h) as usize;
        for y in (0..height).step_by(step) {
            self.at(browser, y as f32);
            draw(browser, cx);
            crate::sidebar::motion_clock::advance(std::time::Duration::from_millis(16));
            draw(browser, cx);
        }
        seen_in(&browser.window)
    }
}

impl Drop for Over {
    fn drop(&mut self) {
        strip_drag::cancel_cross(&self.source);
        strip_drag::forget_window(&self.source);
        CHECKING.with(|on| on.set(false));
        BETWEEN.with_borrow_mut(Option::take);
    }
}

fn seen_in(window: &WindowId) -> Vec<Incoming> {
    SEEN.with_borrow(|seen| {
        seen.iter()
            .filter(|(at, _)| at == window)
            .map(|(_, spot)| spot.clone())
            .collect()
    })
}

fn draw(browser: &Browser, cx: &mut TestAppContext) {
    browser.visual(cx).update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn with_tabs(cx: &mut TestAppContext, count: usize) -> (Browser, Vec<TabId>) {
    let browser = Browser::open(cx);
    add_tabs(&browser, cx, count - 1);
    let tabs = order(&browser);
    (browser, tabs)
}

fn add_tabs(browser: &Browser, cx: &mut TestAppContext, count: usize) {
    for i in 0..count {
        browser.host.dispatch(Action::NewTab {
            window: browser.window.clone(),
            tab: NewTab {
                url: Some(format!("https://row{i}.test/")),
                background: true,
                ..NewTab::default()
            },
        });
    }
    cx.run_until_parked();
    browser.redraw(cx);
    browser.settle_rows(cx);
}

fn mixed(cx: &mut TestAppContext) -> (Browser, Vec<TabId>) {
    let (browser, tabs) = with_tabs(cx, 60);
    browser.set_pin(cx, &tabs[0], Some(TabPin::TILE));
    browser.set_pin(cx, &tabs[1], Some(TabPin::Row));
    browser.set_pin(cx, &tabs[2], Some(TabPin::Row));
    browser.create_group(cx, tabs[4..7].to_vec(), "Open");
    browser.create_group(cx, tabs[8..11].to_vec(), "Closed");
    let closed = browser
        .state()
        .group_of(tabs[8].as_str())
        .unwrap()
        .id
        .clone();
    let patch = GroupPatch {
        collapsed: Some(true),
        ..GroupPatch::default()
    };
    browser.update_group(cx, &closed, patch);
    browser.split_tabs(cx, tabs[12..14].to_vec(), Orientation::Horizontal);
    let state = browser.state();
    assert_eq!((state.groups.len(), state.splits.len()), (2, 1));
    browser.activate_tab(cx, &tabs[3]);
    browser.settle_rows(cx);
    (browser, tabs)
}

#[gpui::test]
fn every_row_reads_the_target_a_full_scan_finds(cx: &mut TestAppContext) {
    let over = Over::start();
    let (browser, tabs) = mixed(cx);
    let first = over.sweep(&browser, cx, 1);
    let targets: std::collections::HashSet<_> =
        first.iter().map(|spot| format!("{spot:?}")).collect();
    assert!(targets.len() > 8, "{targets:?}");

    let list = format!("{}:{}", browser.window, browser.profile());
    let scroll = crate::sidebar::scroll_edge::handle(&list);
    over.at(&browser, 300.);
    draw(&browser, cx);
    let before = seen_in(&browser.window).pop();
    scroll.set_offset(point(gpui::px(0.), gpui::px(-200.)));
    draw(&browser, cx);
    draw(&browser, cx);
    assert_ne!(seen_in(&browser.window).pop(), before);
    over.sweep(&browser, cx, 9);
    scroll.set_offset(point(gpui::px(0.), gpui::px(0.)));

    over.at(&browser, 300.);
    draw(&browser, cx);
    draw(&browser, cx);
    let Some(Incoming::Before(aimed)) = seen_in(&browser.window).pop() else {
        panic!("the pointer is over a row")
    };
    assert!(tabs.contains(&aimed));
    browser.close_tabs(cx, vec![aimed.clone()]);
    draw(&browser, cx);
    draw(&browser, cx);
    assert_ne!(
        seen_in(&browser.window).pop(),
        Some(Incoming::Before(aimed))
    );
    over.sweep(&browser, cx, 9);

    let emptied = tabs[4..7]
        .iter()
        .filter(|tab| browser.state().tab(tab.as_str()).is_some());
    browser.close_tabs(cx, emptied.cloned().collect());
    assert_eq!(browser.state().groups.len(), 1);
    over.sweep(&browser, cx, 9);
}

#[gpui::test]
fn a_short_list_ends_in_the_gap_below_its_rows(cx: &mut TestAppContext) {
    let over = Over::start();
    let (browser, _) = with_tabs(cx, 4);
    let seen = over.sweep(&browser, cx, 9);
    assert!(seen.contains(&Incoming::End));
    assert!(seen.iter().any(|spot| matches!(spot, Incoming::Before(_))));
}

#[gpui::test]
fn two_windows_keep_their_own_target(cx: &mut TestAppContext) {
    let over = Over::start();
    let (left, left_tabs) = with_tabs(cx, 20);
    let window = left.host.open_window(WindowKind::Main, None).unwrap();
    let right = Browser::show(cx, left.host.clone(), window);
    add_tabs(&right, cx, 20);
    for turn in 0..6 {
        let (shown, hidden) = if turn % 2 == 0 {
            (&left, &right)
        } else {
            (&right, &left)
        };
        strip_drag::note_window_visibility(&hidden.window, false);
        strip_drag::note_window_visibility(&shown.window, true);
        over.at(shown, 250.);
        SEEN.with_borrow_mut(Vec::clear);
        draw(&left, cx);
        draw(&right, cx);
        assert!(seen_in(&hidden.window).is_empty());
        let Some(Incoming::Before(row)) = seen_in(&shown.window).pop() else {
            panic!("the pointer is over a row")
        };
        assert_eq!(left_tabs.contains(&row), turn % 2 == 0);
        assert_eq!(
            (
                super::incoming::kept(&left.window),
                super::incoming::kept(&right.window)
            ),
            (turn % 2 == 0, turn % 2 == 1)
        );
    }
    strip_drag::note_window_visibility(&left.window, true);
}

#[gpui::test]
fn a_remembered_target_keeps_no_window_alive(cx: &mut TestAppContext) {
    let over = Over::start();
    let (browser, _) = with_tabs(cx, 20);
    over.at(&browser, 250.);
    draw(&browser, cx);
    let state = browser.state();
    let window = state.window(browser.window.as_str()).expect("a window");
    let holders = Arc::strong_count(window);
    let aimed_at = super::incoming::forget(&browser.window);
    assert_eq!(aimed_at, Some(Arc::as_ptr(window)));
    assert_eq!(Arc::strong_count(window), holders);
}

#[gpui::test]
fn rows_that_move_within_one_pass_move_the_target(cx: &mut TestAppContext) {
    let over = Over::start();
    let (browser, _) = with_tabs(cx, 30);
    over.at(&browser, 300.);
    draw(&browser, cx);
    let (_, shots) = list_motion::capture_places(|| draw(&browser, cx));
    let shots: Rc<Vec<PlaceShot>> = Rc::new(shots);
    let steps = Rc::new(Cell::new(0.));
    BETWEEN.with_borrow_mut(|between| {
        *between = Some(Rc::new(move |window| {
            steps.set(steps.get() + sidebar::row_pitch());
            let moved = point(0., steps.get());
            list_motion::replay_places(window, &shots, moved);
        }));
    });
    SEEN.with_borrow_mut(Vec::clear);
    draw(&browser, cx);
    let seen = seen_in(&browser.window);
    assert!(seen.len() > 10 && seen[0] != seen[2], "{seen:?}");
}

#[gpui::test]
fn a_frame_looks_for_the_target_once_however_many_rows_it_draws(cx: &mut TestAppContext) {
    let over = Over::start();
    let (browser, _) = with_tabs(cx, 300);
    CHECKING.with(|on| on.set(false));
    for step in 0..12 {
        over.at(&browser, 200. + step as f32 * 7.);
        let (aims, rows) = (incoming_aims(), rows_built());
        draw(&browser, cx);
        assert!(rows_built() - rows > 10);
        assert_eq!(incoming_aims() - aims, 1);
    }
}
