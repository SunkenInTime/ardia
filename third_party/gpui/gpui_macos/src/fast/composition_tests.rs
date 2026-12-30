use super::{
    HandedMoveStep, HandedWindowMove, handed_move_step, native_move_declined, whole_scene_layer,
    window_move_follows_press,
};
use gpui::{
    AppContext as _, Bounds, ComposedSceneLayer, CompositionSurfaceId, ContentMask, Context,
    DevicePixels, IntoElement, ParentElement as _, PlatformHeadlessRenderer as _, Quad, Render,
    ScaledPixels, Scene, Styled as _, TestAppContext, Window, div, point, px, size,
};
use objc2_foundation::NSPoint;

use objc2_app_kit::NSEventType;

use crate::metal_renderer::MetalHeadlessRenderer;

#[gpui::test]
fn whole_scene_with_empty_layers_matches_balanced_replay(cx: &mut TestAppContext) {
    struct View;
    impl Render for View {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size(px(64.)).bg(gpui::white()).child(
                div()
                    .size(px(64.))
                    .rounded(px(24.))
                    .overflow_hidden()
                    .child(div().size(px(64.)).bg(gpui::black())),
            )
        }
    }

    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| cx.new(|_| View))
            .unwrap()
    });
    let mut renderer = MetalHeadlessRenderer::new().unwrap();
    window
        .update(cx, |_, window, cx| {
            window.draw(cx);
            let scene = window.painted_scene();
            assert!(
                !scene.layers.frames.is_empty(),
                "rounded clips were compiled"
            );
            let full = ComposedSceneLayer {
                surface: CompositionSurfaceId::default(),
                ranges: vec![0..scene.len()],
            };
            let empty = ComposedSceneLayer {
                surface: CompositionSurfaceId::default(),
                ranges: vec![],
            };

            // The existing layer_scene path replays the original operations,
            // including rounded clips, and finishes the new surface scene.
            let mut replayed = Scene::default();
            replayed
                .replay_balanced(full.ranges[0].clone(), scene)
                .unwrap();
            replayed.finish();

            let side = (64. * window.scale_factor()) as i32;
            let extent = size(DevicePixels(side), DevicePixels(side));
            let expected = renderer.render_scene_to_image(&replayed, extent).unwrap();
            for (layers, expected_target) in [
                (vec![full.clone(), empty.clone()], 0),
                (vec![empty.clone(), full.clone()], 1),
                (vec![full.clone()], 0),
                (vec![empty.clone(), full, empty], 1),
            ] {
                let (target_index, borrowed) = whole_scene_layer(scene, &layers).unwrap();
                assert_eq!(target_index, expected_target);
                assert!(std::ptr::eq(borrowed, scene));
                let actual = renderer.render_scene_to_image(borrowed, extent).unwrap();
                assert_eq!(actual.as_raw(), expected.as_raw());
                assert_eq!(actual.get_pixel(1, 1).0, [255, 255, 255, 255]);
                assert_eq!(
                    actual.get_pixel(side as u32 / 2, side as u32 / 2).0,
                    [0, 0, 0, 255]
                );
            }
        })
        .unwrap();
}

