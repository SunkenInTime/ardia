use std::hash::{Hash, Hasher};

use gpui::{
    AnyElement, App, Bounds, EntityId, IntoElement, Pixels, Point, SceneSnapshot, SlidingLayer,
    Styled, Window, canvas, point, px,
};
use state::ProfileId;
use theme::layout::sidebar;

use super::with_pager;
use crate::window::chrome::Chrome;

crate::window::forget::window_state! {
    static WATCHED: std::collections::HashMap<String, ()>;
}

fn key(window: &str, profile: &ProfileId) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("sidebar-page-layer", window, profile).hash(&mut hasher);
    hasher.finish()
}

pub(crate) fn layer(window: &str, profile: &ProfileId, slot: usize, width: f32) -> SlidingLayer {
    let width = f32::from(crate::scale::px(width));
    SlidingLayer {
        key: key(window, profile),
        motion: with_pager(window, |pager| pager.layer_motion(slot, width)),
    }
}

fn rest(page: Pixels, clip: Bounds<Pixels>, window: &Window) -> Option<Pixels> {
    let inset = crate::scale::px(sidebar::INSET);
    let whole = (clip.size.width - page - inset * 2.).abs() < px(1.);
    let scale = window.scale_factor();
    let left = f32::from(clip.left() + inset);
    whole.then(|| px((left * scale).round() / scale))
}

pub(crate) fn paint(
    layer: Option<&SlidingLayer>,
    snapshot: &SceneSnapshot,
    (page, captured_at): (Bounds<Pixels>, Point<Pixels>),
    clip: Bounds<Pixels>,
    window: &mut Window,
    cx: &App,
) {
    let moved = page.origin - captured_at;
    match layer.zip(rest(page.size.width, clip, window)) {
        Some((layer, left)) => {
            let rest = point(left - captured_at.x, moved.y);
            window.paint_sliding_layer(layer, snapshot, rest, clip, cx);
        }
        None => window.replay_scene_snapshot_translated(snapshot, moved, clip),
    }
}

pub(crate) fn follow(id: &str, order: &[ProfileId], width: f32, window: &mut Window) {
    if !window.supports_layer_motion() {
        return;
    }
    let position = with_pager(id, |pager| pager.swipe.last_position());
    for slot in crate::sidebar::visible_slots(position, order.len()) {
        window.move_sliding_layer(&layer(id, &order[slot], slot, width));
    }
}

pub(crate) fn play_whole_settle(id: &str, order: &[ProfileId], window: &Window) -> bool {
    let (position, target, library) = with_pager(id, |pager| {
        let library = pager.settles_beside_library();
        (
            pager.swipe.last_position(),
            pager.swipe.settling_to(),
            library,
        )
    });
    let slots = crate::sidebar::visible_slots(position, order.len());
    !library
        && target.is_some_and(|target| position.floor() <= target && target <= position.ceil())
        && !slots.is_empty()
        && slots
            .iter()
            .all(|slot| window.plays_sliding_layer(key(id, &order[*slot])))
}

pub(crate) fn until_landed(c: &Chrome) -> AnyElement {
    let id = c.window.id.as_str().to_owned();
    let order = c.state.profile_order.clone();
    canvas(
        move |_, window, _| {
            if WATCHED.with_borrow_mut(|watched| watched.insert(id.clone(), ()).is_none()) {
                watch(id, order, window.current_view(), window);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
    .into_any_element()
}

fn watch(id: String, order: std::sync::Arc<Vec<ProfileId>>, pane: EntityId, window: &Window) {
    window.on_next_frame(move |window, cx| {
        let now = crate::sidebar::motion_clock::now();
        if super::swiping(&id, now) && play_whole_settle(&id, &order, window) {
            with_pager(&id, |pager| pager.last_slide_frame = Some(now));
            watch(id, order, pane, window);
        } else {
            WATCHED.with_borrow_mut(|watched| watched.remove(&id));
            cx.notify(pane);
        }
    });
}
