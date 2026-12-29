use std::{cell::Cell, rc::Rc};

use crate::{
    AnyWindowHandle, AppContext as _, Context, InputEvent as _, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    PinchEvent, Pixels, PlatformInput, Point, Render, ScrollDelta, ScrollEvent,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchDragEvent, TouchPhase,
    Window, div, point, px,
};

fn press_and_move(window: &mut Window, cx: &mut crate::App, to: Point<Pixels>) {
    window.dispatch_event(
        MouseDownEvent {
            position: point(px(10.), px(10.)),
            button: MouseButton::Left,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
    window.dispatch_event(
        MouseMoveEvent {
            position: to,
            pressed_button: Some(MouseButton::Left),
            modifiers: Default::default(),
        }
        .to_platform_input(),
        cx,
    );
}

fn release(window: &mut Window, cx: &mut crate::App, at: Point<Pixels>) {
    window.dispatch_event(
        MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Default::default(),
            click_count: 1,
        }
        .to_platform_input(),
        cx,
    );
}

struct Counter {
    clicks: usize,
}

impl Render for Counter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().id("counter").size_full().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.clicks += 1;
                cx.notify();
            }),
        )
    }
}

fn press(window: &mut Window, cx: &mut crate::App, button: MouseButton) -> bool {
    window
        .dispatch_event(
            MouseDownEvent {
                position: point(px(10.), px(10.)),
                button,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        )
        .invalidated
}

#[crate::test]
fn an_event_reports_invalidating_a_window_that_was_already_dirty(cx: &mut TestAppContext) {
    let window: AnyWindowHandle = cx.add_window(|_, _| Counter { clicks: 0 }).into();
    cx.update_window(window, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(press(window, cx, MouseButton::Left), "a clean window");
        assert!(window.invalidator.is_dirty());
        assert!(
            press(window, cx, MouseButton::Left),
            "a window the last event already dirtied"
        );
        window.draw(cx).clear(cx);
        let still = window.dispatch_event(
            MouseMoveEvent {
                position: point(px(10.), px(10.)),
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        assert!(!still.invalidated, "an event that changes nothing");
    })
    .unwrap();
}

#[crate::test]
fn input_asks_again_for_an_owed_frame_whose_request_was_lost(cx: &mut TestAppContext) {
    let window: AnyWindowHandle = cx.add_window(|_, _| Counter { clicks: 0 }).into();
    let mut platform = cx.test_window(window);
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    for (name, event) in [
        ("scroll", PlatformInput::Scroll(ScrollEvent::default())),
        ("pinch", PlatformInput::Pinch(PinchEvent::default())),
        (
            "touch drag",
            TouchDragEvent {
                phase: TouchPhase::Moved,
                start_position: point(px(10.), px(10.)),
                position: point(px(20.), px(10.)),
            }
            .to_platform_input(),
        ),
    ] {
        cx.update_window(window, |_, window, _| window.refresh())
            .unwrap();
        platform.lose_frame_request();
        for step in 1..=3 {
            let owes_a_frame = cx
                .update_window(window, |_, window, _| window.wants_frame())
                .unwrap();
            assert!(owes_a_frame, "{name} {step}: the frame was never shown");
            platform.lose_frame_request();
            platform.simulate_dispatch(event.clone());
            assert!(
                platform.lose_frame_request(),
                "{name} {step}: input on a window that still owes a frame asks for it again"
            );
        }
    }
}

#[derive(Clone, Copy)]
enum ScrollWork {
    NextFrame,
    Deferred,
}

struct ScrollWorker {
    work: ScrollWork,
}

impl Render for ScrollWorker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let work = self.work;
        div().id("scroller").size_full().on_scroll(cx.listener(
            move |_, _, window, cx| match work {
                ScrollWork::NextFrame => window.on_next_frame(|_, _| {}),
                ScrollWork::Deferred => {
                    let entity = cx.entity_id();
                    cx.defer(move |cx| cx.notify(entity));
                }
            },
        ))
    }
}

fn scroll_reports_invalidated(cx: &mut TestAppContext, work: ScrollWork) -> bool {
    let window: AnyWindowHandle = cx.add_window(move |_, _| ScrollWorker { work }).into();
    let position = point(px(10.), px(10.));
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.draw(cx).clear(cx);
        assert!(!window.invalidator.is_dirty());
    })
    .unwrap();
    cx.test_window(window)
        .simulate_dispatch(
            ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-30.))),
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            }
            .to_platform_input(),
        )
        .expect("a test window hears input")
        .invalidated
}

#[crate::test]
fn a_scroll_that_only_schedules_next_frame_work_reports_invalidated(cx: &mut TestAppContext) {
    assert!(
        scroll_reports_invalidated(cx, ScrollWork::NextFrame),
        "next-frame work is frame demand, so the scroll keeps its latency sample and gesture"
    );
}