#[test]
fn partial_or_split_layers_require_replay_even_when_primitives_match() {
    let mut scene = Scene::default();
    let bounds = Bounds::new(
        point(ScaledPixels(0.), ScaledPixels(0.)),
        size(ScaledPixels(64.), ScaledPixels(64.)),
    );
    scene.push_layer(bounds);
    scene.insert_primitive(Quad {
        bounds,
        content_mask: ContentMask { bounds },
        ..Default::default()
    });
    scene.pop_layer();
    scene.finish();
    let len = scene.len();
    let layer = |ranges| ComposedSceneLayer {
        surface: CompositionSurfaceId::default(),
        ranges,
    };
    // The inner range has the same sole primitive, but must restore its layer.
    for layers in [
        vec![layer(vec![1..len - 1])],
        vec![layer(vec![0..len - 1])],
        vec![layer(vec![1..len])],
        vec![layer(vec![0..1, 1..len])],
        vec![layer(vec![0..len]), layer(vec![0..len])],
        vec![layer(vec![0..len]), layer(vec![1..len - 1])],
        vec![layer(vec![0..len]), layer(vec![0..0])],
        vec![layer(vec![])],
        vec![layer(vec![]), layer(vec![])],
        vec![layer(vec![0..len + 1])],
        vec![],
    ] {
        assert!(whole_scene_layer(&scene, &layers).is_none(), "{layers:?}");
    }

    let mut empty = Scene::default();
    empty.finish();
    assert!(whole_scene_layer(&empty, &[layer(vec![])]).is_none());
    for (layers, expected_target) in [
        (vec![layer(vec![0..0])], 0),
        (vec![layer(vec![]), layer(vec![0..0]), layer(vec![])], 1),
    ] {
        let (target_index, borrowed) = whole_scene_layer(&empty, &layers).unwrap();
        assert_eq!(target_index, expected_target);
        assert!(std::ptr::eq(borrowed, &empty));
    }
    assert!(whole_scene_layer(&empty, &[layer(vec![0..0]), layer(vec![0..0])]).is_none());
}

#[test]
fn a_window_move_started_by_a_drag_follows_the_press_that_began_it() {
    assert!(window_move_follows_press(NSEventType::LeftMouseDragged));
    for current in [
        NSEventType::LeftMouseDown,
        NSEventType::RightMouseDown,
        NSEventType::LeftMouseUp,
        NSEventType::MouseMoved,
        NSEventType::KeyDown,
    ] {
        assert!(!window_move_follows_press(current), "{current:?}");
    }
}

fn handed(following: bool) -> HandedWindowMove {
    HandedWindowMove {
        serial: 7,
        pointer: NSPoint::new(400., 300.),
        origin: NSPoint::new(100., 50.),
        following,
        travelled: false,
    }
}

#[test]
fn a_window_move_macos_declines_with_the_button_held_is_followed_from_the_press() {
    let waiting = handed(false);
    assert!(native_move_declined(&waiting, 7, true));
    assert!(!native_move_declined(&waiting, 7, false));
    assert!(!native_move_declined(&waiting, 8, true));
    assert!(!native_move_declined(&handed(true), 7, true));
    assert_eq!(
        handed(true).origin_at(NSPoint::new(484., 277.)),
        Some(NSPoint::new(184., 27.))
    );
}

#[test]
fn a_double_click_wobble_never_moves_a_followed_window() {
    let mut followed = handed(true);
    assert_eq!(followed.origin_at(NSPoint::new(402., 301.)), None);
    assert_eq!(followed.origin_at(NSPoint::new(400., 303.)), None);
    assert_eq!(
        followed.origin_at(NSPoint::new(404., 300.)),
        Some(NSPoint::new(104., 50.))
    );
    assert_eq!(
        followed.origin_at(NSPoint::new(401., 300.)),
        Some(NSPoint::new(101., 50.))
    );
}

#[test]
fn only_a_followed_move_takes_the_drags_and_the_release_ends_it() {
    let following = handed(true);
    let waiting = handed(false);
    assert_eq!(
        handed_move_step(Some(&following), NSEventType::LeftMouseDragged),
        HandedMoveStep::Follow
    );
    assert_eq!(
        handed_move_step(Some(&following), NSEventType::LeftMouseUp),
        HandedMoveStep::FollowAndRelease
    );
    assert_eq!(
        handed_move_step(Some(&waiting), NSEventType::LeftMouseDragged),
        HandedMoveStep::Pass
    );
    assert_eq!(
        handed_move_step(Some(&waiting), NSEventType::LeftMouseUp),
        HandedMoveStep::Release
    );
    for move_state in [&following, &waiting] {
        assert_eq!(
            handed_move_step(Some(move_state), NSEventType::LeftMouseDown),
            HandedMoveStep::Release
        );
        assert_eq!(
            handed_move_step(Some(move_state), NSEventType::MouseMoved),
            HandedMoveStep::Pass
        );
    }
    assert_eq!(
        handed_move_step(None, NSEventType::LeftMouseDragged),
        HandedMoveStep::Pass
    );
}
