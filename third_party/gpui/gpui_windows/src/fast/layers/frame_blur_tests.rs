use gpui::{Background, frame_blur};

use super::*;
use crate::fast::partial::Partial;

const WHITE: u32 = 0xffffffff;
const RED: u32 = 0xff0000ff;

fn harness() -> Option<Harness> {
    let harness = Harness::new();
    assert!(
        harness.is_some()
            || std::env::var_os("CI").is_none()
            || std::env::var_os("ARDIA_ALLOW_NO_GPU_TESTS").is_some(),
        "the frame blur pixel tests need Direct3D 11 or WARP in CI"
    );
    harness
}

fn fill(bounds: Bounds<ScaledPixels>, color: u32) -> Quad {
    quad(bounds, Hsla::from(rgba(color)))
}

fn blur(area: Bounds<ScaledPixels>, top: f32, bottom: f32, opacity: f32) -> Vec<Quad> {
    let reach = Background::frame_blur_reach(4.);
    let below = area.bottom().0 - bottom - reach;
    [(area.top().0, top, 4.), (below, bottom, -4.)]
        .into_iter()
        .filter(|(_, depth, _)| *depth > 0.)
        .map(|(y, depth, radius)| Quad {
            background: frame_blur(radius).opacity(opacity),
            ..quad(
                sp(area.left().0, y, area.size.width.0, depth + reach),
                Hsla::default(),
            )
        })
        .collect()
}

fn edges(top: f32, bottom: f32, opacity: f32) -> Scene {
    let mut scene = Scene::default();
    scene.insert_primitive(fill(sp(0., 0., 24., 64.), WHITE));
    scene.insert_primitive(fill(sp(24., 0., 24., 64.), 0x000000ff));
    for quad in blur(sp(0., 0., 48., 64.), top, bottom, opacity) {
        scene.insert_primitive(quad);
    }
    scene
}

fn render(harness: &mut Harness, mut scene: Scene, side: (i32, i32), depth: bool) -> Vec<u8> {
    scene.finish();
    let extent = device_size(side.0, side.1);
    if depth {
        harness.render_with_depth(&scene, extent, rgba(WHITE))
    } else {
        harness.render(&scene, extent, rgba(WHITE))
    }
}

fn assert_only_covers(
    covered: &[u8],
    bare: &[u8],
    width: usize,
    cover: &dyn Fn(usize, usize) -> bool,
    what: &str,
) {
    for index in 0..bare.len() / 4 {
        let (x, y) = (index % width, index / width);
        let expected = if cover(x, y) {
            [255, 0, 0, 255]
        } else {
            pixel(bare, width, x, y)
        };
        assert_eq!(pixel(covered, width, x, y), expected, "{what} at {x},{y}");
    }
}

#[test]
fn ordinary_frames_and_two_blurred_edges_keep_their_opaque_runs_inline() {
    use crate::fast::frame_blur::{contains, opaque_runs};

    for count in 0..=5 {
        let mut scene = edges(0., 0., 1.);
        for _ in 0..count {
            for quad in blur(sp(0., 0., 48., 64.), 16., 0., 1.) {
                scene.insert_primitive(quad);
            }
        }
        scene.finish();
        let runs = opaque_runs(&scene, contains(&scene));
        assert_eq!(runs.len(), count + 1);
        assert_eq!(runs[0], 0..2);
        assert!(
            runs.iter()
                .skip(1)
                .cloned()
                .eq((2..2 + count as u32).map(|i| i..i + 1))
        );
        if count <= 2 {
            assert!(!runs.spilled());
        }
    }
}

#[test]
fn a_frame_blur_softens_only_the_active_edges() {
    let Some(mut harness) = harness() else {
        return;
    };
    for depth in [false, true] {
        for (top, bottom) in [(16., 16.), (0., 16.), (16., 0.), (0., 0.)] {
            let image = render(&mut harness, edges(top, bottom, 1.), (48, 64), depth);
            for (y, blurred) in [(4, top > 0.), (32, false), (60, bottom > 0.)] {
                let left = pixel(&image, 48, 23, y)[0];
                let right = pixel(&image, 48, 24, y)[0];
                assert!(left > right, "y={y}: {left}, {right}");
                assert_eq!(left < 253 && right > 2, blurred, "y={y}: {left}, {right}");
                assert_eq!(pixel(&image, 48, 2, y), [255; 4], "y={y}");
                assert_eq!(pixel(&image, 48, 45, y), [0, 0, 0, 255], "y={y}");
            }
        }
    }
}

