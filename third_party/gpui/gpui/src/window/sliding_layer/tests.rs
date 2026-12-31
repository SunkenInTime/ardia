use super::*;
use crate::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, RequestFrameOptions,
    SpringConfig, SpringState, StyleRefinement, Styled as _, TestAppContext, canvas, div, rgb,
    size,
};
use std::{cell::Cell, rc::Rc};

const PAGE: f32 = 300.;
const SETTLE: Duration = Duration::from_millis(300);
const EPSILON: f32 = 2e-3;

fn layer_at(offset: Pixels) -> SlidingLayer {
    SlidingLayer {
        key: 1,
        motion: LayerMotion::Idle(offset.into()),
    }
}

fn page_spring() -> SpringConfig {
    SpringConfig::new(1936., 88., 1.)
}

fn spring_from(from: f32, target: f32) -> impl Fn(Duration) -> Pixels {
    move |elapsed| {
        let state = SpringState {
            position: from,
            velocity: 0.,
        };
        px(page_spring()
            .step(state, target, elapsed.as_secs_f32())
            .position)
    }
}

#[derive(Clone, Default)]
struct Shown {
    held: f32,
    animation: Option<(Instant, Duration, Vec<f32>)>,
}

impl Shown {
    fn offset(&self, now: Instant) -> f32 {
        let Some((begin, duration, keyframes)) = &self.animation else {
            return self.held;
        };
        let elapsed = now.saturating_duration_since(*begin);
        if elapsed >= *duration {
            return self.held;
        }
        let at = elapsed.as_secs_f32() / duration.as_secs_f32() * (keyframes.len() - 1) as f32;
        let from = (at as usize).min(keyframes.len() - 2);
        keyframes[from] + (keyframes[from + 1] - keyframes[from]) * (at - from as f32)
    }

    fn drive(&mut self, motion: &LayerMotion, now: Instant) {
        self.held = motion.rest();
        self.animation = motion
            .animation(now)
            .map(|settle| (settle.begin_time, settle.duration, settle.keyframes.clone()));
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Touch,
    Drag(f32),
    Settle(f32),
    Cancel,
}

const STEPS: [Step; 6] = [
    Step::Touch,
    Step::Drag(40.),
    Step::Drag(-25.),
    Step::Settle(0.),
    Step::Settle(-PAGE),
    Step::Cancel,
];

const WAITS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_micros(41_700),
    Duration::from_millis(301),
];

fn near(left: f32, right: f32) -> bool {
    (left - right).abs() <= EPSILON
}

fn assert_heads_straight_for_its_target(layer: &SlidingLayer, target: f32, now: Instant) {
    let mut last = (layer.motion.offset(now) - target).abs();
    for part in 1..=40 {
        let distance = (layer.motion.offset(now + SETTLE * part / 40) - target).abs();
        assert!(distance <= last + EPSILON, "{distance} after {last}");
        last = distance;
    }
    assert_eq!(layer.motion.offset(now + SETTLE), target);
}

fn walk(layer: &SlidingLayer, shown: &Shown, now: Instant, depth: usize, walked: &mut usize) {
    *walked += 1;
    if depth == 0 {
        return;
    }
    for wait in WAITS {
        let now = now + wait;
        let before = layer.motion.offset(now);
        assert!(near(shown.offset(now), before), "the screen left the curve");
        for step in STEPS {
            let mut next = layer_at(px(0.));
            next.motion = layer.motion.clone();
            let mut screen = shown.clone();
            let expected = match step {
                Step::Drag(by) => before + by,
                _ => before,
            };
            match step {
                Step::Touch => next.track(px(0.), now),
                Step::Drag(by) => next.track(px(by), now),
                Step::Settle(target) => {
                    next.settle(px(target), SETTLE, now, spring_from(before, target));
                    assert_heads_straight_for_its_target(&next, target, now);
                }
                Step::Cancel => next.cancel(now),
            }
            screen.drive(&next.motion, now);
            assert!(
                near(next.motion.offset(now), expected),
                "{step:?} jumped from {before} to {}",
                next.motion.offset(now)
            );
            assert!(
                near(screen.offset(now), expected),
                "{step:?} jumped on screen"
            );
            assert_eq!(
                screen.animation.is_some(),
                matches!(step, Step::Settle(_)),
                "{step:?} left a stale animation"
            );
            walk(&next, &screen, now, depth - 1, walked);
        }
    }
}

