use gpui::{
    AnyElement, Bounds, BoxShadow, ContentMask, Corners, IntoElement, Pixels, Styled, Window,
    canvas, point, px, size,
};

pub const MAX_CORNER_BANDS: usize = 64;
const MAX_KNOCKOUT_OFFSET: f32 = 511.0;
const DEVICE_EDGE_SLACK: f32 = 1.0 / 64.0;

pub fn outer_glow(radius: Pixels, shadows: Vec<BoxShadow>) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| paint_outer_glow(window, bounds, radius, &shadows),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

fn supports_native_knockout(shadows: &[BoxShadow], scale_factor: f32) -> bool {
    if !scale_factor.is_finite() || scale_factor <= 0.0 {
        return false;
    }
    shadows.iter().all(|s| {
        s.inset
            || (s.spread_radius == Pixels::ZERO
                && (f32::from(s.offset.x) * scale_factor).abs() <= MAX_KNOCKOUT_OFFSET
                && (f32::from(s.offset.y) * scale_factor).abs() <= MAX_KNOCKOUT_OFFSET)
    })
}

pub fn paint_outer_glow(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: Pixels,
    shadows: &[BoxShadow],
) {
    if supports_native_knockout(shadows, window.scale_factor()) {
        let raw_radius = f32::from(radius);
        let safe_radius = px(if raw_radius.is_finite() {
            raw_radius.max(0.0)
        } else {
            0.0
        });
        let corner_radii = Corners::all(safe_radius).clamp_radii_for_quad_size(bounds.size);
        window.paint_drop_shadows_outside(bounds, corner_radii, shadows);
        return;
    }
    let outset = shadows
        .iter()
        .filter(|s| !s.inset)
        .map(|s| {
            f32::from(s.blur_radius) * 3.0
                + f32::from(s.spread_radius).abs()
                + f32::from(s.offset.x).abs()
                + f32::from(s.offset.y).abs()
                + 4.0
        })
        .fold(0.0_f32, f32::max);
    if outset <= 0.0 {
        return;
    }
    let scale_factor = window.scale_factor();
    let bands = corner_bands(f32::from(radius), scale_factor);
    for region in outside_regions(bounds, f32::from(radius), outset, bands, scale_factor) {
        window.with_content_mask(Some(ContentMask { bounds: region }), |window| {
            window.paint_drop_shadows(bounds, Corners::all(radius), shadows);
        });
    }
}

pub fn corner_bands(radius: f32, scale_factor: f32) -> usize {
    if !radius.is_finite() || !scale_factor.is_finite() || radius <= 0.0 || scale_factor <= 0.0 {
        return 0;
    }
    ((radius * scale_factor).ceil() as usize).clamp(1, MAX_CORNER_BANDS)
}

pub fn outside_regions(
    bounds: Bounds<Pixels>,
    radius: f32,
    outset: f32,
    bands: usize,
    scale_factor: f32,
) -> Vec<Bounds<Pixels>> {
    if !(scale_factor.is_finite() && scale_factor > 0.0) {
        return Vec::new();
    }
    let s = scale_factor;
    let snap = |logical: f32| round_half_toward_zero(logical * s);
    let left = snap(f32::from(bounds.origin.x));
    let top = snap(f32::from(bounds.origin.y));
    let right = snap(f32::from(bounds.origin.x + bounds.size.width));
    let bottom = snap(f32::from(bounds.origin.y + bounds.size.height));
    let reach = (outset * s).ceil();
    if !(right > left && bottom > top && reach > 0.0) {
        return Vec::new();
    }
    let slack = DEVICE_EDGE_SLACK / s;
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Bounds::new(
            point(px(x0 / s + slack), px(y0 / s + slack)),
            size(
                px((x1 - x0) / s - 2.0 * slack),
                px((y1 - y0) / s - 2.0 * slack),
            ),
        )
    };
    let mut regions = vec![
        rect(left - reach, top - reach, right + reach, top),
        rect(left - reach, bottom, right + reach, bottom + reach),
        rect(left - reach, top, left, bottom),
        rect(right, top, right + reach, bottom),
    ];
    let r = (radius * s).clamp(0.0, (right - left).min(bottom - top) / 2.0);
    if r.is_nan() || r <= 0.0 || bands == 0 {
        return regions;
    }
    let edge = |k: usize| round_half_toward_zero(k as f32 * r / bands as f32);
    for k in 0..bands {
        let (near, far) = (edge(k), edge(k + 1));
        if far <= near {
            continue;
        }
        let rise = (r - far).max(0.0);
        let notch = (r - (r * r - rise * rise).max(0.0).sqrt()).ceil();
        if notch <= 0.0 {
            continue;
        }
        regions.push(rect(left, top + near, left + notch, top + far));
        regions.push(rect(right - notch, top + near, right, top + far));
        regions.push(rect(left, bottom - far, left + notch, bottom - near));
        regions.push(rect(right - notch, bottom - far, right, bottom - near));
    }
    regions
}

