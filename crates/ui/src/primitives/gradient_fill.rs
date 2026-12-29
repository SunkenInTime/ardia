use gpui::{
    App, Bounds, ContentMask, Corners, Element, GlobalElementId, Hsla, InspectorElementId,
    LayoutId, Pixels, Style, Window, fill, linear_color_stop, linear_gradient, point, size,
};
use smallvec::SmallVec;

use crate::scale::{px, snap_to_device};

pub type GradientStop = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub from: f32,
    pub to: f32,
    pub from_alpha: f32,
    pub to_alpha: f32,
}

pub fn segments(stops: &[GradientStop]) -> SmallVec<[Segment; 6]> {
    let mut sorted: SmallVec<[GradientStop; 6]> = stops
        .iter()
        .filter(|(at, alpha)| at.is_finite() && alpha.is_finite())
        .map(|(at, alpha)| (at.clamp(0.0, 1.0), alpha.clamp(0.0, 1.0)))
        .collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (Some(first), Some(last)) = (sorted.first().copied(), sorted.last().copied()) else {
        return smallvec::smallvec![Segment {
            from: 0.0,
            to: 1.0,
            from_alpha: 1.0,
            to_alpha: 1.0,
        }];
    };
    let mut out: SmallVec<[Segment; 6]> = SmallVec::new();
    let mut push = |from: f32, to: f32, from_alpha: f32, to_alpha: f32| {
        if to <= from {
            return;
        }
        if let Some(prev) = out.last_mut()
            && prev.from_alpha == prev.to_alpha
            && from_alpha == to_alpha
            && prev.to_alpha == from_alpha
        {
            prev.to = to;
            return;
        }
        out.push(Segment {
            from,
            to,
            from_alpha,
            to_alpha,
        });
    };
    push(0.0, first.0, first.1, first.1);
    for pair in sorted.windows(2) {
        push(pair[0].0, pair[1].0, pair[0].1, pair[1].1);
    }
    push(last.0, 1.0, last.1, last.1);
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedClip {
    pub left: f32,
    pub width: f32,
    pub radius: f32,
}

impl RoundedClip {
    pub fn corner(&self, height: f32) -> f32 {
        self.radius
            .max(0.0)
            .min(self.width.max(0.0) / 2.0)
            .min(height.max(0.0) / 2.0)
    }
}

const EDGE_NUDGE: f32 = 1e-3;
const ALPHA_EPS: f32 = 1e-5;
const ALPHA_LEVELS: f32 = 255.0;

pub fn device_edge(edge: Pixels, device: f32, nudge: f32) -> Pixels {
    if device <= 0.0 || !device.is_finite() {
        return edge;
    }
    gpui::px(((f32::from(edge) * device).round() + nudge) / device)
}

fn effective_device(device: f32) -> f32 {
    if device > 0.0 && device.is_finite() {
        device
    } else {
        1.0
    }
}

fn snapped_edge(edge: Pixels, device: f32, nudge: f32) -> Pixels {
    let snapped = snap_to_device(f32::from(edge), device);
    if device <= 0.0 || !device.is_finite() {
        return gpui::px(snapped);
    }
    gpui::px((snapped * device + nudge) / device)
}

fn slice_count(width: f32, device: f32, alpha_delta: f32) -> usize {
    if width <= 0.0 || !width.is_finite() {
        return 0;
    }
    let max_slices = (width * effective_device(device)).ceil().max(1.0) as usize;
    if alpha_delta <= ALPHA_EPS || !alpha_delta.is_finite() {
        return 1;
    }
    let by_alpha = (alpha_delta * ALPHA_LEVELS).ceil().max(1.0) as usize;
    by_alpha.min(max_slices)
}

fn segment_alpha(seg: Segment, span: f32, offset: f32) -> f32 {
    let start = seg.from * span;
    let length = (seg.to - seg.from) * span;
    if length <= 0.0 {
        return seg.to_alpha;
    }
    let t = ((offset - start) / length).clamp(0.0, 1.0);
    seg.from_alpha + (seg.to_alpha - seg.from_alpha) * t
}

fn touches_corner(cell: Bounds<Pixels>, field: Bounds<Pixels>, corner: f32, device: f32) -> bool {
    if corner <= 0.0 {
        return false;
    }
    let pad = gpui::px(corner + 1.0 / effective_device(device));
    let near_x = cell.origin.x < field.origin.x + pad || cell.right() > field.right() - pad;
    let near_y = cell.origin.y < field.origin.y + pad || cell.bottom() > field.bottom() - pad;
    near_x && near_y
}

struct PaintCtx {
    bounds: Bounds<Pixels>,
    field: Option<Bounds<Pixels>>,
    corner: f32,
    device: f32,
    color: Hsla,
}

impl PaintCtx {
    fn rounded_field(&self, cell: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        self.field
            .filter(|field| touches_corner(cell, *field, self.corner, self.device))
    }

    fn paint_vertical(&self, window: &mut Window, cell: Bounds<Pixels>, row: Segment, alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let background = linear_gradient(
            180.,
            linear_color_stop(self.color.opacity(row.from_alpha * alpha), row.from),
            linear_color_stop(self.color.opacity(row.to_alpha * alpha), row.to),
        );
        if let Some(field) = self.rounded_field(cell) {
            window.with_content_mask(Some(ContentMask { bounds: cell }), |window| {
                window.paint_quad(
                    fill(field, background).corner_radii(Corners::all(gpui::px(self.corner))),
                );
            });
        } else {
            let strip = Bounds::new(
                point(cell.origin.x, self.bounds.origin.y),
                size(cell.size.width, self.bounds.size.height),
            );
            window.with_content_mask(Some(ContentMask { bounds: cell }), |window| {
                window.paint_quad(fill(strip, background));
            });
        }
    }

    fn paint_horizontal(
        &self,
        window: &mut Window,
        cell: Bounds<Pixels>,
        column: Segment,
        row_alpha: f32,
    ) {
        if row_alpha <= 0.0 {
            return;
        }
        let width = f32::from(self.bounds.size.width);
        let rounded = self.rounded_field(cell);
        let quad = rounded.unwrap_or(cell);
        let q_left = snap_to_device(f32::from(quad.origin.x), self.device);
        let q_right = snap_to_device(f32::from(quad.right()), self.device);
        let q_w = q_right - q_left;
        if q_w <= 0.0 {
            return;
        }
        let origin_x = f32::from(self.bounds.origin.x);
        let col_left = origin_x + column.from * width;
        let col_right = origin_x + column.to * width;
        let g_left = col_left.max(q_left);
        let g_right = col_right.min(q_right);
        let background = if g_right <= g_left {
            let mid_alpha =
                segment_alpha(column, width, 0.5 * (q_left + q_right) - origin_x) * row_alpha;
            linear_gradient(
                90.,
                linear_color_stop(self.color.opacity(mid_alpha), 0.0),
                linear_color_stop(self.color.opacity(mid_alpha), 1.0),
            )
        } else {
            let p0 = ((g_left - q_left) / q_w).clamp(0.0, 1.0);
            let p1 = ((g_right - q_left) / q_w).clamp(0.0, 1.0);
            let a0 = segment_alpha(column, width, g_left - origin_x) * row_alpha;
            let a1 = segment_alpha(column, width, g_right - origin_x) * row_alpha;
            if p1 <= p0 {
                let mid = 0.5 * (a0 + a1);
                linear_gradient(
                    90.,
                    linear_color_stop(self.color.opacity(mid), 0.0),
                    linear_color_stop(self.color.opacity(mid), 1.0),
                )
            } else {
                linear_gradient(
                    90.,
                    linear_color_stop(self.color.opacity(a0), p0),
                    linear_color_stop(self.color.opacity(a1), p1),
                )
            }
        };
        if let Some(field) = rounded {
            window.with_content_mask(Some(ContentMask { bounds: cell }), |window| {
                window.paint_quad(
                    fill(field, background).corner_radii(Corners::all(gpui::px(self.corner))),
                );
            });
        } else {
            let strip = Bounds::new(
                point(cell.origin.x, self.bounds.origin.y),
                size(cell.size.width, self.bounds.size.height),
            );
            window.with_content_mask(Some(ContentMask { bounds: cell }), |window| {
                window.paint_quad(fill(strip, background));
            });
        }
    }
}

pub struct GradientFill {
    color: Hsla,
    stops: SmallVec<[Segment; 6]>,
    fade: SmallVec<[Segment; 6]>,
    clip: Option<RoundedClip>,
}

pub fn gradient_fill(color: impl Into<Hsla>, stops: &[GradientStop]) -> GradientFill {
    GradientFill {
        color: color.into(),
        stops: segments(stops),
        fade: segments(&[]),
        clip: None,
    }
}

impl GradientFill {
    pub fn fade(mut self, fade: &[GradientStop]) -> Self {
        self.fade = segments(fade);
        self
    }

    pub fn rounded_within(mut self, left: f32, width: f32, radius: f32) -> Self {
        self.clip = Some(RoundedClip {
            left,
            width,
            radius,
        });
        self
    }
}

impl Element for GradientFill {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            position: gpui::Position::Absolute,
            inset: gpui::Edges {
                top: px(0.).into(),
                right: px(0.).into(),
                bottom: px(0.).into(),
                left: px(0.).into(),
            },
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if width <= 0.0 || height <= 0.0 || self.color.a <= 0.0 {
            return;
        }
        let scale = crate::scale::current();
        let device = window.scale_factor();
        let clip = self.clip.map(|clip| RoundedClip {
            left: clip.left * scale,
            width: clip.width * scale,
            radius: clip.radius * scale,
        });
        if let Some(clip) = clip
            && (!clip.left.is_finite()
                || !clip.width.is_finite()
                || !clip.radius.is_finite()
                || clip.width <= 0.0)
        {
            return;
        }
        let field = clip.map(|clip| {
            Bounds::new(
                point(bounds.origin.x + gpui::px(clip.left), bounds.origin.y),
                size(gpui::px(clip.width), bounds.size.height),
            )
        });
        let base = field.unwrap_or(bounds);
        let outer_left = snapped_edge(base.origin.x, device, EDGE_NUDGE);
        let outer_right = snapped_edge(base.right(), device, -EDGE_NUDGE);
        if outer_right <= outer_left {
            return;
        }
        let corner = clip.map_or(0.0, |clip| clip.corner(height));
        let ctx = PaintCtx {
            bounds,
            field,
            corner,
            device,
            color: self.color,
        };
        let clamp_x = |left: Pixels, right: Pixels| (left.max(outer_left), right.min(outer_right));
        for column in &self.fade {
            let peak = column.from_alpha.max(column.to_alpha);
            if peak <= 0.0 {
                continue;
            }
            let mut from = column.from * width;
            let mut to = column.to * width;
            if let Some(clip) = clip {
                from = from.max(clip.left);
                to = to.min(clip.left + clip.width);
            }
            let span = to - from;
            if span <= 0.0 {
                continue;
            }
            let (left, right) = clamp_x(
                device_edge(bounds.origin.x + gpui::px(from), device, EDGE_NUDGE),
                device_edge(bounds.origin.x + gpui::px(to), device, -EDGE_NUDGE),
            );
            if right <= left {
                continue;
            }
            let from_col_alpha = segment_alpha(*column, width, from);
            let to_col_alpha = segment_alpha(*column, width, to);
            let col_delta = (to_col_alpha - from_col_alpha).abs();
            for row in &self.stops {
                let row_peak = row.from_alpha.max(row.to_alpha);
                if row_peak <= 0.0 {
                    continue;
                }
                let top = device_edge(
                    bounds.origin.y + gpui::px(row.from * height),
                    device,
                    EDGE_NUDGE,
                );
                let bottom = device_edge(
                    bounds.origin.y + gpui::px(row.to * height),
                    device,
                    -EDGE_NUDGE,
                );
                if bottom <= top {
                    continue;
                }
                let cell = Bounds::new(point(left, top), size(right - left, bottom - top));
                if col_delta <= ALPHA_EPS {
                    ctx.paint_vertical(window, cell, *row, from_col_alpha);
                } else if (row.to_alpha - row.from_alpha).abs() <= ALPHA_EPS {
                    ctx.paint_horizontal(window, cell, *column, row.from_alpha);
                } else {
                    let slices = slice_count(span, device, col_delta * row_peak * self.color.a);
                    for i in 0..slices {
                        let slice_from = if i == 0 {
                            from
                        } else {
                            from + span * (i as f32 / slices as f32)
                        };
                        let slice_to = if i + 1 == slices {
                            to
                        } else {
                            from + span * ((i + 1) as f32 / slices as f32)
                        };
                        let (slice_left, slice_right) = clamp_x(
                            device_edge(bounds.origin.x + gpui::px(slice_from), device, EDGE_NUDGE),
                            device_edge(bounds.origin.x + gpui::px(slice_to), device, -EDGE_NUDGE),
                        );
                        if slice_right <= slice_left {
                            continue;
                        }
                        let mid = 0.5
                            * (f32::from(slice_left - bounds.origin.x)
                                + f32::from(slice_right - bounds.origin.x));
                        let col_alpha = segment_alpha(*column, width, mid);
                        let slice_cell = Bounds::new(
                            point(slice_left, top),
                            size(slice_right - slice_left, bottom - top),
                        );
                        ctx.paint_vertical(window, slice_cell, *row, col_alpha);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_extend_their_end_colours_to_the_edges() {
        let parts = segments(&[(0.25, 0.0), (0.75, 1.0)]);
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts[0],
            Segment {
                from: 0.0,
                to: 0.25,
                from_alpha: 0.0,
                to_alpha: 0.0
            }
        );
        assert_eq!(
            parts[1],
            Segment {
                from: 0.25,
                to: 0.75,
                from_alpha: 0.0,
                to_alpha: 1.0
            }
        );
        assert_eq!(
            parts[2],
            Segment {
                from: 0.75,
                to: 1.0,
                from_alpha: 1.0,
                to_alpha: 1.0
            }
        );
    }

    #[test]
    fn neighbouring_cells_meet_on_one_device_pixel_edge() {
        for device in [1.0_f32, 2.0, 3.0] {
            for raw in [10.3_f32, 10.5, 33.333, 7.0] {
                let edge = gpui::px(raw);
                let below = f32::from(device_edge(edge, device, -EDGE_NUDGE)) * device;
                let above = f32::from(device_edge(edge, device, EDGE_NUDGE)) * device;
                assert_eq!(below.ceil(), above.floor());
            }
        }
        assert_eq!(device_edge(gpui::px(4.2), 0.0, EDGE_NUDGE), gpui::px(4.2));
    }

    #[test]
    fn a_rounded_clip_never_rounds_past_half_the_field() {
        let clip = RoundedClip {
            left: 40.0,
            width: 200.0,
            radius: 10.0,
        };
        assert_eq!(clip.corner(30.0), 10.0);
        assert_eq!(clip.corner(12.0), 6.0);
        assert_eq!(RoundedClip { width: 8.0, ..clip }.corner(30.0), 4.0);
        assert_eq!(
            RoundedClip {
                radius: -3.0,
                ..clip
            }
            .corner(30.0),
            0.0
        );
    }

    #[test]
    fn no_stops_paint_solid_and_bad_stops_are_ignored() {
        let solid = segments(&[]);
        assert_eq!(solid.len(), 1);
        assert_eq!(solid[0].from_alpha, 1.0);
        let parts = segments(&[(1.0, 0.5), (f32::NAN, 1.0), (0.0, 2.0)]);
        assert_eq!(parts.len(), 1);
        assert_eq!(
            parts[0],
            Segment {
                from: 0.0,
                to: 1.0,
                from_alpha: 1.0,
                to_alpha: 0.5
            }
        );
    }

    #[test]
    fn segments_coalesce_adjacent_flat_stops() {
        let parts = segments(&[
            (0.0, 0.0),
            (0.2, 0.0),
            (0.5, 0.0),
            (0.7, 0.2),
            (0.85, 0.2),
            (1.0, 0.2),
        ]);
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts[0],
            Segment {
                from: 0.0,
                to: 0.5,
                from_alpha: 0.0,
                to_alpha: 0.0
            }
        );
        assert_eq!(
            parts[1],
            Segment {
                from: 0.5,
                to: 0.7,
                from_alpha: 0.0,
                to_alpha: 0.2
            }
        );
        assert_eq!(
            parts[2],
            Segment {
                from: 0.7,
                to: 1.0,
                from_alpha: 0.2,
                to_alpha: 0.2
            }
        );
    }

    #[test]
    fn slice_count_scales_with_alpha_delta_and_caps_at_device_pixels() {
        assert_eq!(slice_count(0.0, 2.0, 1.0), 0);
        assert_eq!(slice_count(-5.0, 2.0, 1.0), 0);
        assert_eq!(slice_count(f32::NAN, 2.0, 1.0), 0);
        assert_eq!(slice_count(600.0, 2.0, 0.0), 1);
        assert_eq!(slice_count(600.0, 2.0, 0.1), 26);
        assert_eq!(slice_count(600.0, 2.0, 1.0), 255);
        assert_eq!(slice_count(4.0, 2.0, 1.0), 8);
        assert_eq!(slice_count(4.0, 0.0, 1.0), 4);
    }

    #[test]
    fn touches_corner_ignores_interior_cells() {
        let field = Bounds::new(
            point(gpui::px(0.0), gpui::px(0.0)),
            size(gpui::px(600.0), gpui::px(30.0)),
        );
        let interior = Bounds::new(
            point(gpui::px(50.0), gpui::px(0.0)),
            size(gpui::px(100.0), gpui::px(30.0)),
        );
        let middle_y = Bounds::new(
            point(gpui::px(0.0), gpui::px(10.0)),
            size(gpui::px(600.0), gpui::px(10.0)),
        );
        let top_left = Bounds::new(
            point(gpui::px(0.0), gpui::px(0.0)),
            size(gpui::px(4.0), gpui::px(6.0)),
        );
        let bottom_right = Bounds::new(
            point(gpui::px(596.0), gpui::px(24.0)),
            size(gpui::px(4.0), gpui::px(6.0)),
        );
        assert!(!touches_corner(interior, field, 8.0, 2.0));
        assert!(!touches_corner(middle_y, field, 8.0, 2.0));
        assert!(touches_corner(top_left, field, 8.0, 2.0));
        assert!(touches_corner(bottom_right, field, 8.0, 2.0));
        assert!(!touches_corner(top_left, field, 0.0, 2.0));
        for device in [1.0_f32, 1.5, 2.0] {
            let boundary = 8.0 + 1.0 / device;
            let at_boundary = Bounds::new(
                point(gpui::px(boundary), gpui::px(0.0)),
                size(gpui::px(20.0), gpui::px(6.0)),
            );
            let inside_boundary = Bounds::new(
                point(gpui::px(boundary - 0.01), gpui::px(0.0)),
                size(gpui::px(20.0), gpui::px(6.0)),
            );
            assert!(!touches_corner(at_boundary, field, 8.0, device));
            assert!(touches_corner(inside_boundary, field, 8.0, device));
        }
    }

    fn paint_quads(
        cx: &mut gpui::TestAppContext,
        width: f32,
        height: f32,
        scale_factor: f32,
        element: impl Fn() -> GradientFill + 'static,
    ) -> Vec<gpui::Quad> {
        use gpui::{AppContext as _, Context, IntoElement, ParentElement, Render, Styled, div};

        struct Host {
            width: f32,
            height: f32,
            build: Box<dyn Fn() -> GradientFill>,
        }

        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .relative()
                    .w(gpui::px(self.width))
                    .h(gpui::px(self.height))
                    .child((self.build)())
            }
        }

        let handle = cx.add_window(|_, _| Host {
            width,
            height,
            build: Box::new(element),
        });
        cx.simulate_window_scale_factor_change(handle.into(), scale_factor);
        cx.update_window(handle.into(), |_, window, _| {
            window.refresh();
        })
        .expect("window");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, _| window.painted_quads())
            .expect("quads")
    }

    fn sample_quad_alpha(quad: &gpui::Quad, x: f32, y: f32) -> Option<f32> {
        let clip = quad.bounds.intersect(&quad.content_mask.bounds);
        let left = clip.origin.x.0;
        let right = clip.right().0;
        let top = clip.origin.y.0;
        let bottom = clip.bottom().0;
        if x < left || x >= right || y < top || y >= bottom {
            return None;
        }
        let value = serde_json::to_value(quad.background).expect("background json");
        let tag = value["tag"].as_str().unwrap_or("");
        if tag == "Solid" {
            return serde_json::from_value::<Hsla>(value["solid"].clone())
                .ok()
                .map(|c| c.a);
        }
        let angle = value["gradient_angle_or_pattern_height"].as_f64()? as f32;
        let c0 = serde_json::from_value::<Hsla>(value["colors"][0]["color"].clone())
            .ok()?
            .a;
        let p0 = value["colors"][0]["percentage"].as_f64()? as f32;
        let c1 = serde_json::from_value::<Hsla>(value["colors"][1]["color"].clone())
            .ok()?
            .a;
        let p1 = value["colors"][1]["percentage"].as_f64()? as f32;
        let u = if (angle - 90.0).abs() < 1e-3 {
            let w = quad.bounds.size.width.0;
            if w <= 0.0 {
                return None;
            }
            (x - quad.bounds.origin.x.0) / w
        } else {
            let h = quad.bounds.size.height.0;
            if h <= 0.0 {
                return None;
            }
            (y - quad.bounds.origin.y.0) / h
        };
        let t = if (p1 - p0).abs() <= f32::EPSILON {
            if u >= p0 { 1.0 } else { 0.0 }
        } else {
            ((u - p0) / (p1 - p0)).clamp(0.0, 1.0)
        };
        Some(c0 + (c1 - c0) * t)
    }

    fn sample_scene(quads: &[gpui::Quad], x: f32, y: f32) -> (usize, f32) {
        let mut hits = 0;
        let mut alpha = 0.0;
        for quad in quads {
            if let Some(a) = sample_quad_alpha(quad, x, y) {
                hits += 1;
                alpha = a;
            }
        }
        (hits, alpha)
    }

    #[gpui::test]
    fn horizontal_fade_on_constant_rows_paints_one_quad_per_segment(cx: &mut gpui::TestAppContext) {
        let color = gpui::hsla(0.8, 0.6, 0.5, 0.8);
        let quads = paint_quads(cx, 600.0, 30.0, 2.0, move || {
            gradient_fill(color, &[(0.0, 1.0), (1.0, 1.0)]).fade(&[
                (0.0, 1.0),
                (0.5, 0.5),
                (1.0, 0.0),
            ])
        });
        assert_eq!(quads.len(), 2);
        assert!(quads.iter().all(|q| q.corner_radii == Corners::default()));
        for (px_x, expected) in [(300.5, 0.6), (600.5, 0.4), (900.5, 0.2)] {
            let (hits, alpha) = sample_scene(&quads, px_x, 30.5);
            assert_eq!(hits, 1, "overlap or gap at x={px_x}");
            assert!(
                (alpha - expected).abs() < 1.0 / 255.0,
                "at x={px_x}: got {alpha}, expected {expected}"
            );
        }
    }

    #[gpui::test]
    fn rounded_fill_only_rounds_corner_slices_and_skips_zero_alpha_rows(
        cx: &mut gpui::TestAppContext,
    ) {
        let color = gpui::hsla(0.8, 0.6, 0.5, 1.0);
        let quads = paint_quads(cx, 600.0, 30.0, 2.0, move || {
            gradient_fill(color, &[(0.0, 0.0), (0.5, 0.0), (1.0, 0.2)])
                .fade(&[(0.0, 0.0), (1.0, 1.0)])
                .rounded_within(0.0, 600.0, 8.0)
        });
        assert!(
            quads.len() < 80,
            "expected bounded quads, got {}",
            quads.len()
        );
        assert!(quads.iter().any(|q| q.corner_radii == Corners::default()));
        assert!(quads.iter().any(|q| q.corner_radii != Corners::default()));
        assert!(
            quads
                .iter()
                .all(|q| q.content_mask.bounds.origin.y >= gpui::ScaledPixels(29.0))
        );
        for x_pt in [30.0_f32, 150.0, 300.0, 450.0, 570.0] {
            for y_pt in [18.0_f32, 24.0, 28.0] {
                let expected = (x_pt / 600.0) * ((y_pt - 15.0) / 15.0 * 0.2);
                let (hits, alpha) = sample_scene(&quads, x_pt * 2.0 + 0.5, y_pt * 2.0 + 0.5);
                assert_eq!(hits, 1, "expected 1 quad at ({x_pt}, {y_pt}), got {hits}");
                assert!(
                    (alpha - expected).abs() < 1.5 / 255.0,
                    "at ({x_pt}, {y_pt}): got {alpha}, expected {expected}"
                );
            }
        }
    }

    #[gpui::test]
    fn rounded_horizontal_fade_aligns_stops_to_snapped_field(cx: &mut gpui::TestAppContext) {
        let color = gpui::hsla(0.8, 0.6, 0.5, 1.0);
        let quads = paint_quads(cx, 200.0, 30.0, 1.0, move || {
            gradient_fill(color, &[(0.0, 1.0), (1.0, 1.0)])
                .fade(&[(0.0, 0.0), (101.0 / 200.0, 0.0), (102.0 / 200.0, 1.0)])
                .rounded_within(100.49, 64.0, 8.0)
        });
        assert!(!quads.is_empty());
        assert!(quads.iter().any(|q| q.corner_radii != Corners::default()));
        let (hits, alpha) = sample_scene(&quads, 101.5, 15.5);
        assert_eq!(hits, 1);
        assert!(
            (alpha - 0.5).abs() < 0.02,
            "expected 0.50 at pixel center 101.5, got {alpha}"
        );
    }

    #[gpui::test]
    fn interior_rows_never_paint_past_snapped_rounded_field_at_fractional_scale(
        cx: &mut gpui::TestAppContext,
    ) {
        let color = gpui::hsla(0.8, 0.6, 0.5, 1.0);
        let quads = paint_quads(cx, 100.0, 30.0, 1.5, move || {
            gradient_fill(color, &[(0.0, 0.2), (0.4, 0.5), (0.6, 0.5), (1.0, 0.8)])
                .fade(&[(0.0, 0.0), (1.0, 1.0)])
                .rounded_within(0.0, 67.0, 8.0)
        });
        assert!(!quads.is_empty());
        let (inside_hits, _) = sample_scene(&quads, 99.5, 22.5);
        assert_eq!(inside_hits, 1, "expected coverage at x=99.5, y=22.5");
        for y in [4.5_f32, 22.5, 40.5] {
            let (outside_hits, _) = sample_scene(&quads, 100.5, y);
            assert_eq!(
                outside_hits, 0,
                "interior row painted past snapped field at x=100.5, y={y}"
            );
        }
    }

    #[gpui::test]
    fn unclipped_horizontal_fade_matches_snapped_bottom_and_right_edges_at_half_pixel_ties(
        cx: &mut gpui::TestAppContext,
    ) {
        let color = gpui::hsla(0.8, 0.6, 0.5, 1.0);
        let bottom_tie = paint_quads(cx, 100.0, 31.0, 1.5, move || {
            gradient_fill(color, &[(0.0, 1.0), (1.0, 1.0)]).fade(&[
                (0.0, 1.0),
                (0.5, 1.0),
                (1.0, 0.0),
            ])
        });
        assert_eq!(sample_scene(&bottom_tie, 30.5, 45.5).0, 1);
        assert_eq!(sample_scene(&bottom_tie, 110.5, 45.5).0, 1);
        assert_eq!(sample_scene(&bottom_tie, 30.5, 46.5).0, 0);
        assert_eq!(sample_scene(&bottom_tie, 110.5, 46.5).0, 0);

        let right_tie = paint_quads(cx, 67.0, 30.0, 1.5, move || {
            gradient_fill(color, &[(0.0, 1.0), (1.0, 1.0)]).fade(&[(0.0, 0.0), (1.0, 1.0)])
        });
        assert_eq!(sample_scene(&right_tie, 99.5, 22.5).0, 1);
        assert_eq!(sample_scene(&right_tie, 100.5, 22.5).0, 0);
    }

    #[gpui::test]
    fn non_finite_rounded_clip_paints_nothing(cx: &mut gpui::TestAppContext) {
        let color = gpui::hsla(0.8, 0.6, 0.5, 1.0);
        let quads = paint_quads(cx, 200.0, 30.0, 2.0, move || {
            gradient_fill(color, &[(0.0, 1.0), (1.0, 1.0)])
                .fade(&[(0.0, 0.0), (1.0, 1.0)])
                .rounded_within(0.0, f32::NAN, 8.0)
        });
        assert!(quads.is_empty());
    }

    #[gpui::test]
    fn sliced_2d_gradient_tiles_without_gaps_or_overlaps_across_scales(
        cx: &mut gpui::TestAppContext,
    ) {
        let color = gpui::hsla(0.6, 0.7, 0.5, 0.6);
        for scale in [1.0_f32, 1.5, 2.0] {
            let quads = paint_quads(cx, 200.0, 30.0, scale, move || {
                gradient_fill(color, &[(0.0, 0.1), (1.0, 0.7)]).fade(&[(0.0, 0.0), (1.0, 1.0)])
            });
            for x_pt in [10.0_f32, 50.0, 100.0, 150.0, 190.0] {
                for y_pt in [5.0_f32, 15.0, 25.0] {
                    let px_x = (x_pt * scale).floor() + 0.5;
                    let px_y = (y_pt * scale).floor() + 0.5;
                    let expected =
                        (px_x / (200.0 * scale)) * (0.1 + 0.6 * (px_y / (30.0 * scale))) * 0.6;
                    let (hits, alpha) = sample_scene(&quads, px_x, px_y);
                    assert_eq!(
                        hits, 1,
                        "expected 1 quad at scale={scale} ({px_x}, {px_y}), got {hits}"
                    );
                    assert!(
                        (alpha - expected).abs() < 1.5 / 255.0,
                        "scale={scale} ({px_x}, {px_y}): got {alpha}, expected {expected}"
                    );
                }
            }
        }
    }
}
