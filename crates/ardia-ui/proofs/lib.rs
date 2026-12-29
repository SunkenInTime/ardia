#![cfg(kani)]
#![allow(dead_code)]

mod desktop;
mod row_frames;

mod sidebar {
    pub(crate) mod drag {
        pub(crate) use crate::row_frames::DropSpot;
    }
}

type TabId = u8;
type WindowId = u8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScrollPhase {
    None,
    MayBegin,
    Began,
    Changed,
    Stationary,
    Ended,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryDirection {
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SwipePhase {
    Began,
    Changed,
    Ended,
    Cancelled,
    Swipe,
}

#[derive(Clone, Debug, PartialEq)]
struct PageSwipe {
    tab: TabId,
    phase: SwipePhase,
    direction: HistoryDirection,
    distance: f32,
    dy: f32,
    velocity: f32,
}

#[path = "../src/sidebar/pager/landing.rs"]
mod landing;
#[path = "../../ardia-app/src/page_swipe/owner.rs"]
mod owner;
#[path = "../src/swipe_pager.rs"]
mod swipe_pager;
#[path = "../src/window/swipe_tracker.rs"]
mod swipe_tracker;

extern crate self as gpui;
#[derive(Clone, Copy, PartialEq, Eq)]
enum TouchPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

#[path = "../../../third_party/gpui/gpui_macos/src/window/drawable_budget.rs"]
mod drawable_budget;
use drawable_budget::PRESENT_RETRIES;
mod layout_writes {
    pub fn in_layout_or_display_callback() -> bool {
        false
    }
}
#[path = "../../../third_party/gpui/gpui_macos/src/window/commit_request.rs"]
mod commit_request;
#[path = "../../../third_party/gpui/gpui_macos/src/display_link/demand.rs"]
mod demand;
mod display_link {
    pub(crate) use crate::demand::FrameDemand;
}
#[path = "../../../third_party/gpui/gpui_macos/src/window/frame_sequences.rs"]
mod frame_sequences;
#[path = "../../../third_party/gpui/gpui_macos/src/display_link/gesture_mode.rs"]
mod gesture_mode;
#[path = "../../../third_party/gpui/gpui_macos/src/display_link/vsync_clock.rs"]
mod vsync_clock;

#[kani::proof]
#[kani::unwind(6)]
fn frame_progress() {
    frame_sequences::check(kani::any());
}

#[path = "../src/primitives/ambient/hold.rs"]
mod ambient_hold;
#[path = "../../ardia-profile/src/record/cadence/waits.rs"]
mod frame_waits;

#[path = "../src/window/swipe_overlay/activity.rs"]
mod activity;
#[path = "../src/window/profile_pager/intent.rs"]
mod intent;

#[path = "../../ardia-app/src/hidden_frames/batch.rs"]
mod hidden_frames;
#[path = "../../ardia-app/src/history_sync/load.rs"]
mod load;
#[path = "../../ardia-app/src/screen_capture/lifecycle.rs"]
mod screen_capture_lifecycle;

#[kani::proof]
fn acquisition_budget() {
    frame_sequences::acquisition(kani::any(), kani::any(), kani::any(), kani::any());
}

#[path = "../../../third_party/gpui/gpui_apple/src/fast/ascii_tables.rs"]
mod ascii_tables;

#[kani::proof]
#[kani::unwind(8)]
fn ascii_table_slots() {
    ascii_tables::check::<4, 6>(kani::any());
}

#[path = "../../../third_party/gpui/gpui_apple/src/metal_renderer/transaction_wait.rs"]
mod transaction_wait;

#[kani::proof]
fn chrome_completion_budget() {
    use std::time::Duration;
    let deferred = kani::any();
    let chrome = kani::any();
    let interval: f64 = kani::any();
    let wait = kani::any::<bool>().then(|| Duration::from_millis(kani::any::<u16>().into()));
    let actual = transaction_wait::budget(deferred, chrome, interval, wait);
    if let Some(wait) = wait {
        assert_eq!(actual, wait);
    } else if !deferred {
        assert_eq!(actual, Duration::from_millis(50));
    } else if chrome {
        assert_eq!(actual, Duration::ZERO);
    } else if interval.is_finite() && interval >= 1.0 / 60.5 {
        assert_eq!(actual, Duration::from_millis(8));
    } else {
        assert_eq!(actual, Duration::from_millis(2));
    }
}

#[path = "../../../third_party/gpui/gpui/src/scene/glass_holes.rs"]
mod glass_holes;

#[kani::proof]
fn glass_hole_clip_preserves_bounds_and_valid_radii() {
    let bounds: [f32; 4] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let mask: [f32; 4] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let radii: [f32; 4] = [kani::any(), kani::any(), kani::any(), kani::any()];
    if let Some(hole) = glass_holes::clip_hole(bounds, mask, radii) {
        assert!(hole.bounds.iter().all(|v| v.is_finite()));
        assert!(hole.clip.iter().all(|v| v.is_finite()));
        assert!(hole.bounds[2] > hole.bounds[0] && hole.bounds[3] > hole.bounds[1]);
        assert!(hole.clip[2] > hole.clip[0] && hole.clip[3] > hole.clip[1]);
        assert!(hole.clip[0] >= bounds[0] && hole.clip[0] >= mask[0]);
        assert!(hole.clip[1] >= bounds[1] && hole.clip[1] >= mask[1]);
        assert!(hole.clip[2] <= bounds[2] && hole.clip[2] <= mask[2]);
        assert!(hole.clip[3] <= bounds[3] && hole.clip[3] <= mask[3]);
        let max_r =
            ((hole.bounds[2] - hole.bounds[0]).min(hole.bounds[3] - hole.bounds[1]) * 0.5).max(0.0);
        for r in hole.radii {
            assert!(r.is_finite() && r >= 0.0 && r <= max_r);
        }
    }
}

fn any_clipped_hole_and_point() -> Option<(glass_holes::HoleRect, f32, f32)> {
    let left_raw: i8 = kani::any();
    let top_raw: i8 = kani::any();
    let w_raw: u8 = kani::any();
    let h_raw: u8 = kani::any();
    kani::assume((-16..=16).contains(&left_raw) && (-16..=16).contains(&top_raw));
    kani::assume((1..=32).contains(&w_raw) && (1..=32).contains(&h_raw));
    let left = f32::from(left_raw);
    let top = f32::from(top_raw);
    let bounds = [left, top, left + f32::from(w_raw), top + f32::from(h_raw)];
    let ml_raw: i8 = kani::any();
    let mt_raw: i8 = kani::any();
    let mw_raw: u8 = kani::any();
    let mh_raw: u8 = kani::any();
    kani::assume((-16..=32).contains(&ml_raw) && (-16..=32).contains(&mt_raw));
    kani::assume((1..=48).contains(&mw_raw) && (1..=48).contains(&mh_raw));
    let ml = f32::from(ml_raw);
    let mt = f32::from(mt_raw);
    let mask = [ml, mt, ml + f32::from(mw_raw), mt + f32::from(mh_raw)];
    let r0: u8 = kani::any();
    let r1: u8 = kani::any();
    let r2: u8 = kani::any();
    let r3: u8 = kani::any();
    kani::assume(r0 <= 16 && r1 <= 16 && r2 <= 16 && r3 <= 16);
    let radii = [f32::from(r0), f32::from(r1), f32::from(r2), f32::from(r3)];
    let hole = glass_holes::clip_hole(bounds, mask, radii)?;
    let px_raw: i8 = kani::any();
    let py_raw: i8 = kani::any();
    kani::assume((-16..=48).contains(&px_raw) && (-16..=48).contains(&py_raw));
    let px = f32::from(px_raw);
    let py = f32::from(py_raw);
    Some((hole, px, py))
}

fn assert_band_lies_inside_rounded_rect(
    band: [f32; 4],
    hole: glass_holes::HoleRect,
    px: f32,
    py: f32,
) {
    if band[2] > band[0]
        && band[3] > band[1]
        && px >= band[0]
        && px <= band[2]
        && py >= band[1]
        && py <= band[3]
    {
        assert!(px >= hole.clip[0] && px <= hole.clip[2]);
        assert!(py >= hole.clip[1] && py <= hole.clip[3]);
        assert!(px >= hole.bounds[0] && px <= hole.bounds[2]);
        assert!(py >= hole.bounds[1] && py <= hole.bounds[3]);
        assert!(!(px < hole.bounds[0] + hole.radii[0] && py < hole.bounds[1] + hole.radii[0]));
        assert!(!(px > hole.bounds[2] - hole.radii[1] && py < hole.bounds[1] + hole.radii[1]));
        assert!(!(px > hole.bounds[2] - hole.radii[2] && py > hole.bounds[3] - hole.radii[2]));
        assert!(!(px < hole.bounds[0] + hole.radii[3] && py > hole.bounds[3] - hole.radii[3]));
        assert!(glass_holes::point_in_rounded_rect(px, py, hole));
    }
}

#[kani::proof]
fn glass_hole_horizontal_band_lies_inside_rounded_rect() {
    let Some((hole, px, py)) = any_clipped_hole_and_point() else {
        return;
    };
    let [horizontal, _vertical] = glass_holes::inscribed_bands(hole);
    assert_band_lies_inside_rounded_rect(horizontal, hole, px, py);
}

#[kani::proof]
fn glass_hole_vertical_band_lies_inside_rounded_rect() {
    let Some((hole, px, py)) = any_clipped_hole_and_point() else {
        return;
    };
    let [_horizontal, vertical] = glass_holes::inscribed_bands(hole);
    assert_band_lies_inside_rounded_rect(vertical, hole, px, py);
}

#[kani::proof]
fn glass_hole_subtract_band_preserves_uncovered_points() {
    let piece: [f32; 4] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let band: [f32; 4] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let px: f32 = kani::any();
    let py: f32 = kani::any();
    kani::assume(piece.iter().all(|v| v.is_finite()));
    kani::assume(band.iter().all(|v| v.is_finite()));
    kani::assume(px.is_finite() && py.is_finite());
    kani::assume(piece[2] > piece[0] && piece[3] > piece[1]);
    kani::assume(band[2] > band[0] && band[3] > band[1]);
    kani::assume(px >= piece[0] && px <= piece[2] && py >= piece[1] && py <= piece[3]);
    let (out, count) = glass_holes::subtract_band(piece, band);
    assert!(count <= 4);
    let mut covered_by_remaining = false;
    let check_item = |item: [f32; 4], covered: &mut bool| {
        assert!(item[2] > item[0] && item[3] > item[1]);
        assert!(item[0] >= piece[0] && item[1] >= piece[1]);
        assert!(item[2] <= piece[2] && item[3] <= piece[3]);
        if px >= item[0] && px <= item[2] && py >= item[1] && py <= item[3] {
            *covered = true;
        }
    };
    if count > 0 {
        check_item(out[0], &mut covered_by_remaining);
    }
    if count > 1 {
        check_item(out[1], &mut covered_by_remaining);
    }
    if count > 2 {
        check_item(out[2], &mut covered_by_remaining);
    }
    if count > 3 {
        check_item(out[3], &mut covered_by_remaining);
    }
    let in_band = px >= band[0] && px <= band[2] && py >= band[1] && py <= band[3];
    assert!(in_band || covered_by_remaining);
}
