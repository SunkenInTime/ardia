use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
use state::Action;
use state::history::HistoryEntry;
use state::windows::WindowKind;
use ui::mock::MockUiHost;
use ui::{UiHost, bind_global_keybindings, open_onboarding_picker};

const PAGES: usize = 20_000;
const HOSTS: usize = 500;
const REDRAWS: u64 = 5;
const SPARE_ALLOCATIONS: u64 = 500;

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

fn note_allocation() {
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
}

struct CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_allocation();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn visited(pages: usize) -> Vec<HistoryEntry> {
    (0..pages)
        .map(|n| {
            serde_json::from_value(serde_json::json!({
                "url": format!("https://site{}.example/{n}", n % HOSTS),
                "visits": 1,
                "lastVisit": n + 1,
            }))
            .unwrap()
        })
        .collect()
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let at = visual.debug_bounds(selector).expect(selector).center();
    visual.simulate_click(at, Modifiers::none());
    visual.run_until_parked();
}

fn allocations_per_redraw(
    cx: &mut TestAppContext,
    clicks: &[&'static str],
    pins_in: &'static str,
    pages: usize,
) -> u64 {
    let host = MockUiHost::fresh();
    host.open_window(WindowKind::Main, None).unwrap();
    let profile = host.store().snapshot().last_active_profile();
    host.store()
        .dispatch(Action::ReplaceHistory {
            profile: profile.clone(),
            entries: visited(pages),
        })
        .unwrap();
    let state = host.store().snapshot();
    assert_eq!(state.history_of(&profile).map_or(0, |h| h.len()), pages);
    cx.update(bind_global_keybindings);
    let shared: Arc<dyn UiHost> = host;
    let window = cx
        .update(|cx| {
            cx.set_reduce_motion(true);
            open_onboarding_picker(shared, true, cx)
        })
        .unwrap();
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(1360.), px(860.)));
    let redraw = |visual: &mut VisualTestContext| {
        visual.update(|window, _| window.refresh());
        visual.run_until_parked();
    };
    redraw(&mut visual);
    click(&mut visual, "onboarding-source-fresh");
    for selector in clicks {
        click(&mut visual, selector);
    }
    for _ in 0..REDRAWS {
        redraw(&mut visual);
    }
    let section = visual.debug_bounds(pins_in).expect(pins_in);
    let gmail = visual.debug_bounds("onboarding-pin-gmail").expect("Gmail");
    assert!(
        section.contains(&gmail.center()),
        "pins are not in {pins_in}"
    );
    let before = ALLOCATIONS.with(Cell::get);
    for _ in 0..REDRAWS {
        redraw(&mut visual);
    }
    let spent = ALLOCATIONS.with(Cell::get) - before;
    visual.update(|window, _| window.remove_window());
    visual.run_until_parked();
    spent / REDRAWS
}

fn redraws_cost_the_same_with_a_large_history(
    cx: &mut TestAppContext,
    clicks: &[&'static str],
    pins_in: &'static str,
) {
    let empty = allocations_per_redraw(cx, clicks, pins_in, 0);
    let large = allocations_per_redraw(cx, clicks, pins_in, PAGES);
    assert!(empty > 0, "nothing was redrawn");
    assert!(
        large <= empty + SPARE_ALLOCATIONS,
        "one redraw makes {empty} allocations with no history and {large} with {PAGES} pages"
    );
}

#[gpui::test]
fn redrawing_the_pins_question_does_not_reread_history(cx: &mut TestAppContext) {
    redraws_cost_the_same_with_a_large_history(
        cx,
        &["onboarding-next", "onboarding-next"],
        "onboarding-active",
    );
}

#[gpui::test]
fn redrawing_the_question_before_pins_does_not_reread_history(cx: &mut TestAppContext) {
    redraws_cost_the_same_with_a_large_history(cx, &["onboarding-next"], "onboarding-peek-after");
}

#[gpui::test]
fn redrawing_the_question_after_skipped_pins_does_not_reread_history(cx: &mut TestAppContext) {
    redraws_cost_the_same_with_a_large_history(
        cx,
        &["onboarding-next", "onboarding-next", "onboarding-skip"],
        "onboarding-peek-before",
    );
}