#[test]
fn every_handoff_between_finger_and_animation_is_continuous() {
    let mut walked = 0;
    let layer = layer_at(px(0.));
    walk(&layer, &Shown::default(), Instant::now(), 3, &mut walked);
    assert_eq!(walked, 1 + 18 + 18 * 18 + 18 * 18 * 18);
}

#[test]
fn the_keyframes_follow_the_rust_spring_to_a_tenth_of_a_point() {
    let now = Instant::now();
    let curve = spring_from(PAGE, 0.);
    let mut layer = layer_at(px(PAGE));
    layer.settle(px(0.), SETTLE, now, &curve);
    for step in 0..3_000 {
        let elapsed = Duration::from_micros(100) * step;
        let drift = layer.motion.offset(now + elapsed) - f32::from(curve(elapsed));
        assert!(drift.abs() < 0.1, "{drift} at {elapsed:?}");
    }
}

#[test]
fn a_curve_that_starts_or_ends_elsewhere_still_meets_the_finger_and_the_target() {
    let now = Instant::now();
    let mut layer = layer_at(px(10.));
    layer.settle(px(100.), SETTLE, now, |_| px(50.));
    assert_eq!(layer.motion.offset(now), 10.);
    assert_eq!(layer.motion.offset(now + SETTLE), 100.);
}

#[test]
fn a_settle_that_cannot_animate_holds_still_or_rests_at_its_target() {
    let now = Instant::now();
    let mut layer = layer_at(px(10.));
    layer.settle(px(100.), Duration::ZERO, now, |_| px(0.));
    assert!(layer.motion.animation(now).is_none());
    assert_eq!(layer.motion.offset(now), 100.);
    for (target, value) in [(f32::NAN, 0.), (0., f32::NAN)] {
        layer.settle(px(target), SETTLE, now, |_| px(value));
        assert_eq!(layer.motion, LayerMotion::Idle(100.));
    }
    layer.settle(px(0.), Duration::MAX, now, |_| px(0.));
    assert!(layer.motion.animation(now).is_some());
    assert!(layer.motion.animation(now + LONGEST_SETTLE).is_none());
}

struct Page {
    layer: SlidingLayer,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut layer = layer_at(px(0.));
        layer.motion = self.layer.motion.clone();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let snapshot = window.capture_scene_snapshot(bounds, |window| {
                    let row = Bounds::new(bounds.origin, size(px(20.), px(10.)));
                    window.paint_quad(crate::fill(row, rgb(0x5500aa)));
                });
                assert!(!window.move_sliding_layer(&layer));
                window.paint_sliding_layer(&layer, &snapshot, point(px(0.), px(0.)), bounds, cx);
            },
        )
        .size_full()
    }
}

#[crate::test]
fn a_window_without_layer_motion_paints_the_page_where_the_curve_is(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Page {
        layer: layer_at(px(40.)),
    });
    cx.run_until_parked();
    window
        .update(cx, |_, window, _| {
            assert!(!window.supports_layer_motion());
            let scene = &window.rendered_frame.scene;
            let left = px(40.).scale(window.scale_factor());
            assert!(scene.groups.is_empty());
            assert!(scene.quads.iter().any(|quad| quad.bounds.left() == left));
        })
        .unwrap();
}

#[crate::test]
fn a_page_follows_the_stepped_animation_clock_while_one_is_set(cx: &mut TestAppContext) {
    let start = Instant::now();
    let mut layer = layer_at(px(300.));
    layer.settle(px(0.), Duration::from_secs(1), start, |elapsed| {
        px(300. * (1. - elapsed.as_secs_f32()))
    });
    crate::STEPPED_ANIMATION_CLOCK.set(Some((start, Duration::from_millis(400))));
    let window = cx.add_window(|_, _| Page { layer });
    cx.run_until_parked();
    let left = window.update(cx, |_, window, _| {
        let quads = &window.rendered_frame.scene.quads;
        quads[0].bounds.left().0 / window.scale_factor()
    });
    crate::STEPPED_ANIMATION_CLOCK.set(None);
    let left = left.unwrap();
    assert!((left - 180.).abs() < 0.5, "at {left}");
}