#[test]
fn a_fading_frame_blur_mixes_with_the_sharp_frame() {
    let Some(mut harness) = harness() else {
        return;
    };
    for depth in [false, true] {
        let [sharp, half, full] = [0., 0.5, 1.]
            .map(|opacity| render(&mut harness, edges(16., 16., opacity), (48, 64), depth));
        assert_ne!(sharp, full);
        for (at, shown) in half.iter().enumerate() {
            let mixed = (u16::from(sharp[at]) + u16::from(full[at])) / 2;
            let shown = u16::from(*shown);
            assert!(shown.abs_diff(mixed) <= 2, "{at}: {shown}, not {mixed}");
        }
    }
}

#[test]
fn a_frame_blur_samples_only_what_was_painted_before_it() {
    let Some(mut harness) = harness() else {
        return;
    };
    let inside = [sp(20., 4., 8., 4.)];
    let past_the_edges = [sp(20., 4., 8., 3.), sp(20., 57., 8., 3.)];
    for depth in [false, true] {
        for (reach, areas) in [(16., &inside[..]), (3., &past_the_edges[..])] {
            let bare = render(&mut harness, edges(reach, reach, 1.), (48, 64), depth);
            for shadows in [false, true] {
                let mut scene = edges(reach, reach, 1.);
                for &bounds in areas {
                    if shadows {
                        scene.insert_primitive(Shadow {
                            order: 0,
                            blur_radius: ScaledPixels(0.),
                            bounds,
                            corner_radii: Corners::default(),
                            content_mask: ContentMask { bounds },
                            color: Hsla::from(rgba(RED)),
                            shape_bounds: bounds,
                            shape_corner_radii: Corners::default(),
                            inset: false.into(),
                            knockout: 0,
                        });
                    } else {
                        scene.insert_primitive(fill(bounds, RED));
                    }
                }
                let covered = render(&mut harness, scene, (48, 64), depth);
                let within = |x: usize, y: usize| {
                    let at = point(ScaledPixels(x as f32 + 0.5), ScaledPixels(y as f32 + 0.5));
                    areas.iter().any(|area| area.contains(&at))
                };
                let what = format!("depth {depth}, shadows {shadows}");
                assert_only_covers(&covered, &bare, 48, &within, &what);
            }
        }
    }
}

#[test]
fn a_later_cover_never_hides_what_a_frame_blur_samples() {
    let Some(mut harness) = harness() else {
        return;
    };
    let scene = |cover: bool| {
        let mut scene = Scene::default();
        scene.insert_primitive(fill(sp(0., 0., 256., 256.), WHITE));
        scene.insert_primitive(fill(sp(91., 1., 98., 98.), 0x000000ff));
        for quad in blur(sp(0., 0., 256., 256.), 40., 0., 1.) {
            scene.insert_primitive(quad);
        }
        if cover {
            scene.insert_primitive(fill(sp(90., 0., 100., 100.), RED));
        }
        scene
    };
    for depth in [false, true] {
        let bare = render(&mut harness, scene(false), (256, 256), depth);
        assert!(pixel(&bare, 256, 89, 10)[0] < 253, "the edge is blurred");
        let covered = render(&mut harness, scene(true), (256, 256), depth);
        let within = |x: usize, y: usize| (90..190).contains(&x) && y < 100;
        assert_only_covers(&covered, &bare, 256, &within, &format!("depth {depth}"));
    }
}

fn scrolled(offset: f32, opacity: f32, extra: Option<Quad>) -> Scene {
    let clip = sp(32., 96., 960., 800.);
    let mut scene = Scene::default();
    scene.insert_primitive(fill(sp(0., 0., 1024., 1024.), 0x101418ff));
    for row in 0..14 {
        for column in 0..4 {
            scene.insert_primitive(Quad {
                content_mask: ContentMask { bounds: clip },
                ..fill(
                    sp(
                        60. + 200. * column as f32,
                        90. + 70. * row as f32 + offset,
                        120.,
                        37.,
                    ),
                    0x2266aaff + 0x0c0700 * row + 0x3000 * column,
                )
            });
        }
    }
    if let Some(extra) = extra {
        scene.insert_primitive(extra);
    }
    if opacity > 0. {
        for quad in blur(clip, 24., 24., opacity) {
            scene.insert_primitive(quad);
        }
    }
    scene.finish();
    scene
}