fn round_half_toward_zero(value: f32) -> f32 {
    (value.abs() - 0.5).ceil().copysign(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside_rounded(x: f32, y: f32, b: (f32, f32, f32, f32), r: f32) -> bool {
        let (l, t, w, h) = b;
        if x <= l || y <= t || x >= l + w || y >= t + h {
            return false;
        }
        let cx = x.clamp(l + r, l + w - r);
        let cy = y.clamp(t + r, t + h - r);
        (x - cx).powi(2) + (y - cy).powi(2) < r * r
    }

    fn masks_in_device_pixels(regions: &[Bounds<Pixels>], s: f32) -> Vec<[i32; 4]> {
        regions
            .iter()
            .map(|b| {
                [
                    (f32::from(b.origin.x) * s).floor() as i32,
                    (f32::from(b.origin.y) * s).floor() as i32,
                    (f32::from(b.origin.x + b.size.width) * s).ceil() as i32,
                    (f32::from(b.origin.y + b.size.height) * s).ceil() as i32,
                ]
            })
            .filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0)
            .collect()
    }

    #[test]
    fn every_pixel_around_the_row_glows_exactly_once_at_any_scale() {
        let radius = 10.0;
        let outset = 49.0;
        for scale in [1.0, 14.0 / 12.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for (x, y, w, h) in [
                (9.0, 100.0, 222.0, 34.0),
                (9.4, 187.3, 170.6, 32.0),
                (-30.6, -12.2, 120.3, 34.0),
                (8.571_429, 111.428_57, 173.142_87, 34.285_717),
            ] {
                let bounds = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
                let regions =
                    outside_regions(bounds, radius, outset, corner_bands(radius, scale), scale);
                let masks = masks_in_device_pixels(&regions, scale);
                let snap = |v: f32| round_half_toward_zero(v * scale);
                let (l, t) = (snap(x), snap(y));
                let (r, b) = (snap(x + w), snap(y + h));
                let shape = (l, t, r - l, b - t);
                let curve = (radius * scale).min((r - l).min(b - t) / 2.0);
                let reach = (outset * scale).ceil();
                let (l, t, r, b, reach) = (l as i32, t as i32, r as i32, b as i32, reach as i32);
                for py in t - reach..b + reach {
                    for px_ in l - reach..r + reach {
                        let lit = masks
                            .iter()
                            .filter(|[x0, y0, x1, y1]| {
                                px_ >= *x0 && px_ < *x1 && py >= *y0 && py < *y1
                            })
                            .count();
                        let at = format!("pixel {px_},{py} at scale {scale} for {x},{y}");
                        assert!(lit <= 1, "{at} glows {lit} times");
                        let corners =
                            [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(dx, dy)| {
                                inside_rounded(px_ as f32 + dx, py as f32 + dy, shape, curve)
                            });
                        let in_box = px_ >= l && px_ < r && py >= t && py < b;
                        if corners.iter().all(|&inside| inside) {
                            assert_eq!(lit, 0, "{at} lights the row");
                        } else if !in_box || corners.iter().all(|&inside| !inside) {
                            assert_eq!(lit, 1, "{at} stays dark outside the row");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_square_or_empty_shape_needs_no_corner_bands() {
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(10.0), px(10.0)));
        assert_eq!(outside_regions(bounds, 0.0, 5.0, 8, 2.0).len(), 4);
        let empty = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(10.0)));
        assert!(outside_regions(empty, 4.0, 5.0, 8, 2.0).is_empty());
        assert!(outside_regions(bounds, 4.0, 5.0, 8, f32::NAN).is_empty());
        assert_eq!(corner_bands(f32::NAN, 2.0), 0);
        assert_eq!(corner_bands(10.0, 2.0), 20);
        assert_eq!(corner_bands(1000.0, 2.0), MAX_CORNER_BANDS);
    }

    struct GlowHarness {
        radius: Pixels,
        shadows: Vec<BoxShadow>,
    }

    impl gpui::Render for GlowHarness {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            use gpui::ParentElement;
            gpui::div().size(px(300.0)).child(
                gpui::div()
                    .relative()
                    .left(px(9.0))
                    .top(px(100.0))
                    .w(px(222.0))
                    .h(px(34.0))
                    .child(outer_glow(self.radius, self.shadows.clone())),
            )
        }
    }

    #[gpui::test]
    fn native_knockout_emits_one_shadow_primitive_per_box_shadow(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let glow = BoxShadow {
            color: gpui::white().opacity(0.15),
            offset: point(px(0.0), px(0.5)),
            blur_radius: px(15.0),
            spread_radius: px(0.0),
            inset: false,
        };
        let handle = cx.add_window(|_, _| GlowHarness {
            radius: px(10.0),
            shadows: vec![glow],
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let shadows = &window.rendered_scene().shadows;
            assert_eq!(shadows.len(), 1);
            let hole = shadows[0]
                .knocked_out_box()
                .expect("native outside-only knockout");
            assert!((hole.origin.x.0 - 9.0 * scale).abs() < 1e-3);
            assert!((hole.origin.y.0 - 100.0 * scale).abs() < 1e-3);
            assert!((hole.size.width.0 - 222.0 * scale).abs() < 1e-3);
            assert!((hole.size.height.0 - 34.0 * scale).abs() < 1e-3);
            assert_eq!(
                shadows[0].shape_corner_radii,
                Corners::all(px(10.0)).scale(scale)
            );
        })
        .unwrap();
    }

    #[gpui::test]
    fn spread_shadow_falls_back_to_outside_regions(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let spread = BoxShadow {
            color: gpui::white().opacity(0.15),
            offset: point(px(0.0), px(0.5)),
            blur_radius: px(15.0),
            spread_radius: px(2.0),
            inset: false,
        };
        let handle = cx.add_window(|_, _| GlowHarness {
            radius: px(10.0),
            shadows: vec![spread],
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let shadows = &window.rendered_scene().shadows;
            assert!(shadows.len() > 4);
            assert!(shadows.iter().all(|s| s.knocked_out_box().is_none()));
        })
        .unwrap();
    }
}