#[derive(Clone, Copy, Debug)]
struct Slid {
    page_width: f32,
    moved: f32,
    offset: f32,
}

const CLIP_LEFT: f32 = 100.;
const PAGE_COLOR: u32 = 0x5500aa;

impl Render for Slid {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let slid = *self;
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                let at = |left: f32, width: f32| {
                    Bounds::new(point(px(left), px(20.)), size(px(width), px(50.)))
                };
                window.with_opacity(Some(0.5), true, |window| {
                    window.paint_quad(crate::fill(at(0., 10.), rgb(0xffffff)));
                });
                let page = at(CLIP_LEFT, slid.page_width);
                let snapshot = window.capture_scene_snapshot(page, |window| {
                    window.paint_quad(crate::fill(page, rgb(PAGE_COLOR)));
                });
                window.paint_sliding_layer(
                    &layer_at(px(slid.offset)),
                    &snapshot,
                    point(px(slid.moved), px(0.)),
                    at(CLIP_LEFT, PAGE),
                    cx,
                );
            },
        )
        .size_full()
    }
}

fn shown_span(cx: &mut TestAppContext, slid: Slid, layered: bool) -> (f32, f32) {
    let window = cx.add_window(|_, _| slid);
    cx.test_window(window.into())
        .set_supports_layer_motion(layered);
    window.update(cx, |_, window, _| window.refresh()).unwrap();
    cx.run_until_parked();
    window
        .update(cx, |_, window, _| {
            let color = crate::Background::from(rgb(PAGE_COLOR));
            let span = |scene: &crate::Scene| {
                let quad = scene.quads.iter().find(|quad| quad.background == color);
                quad.map(|quad| quad.bounds.intersect(&quad.content_mask.bounds))
            };
            let scene = &window.rendered_frame.scene;
            let group = scene.groups.iter().find(|group| group.slide.is_some());
            assert_eq!(group.is_some(), layered, "{slid:?}");
            let shown = match group {
                Some(group) => {
                    let slide = group.slide.unwrap();
                    let layer = scene.composited_groups().pop().expect("its own layer");
                    let mut page = span(&group.content.borrow()).expect("page content");
                    assert_eq!(page.intersect(&layer.bounds), page, "{slid:?}");
                    page.origin.x += slide.page.origin.x + slide.offset;
                    page.intersect(&slide.clip)
                }
                None => span(scene).expect("page content"),
            };
            let scale = window.scale_factor();
            (shown.left().0 / scale, shown.right().0 / scale)
        })
        .unwrap()
}

#[crate::test]
fn a_page_resting_outside_the_clip_slides_into_it_whole(cx: &mut TestAppContext) {
    let slid = |page_width: f32, moved: f32, offset: f32| Slid {
        page_width,
        moved,
        offset,
    };
    for (slid, left, right) in [
        (slid(PAGE, 0., 0.), 0., PAGE),
        (slid(PAGE, PAGE, -PAGE), 0., PAGE),
        (slid(PAGE, PAGE, -120.), 180., PAGE),
        (slid(PAGE, -PAGE, 40.), 0., 40.),
        (slid(2. * PAGE, 0., -100.), 0., PAGE),
    ] {
        let expected = (CLIP_LEFT + left, CLIP_LEFT + right);
        assert_eq!(shown_span(cx, slid, false), expected, "redrawn {slid:?}");
        assert_eq!(shown_span(cx, slid, true), expected, "in a layer {slid:?}");
    }
}

struct CachedPage {
    motion: LayerMotion,
    paints: Rc<Cell<usize>>,
}