#[test]
fn partial_redraw_under_a_frame_blur_equals_whole_drawing() {
    let Some(mut harness) = harness() else {
        return;
    };
    let mut partial = Partial::enabled();
    let changed = |y: f32, color: u32| Some(fill(sp(300., y, 9., 5.), color));
    let frames = [
        (0., 1., None, None),
        (-48., 1., None, Some(true)),
        (-96., 1., None, Some(true)),
        (-96., 1., changed(104., RED), Some(false)),
        (-96., 1., changed(104., 0x00ff00ff), Some(false)),
        (-96., 1., changed(122., RED), Some(false)),
        (-96., 0.5, changed(122., RED), Some(false)),
        (-96., 0.25, changed(884., RED), Some(false)),
        (-96., 0., None, Some(false)),
        (-96., 1., None, Some(false)),
        (-64., 1., None, Some(true)),
    ];
    for (frame, (offset, opacity, extra, moved)) in frames.into_iter().enumerate() {
        let scene = scrolled(offset, opacity, extra);
        let made = partial_frame(&mut harness, &mut partial, &scene, &[]);
        assert_eq!(made.map(|(moved, _)| moved), moved, "frame {frame}");
    }
}

#[cfg(feature = "test-support")]
struct ClippedEdges {
    cover: bool,
}

#[cfg(feature = "test-support")]
impl gpui::Render for ClippedEdges {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement as _, Styled as _, div};
        let content = gpui::canvas(
            |_, _, _| (),
            |bounds, _, window, _| {
                window.paint_quad(gpui::fill(bounds, gpui::white()));
                let mut half = bounds;
                half.size.width = px(32.);
                window.paint_quad(gpui::fill(half, gpui::black()));
                let scale = window.scale_factor();
                let radius = 4. * scale;
                let mut strip = bounds;
                strip.size.height = px(16. + Background::frame_blur_reach(radius) / scale);
                window.paint_quad(gpui::fill(strip, frame_blur(radius)));
            },
        );
        let cover = div().absolute().left(px(28.)).top(px(2.));
        div()
            .relative()
            .size(px(64.))
            .bg(gpui::white())
            .child(
                div()
                    .size(px(64.))
                    .overflow_hidden()
                    .rounded(px(12.))
                    .child(content.size(px(64.))),
            )
            .children(self.cover.then(|| cover.w(px(8.)).h(px(6.)).bg(rgba(RED))))
    }
}

#[cfg(feature = "test-support")]
#[gpui::test]
fn a_frame_blur_in_a_rounded_clip_samples_only_what_was_painted_before_it(
    cx: &mut gpui::TestAppContext,
) {
    let mut harness = Harness::new().expect("the frame blur in a clip needs Direct3D or WARP");
    let mut images = Vec::new();
    let mut scale = 1.;
    for cover in [false, true] {
        let window = cx.add_window(|_, _| ClippedEdges { cover });
        window
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                let scene = window.painted_scene();
                assert!(crate::fast::frame_blur::contains(scene));
                assert!(
                    !scene.quads.iter().any(crate::fast::frame_blur::is_blur),
                    "the blur is inside the rounded clip"
                );
                scale = window.scale_factor();
                let side = (64. * scale) as i32;
                images.push(harness.render_with_depth(scene, device_size(side, side), rgba(WHITE)));
            })
            .unwrap();
    }
    let side = (64. * scale) as usize;
    let at = |value: f32| (value * scale) as usize;
    let edge = pixel(&images[0], side, at(32.) - 1, at(4.))[0];
    assert!(
        (3..253).contains(&edge),
        "the clipped edge is blurred: {edge}"
    );
    let within =
        |x: usize, y: usize| (at(28.)..at(36.)).contains(&x) && (at(2.)..at(8.)).contains(&y);
    assert_only_covers(&images[1], &images[0], side, &within, "after the clip");
}