#[crate::test]
fn a_scroll_whose_deferred_effect_invalidates_reports_invalidated(cx: &mut TestAppContext) {
    assert!(
        scroll_reports_invalidated(cx, ScrollWork::Deferred),
        "an effect flushed after the handlers ran still belongs to the scroll"
    );
}

struct OccludingPreview;

impl Render for OccludingPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(40.)).occlude()
    }
}

struct OccludedDropTarget {
    dropped: Rc<Cell<bool>>,
}

impl Render for OccludedDropTarget {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let dropped = self.dropped.clone();
        div()
            .size_full()
            .child(
                div()
                    .id("source")
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .size(px(40.))
                    .on_drag((), |_, _, _, cx| cx.new(|_| OccludingPreview)),
            )
            .child(
                div()
                    .id("target")
                    .absolute()
                    .left(px(100.))
                    .top(px(0.))
                    .size(px(100.))
                    .on_drop(move |_: &(), _, _| dropped.set(true)),
            )
    }
}

fn drop_under_occluding_preview(
    cx: &mut TestAppContext,
    moves: &[Point<Pixels>],
    release_at: Point<Pixels>,
) -> bool {
    let dropped = Rc::new(Cell::new(false));
    let window: AnyWindowHandle = cx
        .add_window({
            let dropped = dropped.clone();
            move |_, _| OccludedDropTarget { dropped }
        })
        .into();
    cx.update_window(window, |_, window, cx| {
        window.draw(cx).clear(cx);
        press_and_move(window, cx, moves[0]);
        assert!(cx.has_active_drag());
        for position in &moves[1..] {
            window.draw(cx).clear(cx);
            window.dispatch_event(
                MouseMoveEvent {
                    position: *position,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
        }
        window.draw(cx).clear(cx);
        release(window, cx, release_at);
        assert!(!cx.has_active_drag());
    })
    .unwrap();
    dropped.get()
}

#[crate::test]
fn an_occluding_drag_preview_under_the_cursor_does_not_block_the_drop(cx: &mut TestAppContext) {
    let over_target = point(px(150.), px(40.));
    let moves = [point(px(25.), px(20.)), over_target];
    assert!(drop_under_occluding_preview(cx, &moves, over_target));
}

struct CachedDragPreview(crate::Entity<OccludingPreview>);

impl Render for CachedDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(
            div().child(
                self.0
                    .clone()
                    .cached(crate::StyleRefinement::default().size(px(40.))),
            ),
        )
    }
}

#[crate::test]
fn an_exact_hit_inside_the_drag_preview_does_not_occlude(cx: &mut TestAppContext) {
    let preview_leaf = cx.new(|_| OccludingPreview);
    let preview = cx.new(|_| CachedDragPreview(preview_leaf.clone()));
    let dropped = Rc::new(Cell::new(false));
    let window: AnyWindowHandle = cx
        .add_window({
            let dropped = dropped.clone();
            move |_, _| OccludedDropTarget { dropped }
        })
        .into();
    cx.update_window(window, |_, window, cx| {
        window.draw(cx).clear(cx);
        press_and_move(window, cx, point(px(25.), px(20.)));
        cx.active_drag.as_mut().unwrap().view = preview.into();
        cx.active_drag.as_mut().unwrap().cursor_offset = point(px(10.), px(10.));
        let target = point(px(150.), px(40.));
        window.dispatch_event(
            MouseMoveEvent {
                position: target,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert!(window.view_cache_hit(preview_leaf.entity_id()));
        release(window, cx, target);
    })
    .unwrap();
    assert!(dropped.get());
}

#[crate::test]
fn a_hitbox_layer_never_matches_another_windows_hitbox(cx: &mut TestAppContext) {
    use crate::{Context, HitboxLayer, InteractiveElement, IntoElement, Render, Styled, Window};
    use std::{cell::Cell, rc::Rc};

    struct Marker(Rc<Cell<Option<HitboxLayer>>>);
    impl Render for Marker {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let marker = self.0.clone();
            crate::canvas(
                |_, window, _| window.hitbox_layer(),
                move |_, layer, _, _| marker.set(Some(layer)),
            )
            .size_0()
        }
    }

    struct UnrelatedHitbox;
    impl Render for UnrelatedHitbox {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            crate::div()
                .size_full()
                .on_mouse_down(MouseButton::Left, |_, _, _| {})
        }
    }

    let marker = Rc::new(Cell::new(None));
    let source = cx.add_window(|_, _| Marker(marker.clone()));
    let destination = cx.add_window(|_, _| UnrelatedHitbox);
    let marker = marker.get().expect("the source window painted its marker");
    let release = point(px(50.), px(50.));
    cx.update_window(source.into(), |_, window, _| {
        assert!(marker.is_hovered_at(release, window));
    })
    .unwrap();
    cx.update_window(destination.into(), |_, window, _| {
        assert!(
            !marker.is_hovered_at(release, window),
            "a different window's hitbox must not match the source marker"
        );
    })
    .unwrap();
}