impl Render for CachedPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut layer = layer_at(px(0.));
        layer.motion = self.motion.clone();
        let paints = self.paints.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                paints.set(paints.get() + 1);
                let at = |left: f32, width: f32| {
                    Bounds::new(point(px(left), px(20.)), size(px(width), px(50.)))
                };
                window.with_opacity(Some(0.5), true, |window| {
                    window.paint_quad(crate::fill(at(0., 10.), rgb(0xffffff)));
                });
                let page = at(CLIP_LEFT, PAGE);
                let snapshot = window.capture_scene_snapshot(page, |window| {
                    window.paint_quad(crate::fill(page, rgb(PAGE_COLOR)));
                });
                window.paint_sliding_layer(&layer, &snapshot, Point::default(), page, cx);
            },
        )
        .size_full()
    }
}

struct Shell {
    page: Entity<CachedPage>,
    covered: bool,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let filling = StyleRefinement::default().absolute().size_full();
        let cover = self.covered.then(|| {
            div()
                .absolute()
                .top(px(30.))
                .left(px(CLIP_LEFT + 10.))
                .size(px(20.))
                .bg(rgb(0x00ff00))
        });
        div()
            .size_full()
            .relative()
            .child(self.page.clone().cached(filling))
            .children(cover)
    }
}

fn a_withdrawn_layer_resumes(cx: &mut TestAppContext, covers: bool) {
    let paints = Rc::new(Cell::new(0));
    let counted = paints.clone();
    let window = cx.add_window(move |_, cx| Shell {
        page: cx.new(|_| CachedPage {
            motion: LayerMotion::Idle(PAGE),
            paints: counted,
        }),
        covered: false,
    });
    let platform = cx.test_window(window.into());
    platform.set_supports_layer_motion(true);
    let present = || {
        platform.simulate_frame_request(RequestFrameOptions {
            require_presentation: true,
            ..Default::default()
        })
    };
    let offset = |cx: &mut TestAppContext| {
        let shown = window.update(cx, |_, window, _| {
            let mut groups = window.rendered_frame.scene.groups.iter();
            let slide = groups.find_map(|group| group.slide).expect("a slide");
            slide.offset.0 / window.scale_factor()
        });
        shown.unwrap()
    };
    let update = |cx: &mut TestAppContext, change: &dyn Fn(&mut Shell, &mut Context<Shell>)| {
        window.update(cx, |shell, _, cx| change(shell, cx)).unwrap();
    };
    present();
    present();
    update(cx, &|shell, cx| {
        shell.page.update(cx, |page, cx| {
            let mut layer = layer_at(px(PAGE));
            let now = cx.background_executor().now();
            layer.settle(px(0.), Duration::from_secs(1), now, |elapsed| {
                px(PAGE * (1. - elapsed.as_secs_f32()))
            });
            page.motion = layer.motion;
            cx.notify();
        })
    });
    present();
    present();
    assert_eq!(platform.layers_shown(), [1], "composited at first");
    let composited_paints = paints.get();

    cx.background_executor
        .advance_clock(Duration::from_millis(400));
    if !covers {
        platform.withhold_layer_drawables();
    }
    update(cx, &|shell, cx| {
        shell.covered = covers;
        cx.notify();
    });
    present();
    assert!(platform.layers_shown().is_empty(), "drawn inline");
    assert_eq!(paints.get(), composited_paints, "from cached paint");
    assert!((offset(cx) - 180.).abs() < 0.5, "at {}", offset(cx));

    cx.background_executor
        .advance_clock(Duration::from_millis(100));
    present();
    assert_eq!(paints.get(), composited_paints + 1, "the page draws again");
    assert!((offset(cx) - 150.).abs() < 0.5, "at {}", offset(cx));

    cx.background_executor.advance_clock(Duration::from_secs(1));
    present();
    assert_eq!(offset(cx), 0.);
    let settled = paints.get();
    present();
    present();
    assert_eq!(paints.get(), settled, "a page at rest asks for no frames");
}

#[crate::test]
fn a_page_covered_after_its_layer_was_shown_keeps_moving(cx: &mut TestAppContext) {
    a_withdrawn_layer_resumes(cx, true);
}

#[crate::test]
fn a_page_whose_layer_loses_its_drawable_keeps_moving(cx: &mut TestAppContext) {
    a_withdrawn_layer_resumes(cx, false);
}
