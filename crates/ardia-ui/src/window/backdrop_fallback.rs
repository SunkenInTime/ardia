use std::sync::Arc;

use ardia_theme::{GrainTexture, GrainTile};
use gpui::{
    BackdropAppearance, BackdropGradient, BackdropGradients, BackdropLayerSpec, Bounds, Corners,
    IntoElement, Pixels, RenderImage, Rgba, Styled, canvas, point, px, size,
};
use image::RgbaImage;

use crate::window::backdrop::sample_gradient;

pub const RASTER_LONG_SIDE: f32 = 128.0;
pub const RASTER_BORDER: u32 = 1;
pub const MAX_GRAIN_PIXELS: f32 = 4096.0;
pub const MATERIAL_WASH: f32 = ardia_theme::tokens::opacity::HALF;
const DEGENERATE_GRADIENT_LENGTH: f32 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallbackBackdrop {
    pub spec: BackdropLayerSpec,
    pub gradients: BackdropGradients,
    pub active: bool,
    pub over_material: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GrainKey {
    pub texture: GrainTexture,
    pub dark: bool,
    pub side: u32,
}

#[derive(Clone)]
pub struct GrainPaint {
    pub image: Arc<RenderImage>,
    pub points: f32,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Premultiplied {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Premultiplied {
    fn of(color: Rgba) -> Self {
        let a = color.a.clamp(0.0, 1.0);
        Self {
            r: color.r.clamp(0.0, 1.0) * a,
            g: color.g.clamp(0.0, 1.0) * a,
            b: color.b.clamp(0.0, 1.0) * a,
            a,
        }
    }

    fn over(self, under: Self) -> Self {
        let rest = 1.0 - self.a;
        Self {
            r: self.r + under.r * rest,
            g: self.g + under.g * rest,
            b: self.b + under.b * rest,
            a: self.a + under.a * rest,
        }
    }

    fn scaled(self, opacity: f32) -> Self {
        let opacity = opacity.clamp(0.0, 1.0);
        Self {
            r: self.r * opacity,
            g: self.g * opacity,
            b: self.b * opacity,
            a: self.a * opacity,
        }
    }

    fn opaque(self) -> Rgba {
        Rgba {
            r: self.r.clamp(0.0, 1.0),
            g: self.g.clamp(0.0, 1.0),
            b: self.b.clamp(0.0, 1.0),
            a: 1.0,
        }
    }
}

impl FallbackBackdrop {
    pub fn dark(&self) -> bool {
        self.spec.appearance != BackdropAppearance::Light
    }

    pub fn material(&self) -> Rgba {
        self.spec.appearance.opaque_material()
    }

    pub fn overlay_opacity(&self) -> f32 {
        if self.active {
            self.spec.active_opacity
        } else {
            self.spec.inactive_opacity
        }
    }

    pub fn base_gradient(&self, size: [f32; 2]) -> BackdropGradient {
        self.gradients
            .base
            .unwrap_or_else(|| crate::window::backdrop::spec_gradient(&self.spec, size))
    }

    pub fn color_at(&self, at: [f32; 2], size: [f32; 2]) -> Rgba {
        self.shade(&self.base_gradient(size), at, size)
    }

    fn shade(&self, base: &BackdropGradient, at: [f32; 2], size: [f32; 2]) -> Rgba {
        self.layers(base, at, size)
            .over(Premultiplied::of(self.material()))
            .opaque()
    }

    fn layers(&self, base: &BackdropGradient, at: [f32; 2], size: [f32; 2]) -> Premultiplied {
        let base = Premultiplied::of(gradient_color(base, at, size));
        let group = match &self.gradients.overlay {
            Some(overlay) => Premultiplied::of(gradient_color(overlay, at, size)).over(base),
            None => base,
        }
        .scaled(self.gradients.opacity);
        group
            .over(Premultiplied::of(self.spec.base_tint))
            .scaled(self.overlay_opacity())
    }

    fn pixel(&self, base: &BackdropGradient, at: [f32; 2], size: [f32; 2]) -> [f32; 4] {
        if !self.over_material {
            let color = self.shade(base, at, size);
            return [color.r, color.g, color.b, 1.0];
        }
        let layers = self.layers(base, at, size).scaled(MATERIAL_WASH);
        if layers.a <= 0.0 {
            return [0.0; 4];
        }
        [
            layers.r / layers.a,
            layers.g / layers.a,
            layers.b / layers.a,
            layers.a,
        ]
    }

    pub fn raster_size(size: [f32; 2]) -> [u32; 2] {
        let [width, height] = size.map(|side| if side.is_finite() { side.max(1.0) } else { 1.0 });
        let scale = RASTER_LONG_SIDE / width.max(height);
        [width, height].map(|side| (side * scale).round().clamp(1.0, RASTER_LONG_SIDE) as u32)
    }

    pub fn raster(&self, size: [f32; 2]) -> RgbaImage {
        let [columns, rows] = Self::raster_size(size);
        let base = self.base_gradient(size);
        let inside = |index: u32, count: u32| index.saturating_sub(RASTER_BORDER).min(count - 1);
        RgbaImage::from_fn(
            columns + 2 * RASTER_BORDER,
            rows + 2 * RASTER_BORDER,
            |column, row| {
                let at = [
                    (inside(column, columns) as f32 + 0.5) / columns as f32 * size[0],
                    (inside(row, rows) as f32 + 0.5) / rows as f32 * size[1],
                ];
                let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                image::Rgba(self.pixel(&base, at, size).map(byte))
            },
        )
    }

    pub fn image(&self, size: [f32; 2]) -> Arc<RenderImage> {
        Arc::new(RenderImage::new([image::Frame::new(
            crate::content::drag_card::bgra_from_rgba(self.raster(size)),
        )]))
    }

    pub fn grain_texture(&self) -> GrainTexture {
        crate::primitives::theme_bridge::theme_grain(self.spec.grain_texture)
    }

    pub fn grain_opacity(&self) -> f32 {
        ardia_theme::grain::film_grain_opacity(self.spec.grain_intensity)
            * self.overlay_opacity().clamp(0.0, 1.0)
    }

    pub fn grain_key(&self, scale_factor: f32) -> Option<GrainKey> {
        if self.over_material || self.grain_opacity() <= 0.0 {
            return None;
        }
        let texture = self.grain_texture();
        Some(GrainKey {
            texture,
            dark: self.dark(),
            side: grain_side(texture, scale_factor),
        })
    }
}

pub fn grain_side(texture: GrainTexture, scale_factor: f32) -> u32 {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    (texture.points() * scale)
        .round()
        .clamp(1.0, MAX_GRAIN_PIXELS) as u32
}

pub fn grain_raster(key: GrainKey) -> RgbaImage {
    let tile = GrainTile::get(key.texture);
    let pivot = if key.dark { tile.dark_pivot() } else { 0 };
    let side = key.side.max(1) as usize;
    let shades: [image::Rgba<u8>; 256] = std::array::from_fn(|alpha| {
        let alpha = alpha as u8;
        let lit = if key.dark {
            alpha.saturating_sub(pivot)
        } else {
            0
        };
        let straight = if alpha == 0 {
            0
        } else {
            ((u32::from(lit) * 255 + u32::from(alpha) / 2) / u32::from(alpha)).min(255) as u8
        };
        image::Rgba([straight, straight, straight, alpha])
    });
    let texel = |at: u32| at as usize * tile.side / side;
    RgbaImage::from_fn(key.side.max(1), key.side.max(1), |x, y| {
        shades[usize::from(tile.alpha[texel(y) * tile.side + texel(x)])]
    })
}

pub fn grain_image(key: GrainKey) -> Arc<RenderImage> {
    Arc::new(RenderImage::new([image::Frame::new(
        crate::content::drag_card::bgra_from_rgba(grain_raster(key)),
    )]))
}

pub fn grain_tiles(frame: Bounds<Pixels>, points: f32) -> Vec<Bounds<Pixels>> {
    if !points.is_finite() || points <= 0.0 {
        return Vec::new();
    }
    let count = |side: Pixels| (f32::from(side).max(0.0) / points).ceil() as usize;
    let (columns, rows) = (count(frame.size.width), count(frame.size.height));
    (0..rows)
        .flat_map(|row| (0..columns).map(move |column| (column, row)))
        .map(|(column, row)| {
            Bounds::new(
                point(
                    frame.origin.x + px(column as f32 * points),
                    frame.origin.y + px(row as f32 * points),
                ),
                size(px(points), px(points)),
            )
        })
        .collect()
}

pub fn image_bounds(frame: Bounds<Pixels>, interior: [u32; 2]) -> Bounds<Pixels> {
    let border = RASTER_BORDER as f32;
    let texel = [
        f32::from(frame.size.width) / interior[0].max(1) as f32,
        f32::from(frame.size.height) / interior[1].max(1) as f32,
    ];
    Bounds::new(
        point(
            frame.origin.x - px(texel[0] * border),
            frame.origin.y - px(texel[1] * border),
        ),
        size(
            frame.size.width + px(2.0 * texel[0] * border),
            frame.size.height + px(2.0 * texel[1] * border),
        ),
    )
}

pub fn element(image: Arc<RenderImage>, grain: Option<GrainPaint>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |frame, (), window, _| {
            let raster = image.size(0);
            let interior = [raster.width.0, raster.height.0]
                .map(|side| (side.max(0) as u32).saturating_sub(2 * RASTER_BORDER));
            let painted = image_bounds(frame, interior);
            if let Err(error) =
                window.paint_image(frame, painted, Corners::default(), image, 0, false)
            {
                log::warn!("the window backdrop could not paint: {error:#}");
            }
            let Some(grain) = grain else {
                return;
            };
            window.with_opacity(Some(grain.opacity), false, |window| {
                for tile in grain_tiles(frame, grain.points) {
                    if let Err(error) = window.paint_image(
                        frame,
                        tile,
                        Corners::default(),
                        Arc::clone(&grain.image),
                        0,
                        false,
                    ) {
                        log::warn!("the window backdrop grain could not paint: {error:#}");
                        return;
                    }
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[derive(Clone)]
pub struct PanelFallback {
    pub image: Arc<RenderImage>,
    pub grain: Option<GrainPaint>,
}

pub fn centered_grain_tiles(frame: Bounds<Pixels>, points: f32) -> Vec<Bounds<Pixels>> {
    if !points.is_finite() || points <= 0.0 {
        return Vec::new();
    }
    let lead = |side: Pixels| {
        let side = f32::from(side).max(0.0);
        let leftover = side - (side / points).floor() * points;
        ((points - leftover) / 2.0).floor()
    };
    let (lead_x, lead_y) = (lead(frame.size.width), lead(frame.size.height));
    let start = point(frame.origin.x - px(lead_x), frame.origin.y - px(lead_y));
    grain_tiles(
        Bounds::new(
            start,
            size(
                frame.size.width + px(lead_x),
                frame.size.height + px(lead_y),
            ),
        ),
        points,
    )
}

pub fn tile_corners(
    frame: Bounds<Pixels>,
    tile: Bounds<Pixels>,
    radius: Pixels,
) -> Corners<Pixels> {
    let left = tile.origin.x <= frame.origin.x;
    let top = tile.origin.y <= frame.origin.y;
    let right = tile.right() >= frame.right();
    let bottom = tile.bottom() >= frame.bottom();
    let at = |touches: bool| if touches { radius } else { Pixels::ZERO };
    Corners {
        top_left: at(top && left),
        top_right: at(top && right),
        bottom_right: at(bottom && right),
        bottom_left: at(bottom && left),
    }
}

pub fn panel_element(fallback: PanelFallback, radius: f32) -> impl IntoElement {
    let radius = crate::scale::px(radius.max(0.0));
    canvas(
        |_, _, _| {},
        move |frame, (), window, _| {
            let viewport = Bounds::new(point(px(0.0), px(0.0)), window.viewport_size());
            let raster = fallback.image.size(0);
            let interior = [raster.width.0, raster.height.0]
                .map(|side| (side.max(0) as u32).saturating_sub(2 * RASTER_BORDER));
            let image = image_bounds(viewport, interior);
            if let Err(error) = window.paint_image(
                frame,
                image,
                tile_corners(frame, image, radius),
                Arc::clone(&fallback.image),
                0,
                false,
            ) {
                log::warn!("the floating sidebar backdrop could not paint: {error:#}");
            }
            let Some(grain) = fallback.grain.as_ref() else {
                return;
            };
            window.with_opacity(Some(grain.opacity), false, |window| {
                for tile in centered_grain_tiles(frame, grain.points) {
                    if let Err(error) = window.paint_image(
                        frame,
                        tile,
                        tile_corners(frame, tile, radius),
                        Arc::clone(&grain.image),
                        0,
                        false,
                    ) {
                        log::warn!("the floating sidebar grain could not paint: {error:#}");
                        return;
                    }
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub fn spec_gradient_points(angle: f32, width: f32, height: f32) -> ([f32; 2], [f32; 2]) {
    let radians = angle.to_radians();
    let (dx, dy) = (radians.sin(), radians.cos());
    let (reach_x, reach_y) = if width > 0.0 && height > 0.0 {
        let half = (width * dx.abs() + height * dy.abs()) / 2.0;
        (dx * half / width, dy * half / height)
    } else {
        (dx / 2.0, dy / 2.0)
    };
    (
        [0.5 - reach_x, 0.5 - reach_y],
        [0.5 + reach_x, 0.5 + reach_y],
    )
}

pub fn gradient_position(gradient: &BackdropGradient, at: [f32; 2], size: [f32; 2]) -> f32 {
    let flipped = |unit: [f32; 2]| [unit[0], 1.0 - unit[1]];
    let start = flipped(gradient.start_point());
    let end = flipped(gradient.end_point());
    let axis = [end[0] - start[0], end[1] - start[1]];
    let length = axis[0] * axis[0] + axis[1] * axis[1];
    if !length.is_finite() || length < DEGENERATE_GRADIENT_LENGTH {
        return 1.0;
    }
    let unit = [0, 1].map(|axis| {
        if size[axis] > 0.0 && size[axis].is_finite() {
            at[axis] / size[axis]
        } else {
            0.5
        }
    });
    ((unit[0] - start[0]) * axis[0] + (unit[1] - start[1]) * axis[1]) / length
}

pub fn gradient_color(gradient: &BackdropGradient, at: [f32; 2], size: [f32; 2]) -> Rgba {
    if gradient.is_empty() {
        return Rgba::default();
    }
    sample_gradient(gradient, gradient_position(gradient, at, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f32; 2] = [1200.0, 760.0];

    fn color(r: f32, g: f32, b: f32, a: f32) -> Rgba {
        Rgba { r, g, b, a }
    }

    fn close(a: Rgba, b: Rgba) -> bool {
        [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)]
            .iter()
            .all(|(x, y)| (x - y).abs() < 2e-3)
    }

    fn clear_spec(appearance: BackdropAppearance) -> BackdropLayerSpec {
        BackdropLayerSpec {
            top: Rgba::default(),
            mid: Rgba::default(),
            bottom: Rgba::default(),
            base_tint: Rgba::default(),
            ..BackdropLayerSpec::treatment(appearance, color(0.5, 0.5, 0.5, 1.0))
        }
    }

    fn over_material(backdrop: &FallbackBackdrop, top: Rgba, alpha: f32) -> Rgba {
        let material = backdrop.material();
        color(
            top.r * alpha + material.r * (1.0 - alpha),
            top.g * alpha + material.g * (1.0 - alpha),
            top.b * alpha + material.b * (1.0 - alpha),
            1.0,
        )
    }

    #[test]
    fn over_a_system_material_the_theme_is_a_translucent_wash_without_grain() {
        let tint = color(0.6, 0.2, 0.3, 1.0);
        let painted = FallbackBackdrop {
            spec: BackdropLayerSpec {
                base_tint: tint,
                grain_intensity: 1.0,
                grain_texture: gpui::GrainTexture::Grain,
                ..clear_spec(BackdropAppearance::Dark)
            },
            gradients: BackdropGradients::default(),
            active: true,
            over_material: false,
        };
        let washed = FallbackBackdrop {
            over_material: true,
            ..painted
        };
        let alpha = |backdrop: &FallbackBackdrop| {
            let raster = backdrop.raster(SIZE);
            raster.get_pixel(raster.width() / 2, raster.height() / 2).0[3]
        };
        assert_eq!(alpha(&painted), 255);
        assert_eq!(alpha(&washed), (MATERIAL_WASH * 255.0).round() as u8);
        let centre = washed.raster(SIZE);
        let pixel = centre.get_pixel(centre.width() / 2, centre.height() / 2).0;
        assert_eq!(&pixel[..3], &[153, 51, 77]);
        assert!(painted.grain_key(2.0).is_some());
        assert_eq!(washed.grain_key(2.0), None);
        assert_eq!(
            washed.color_at([10.0, 10.0], SIZE),
            painted.color_at([10.0, 10.0], SIZE)
        );
    }

    #[test]
    fn the_material_is_an_opaque_grey_that_follows_the_appearance() {
        let dark = FallbackBackdrop {
            spec: clear_spec(BackdropAppearance::Dark),
            gradients: BackdropGradients::default(),
            active: true,
            over_material: false,
        };
        let light = FallbackBackdrop {
            spec: clear_spec(BackdropAppearance::Light),
            ..dark
        };
        assert_eq!(
            dark.material(),
            crate::primitives::theme_bridge::vibrancy_under(true)
        );
        assert_eq!(
            light.material(),
            crate::primitives::theme_bridge::vibrancy_under(false)
        );
        assert!(close(dark.color_at([600.0, 380.0], SIZE), dark.material()));
        assert!(close(light.color_at([10.0, 10.0], SIZE), light.material()));
    }

    #[test]
    fn the_base_tint_sits_on_the_material() {
        let tint = color(0.0, 0.0, 0.0, 0.4);
        let backdrop = FallbackBackdrop {
            spec: BackdropLayerSpec {
                base_tint: tint,
                ..clear_spec(BackdropAppearance::Light)
            },
            gradients: BackdropGradients::default(),
            active: true,
            over_material: false,
        };
        assert!(close(
            backdrop.color_at([300.0, 300.0], SIZE),
            over_material(&backdrop, tint, 0.4)
        ));
    }

    #[test]
    fn gradients_land_their_end_colours_where_core_animation_does() {
        let top = color(1.0, 0.0, 0.0, 1.0);
        let bottom = color(0.0, 0.0, 1.0, 1.0);
        for angle in [0.0_f32, 45.0, 90.0, 135.0, 180.0, 225.0, 300.0] {
            let (start, end) = spec_gradient_points(angle, SIZE[0], SIZE[1]);
            let gradient = BackdropGradient::even(&[top, bottom], start, end);
            let at = |unit: [f32; 2]| [unit[0] * SIZE[0], (1.0 - unit[1]) * SIZE[1]];
            let (from, to) = (at(start), at(end));
            assert!(
                close(gradient_color(&gradient, from, SIZE), top),
                "angle {angle}: the start point shows the first colour"
            );
            assert!(
                close(gradient_color(&gradient, to, SIZE), bottom),
                "angle {angle}: the end point shows the last colour"
            );
            let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
            assert!(
                close(
                    gradient_color(&gradient, middle, SIZE),
                    color(0.5, 0.0, 0.5, 1.0)
                ),
                "angle {angle}: halfway is an even mix"
            );
        }
    }

    #[test]
    fn a_top_to_bottom_spec_gradient_runs_down_the_window() {
        let backdrop = FallbackBackdrop {
            spec: BackdropLayerSpec {
                top: color(1.0, 1.0, 1.0, 1.0),
                mid: color(0.5, 0.5, 0.5, 1.0),
                bottom: color(0.0, 0.0, 0.0, 1.0),
                gradient_angle: 180.0,
                ..clear_spec(BackdropAppearance::Dark)
            },
            gradients: BackdropGradients::default(),
            active: true,
            over_material: false,
        };
        assert!(close(
            backdrop.color_at([600.0, 0.0], SIZE),
            color(1.0, 1.0, 1.0, 1.0)
        ));
        assert!(close(
            backdrop.color_at([600.0, 760.0], SIZE),
            color(0.0, 0.0, 0.0, 1.0)
        ));
    }

    #[test]
    fn interior_stops_survive_where_the_ends_match() {
        let black = color(0.0, 0.0, 0.0, 1.0);
        let white = color(1.0, 1.0, 1.0, 1.0);
        let gradients = BackdropGradients {
            base: Some(BackdropGradient::even(
                &[black, white, black],
                [0.5, 1.0],
                [0.5, 0.0],
            )),
            overlay: None,
            opacity: 1.0,
        };
        let backdrop = FallbackBackdrop {
            spec: clear_spec(BackdropAppearance::Dark),
            gradients,
            active: true,
            over_material: false,
        };
        assert!(close(backdrop.color_at([600.0, 0.0], SIZE), black));
        assert!(close(backdrop.color_at([600.0, 760.0], SIZE), black));
        assert!(
            close(backdrop.color_at([600.0, 380.0], SIZE), white),
            "the white interior stop shows halfway down: {:?}",
            backdrop.color_at([600.0, 380.0], SIZE)
        );
    }

    #[test]
    fn a_profile_swipe_keeps_the_interior_of_its_cross_faded_gradient() {
        let black = color(0.0, 0.0, 0.0, 1.0);
        let white = color(1.0, 1.0, 1.0, 1.0);
        let from = BackdropGradients {
            base: Some(BackdropGradient::even(
                &[black, black],
                [0.5, 1.0],
                [0.5, 0.0],
            )),
            overlay: None,
            opacity: 1.0,
        };
        let to = BackdropGradients {
            base: Some(BackdropGradient::even(
                &[black, white, black],
                [0.5, 1.0],
                [0.5, 0.0],
            )),
            overlay: None,
            opacity: 1.0,
        };
        let halfway = crate::window::backdrop::blend_gradients(&from, &to, 0.5);
        let backdrop = FallbackBackdrop {
            spec: clear_spec(BackdropAppearance::Dark),
            gradients: halfway,
            active: true,
            over_material: false,
        };
        let middle = backdrop.color_at([600.0, 380.0], SIZE);
        assert!(close(backdrop.color_at([600.0, 0.0], SIZE), black));
        assert!(
            close(middle, color(0.5, 0.5, 0.5, 1.0)),
            "halfway through the swipe the interior is half lit: {middle:?}"
        );
    }

    #[test]
    fn a_translucent_theme_fades_its_gradients_as_one_group() {
        let red = color(1.0, 0.0, 0.0, 1.0);
        let blue = color(0.0, 0.0, 1.0, 1.0);
        let gradients = BackdropGradients {
            base: Some(BackdropGradient::even(&[red, red], [0.0, 1.0], [1.0, 0.0])),
            overlay: Some(BackdropGradient::even(
                &[blue, blue],
                [0.0, 1.0],
                [1.0, 0.0],
            )),
            opacity: 0.5,
        };
        let backdrop = FallbackBackdrop {
            spec: clear_spec(BackdropAppearance::Dark),
            gradients,
            active: true,
            over_material: false,
        };
        let shown = backdrop.color_at([600.0, 380.0], SIZE);
        assert!(
            close(shown, over_material(&backdrop, blue, 0.5)),
            "the opaque overlay hides the base before the group fades, so no red shows: {shown:?}"
        );
    }

    #[test]
    fn theme_gradients_follow_their_oklab_stops() {
        let colors = [
            color(0.2, 0.7, 0.4, 1.0),
            color(0.9, 0.3, 0.6, 1.0),
            color(0.1, 0.1, 0.9, 1.0),
        ];
        let gradients = BackdropGradients::arc(135.0, &colors, SIZE);
        let base = gradients.base.expect("a base");
        assert!(base.len() > 3);
        let backdrop = FallbackBackdrop {
            spec: clear_spec(BackdropAppearance::Dark),
            gradients: BackdropGradients {
                overlay: None,
                ..gradients
            },
            active: true,
            over_material: false,
        };
        for at in [[100.0, 100.0], [600.0, 380.0], [1100.0, 700.0]] {
            let expected = sample_gradient(&base, gradient_position(&base, at, SIZE));
            assert!(close(
                backdrop.color_at(at, SIZE),
                Rgba { a: 1.0, ..expected }
            ));
        }
    }

    #[test]
    fn an_inactive_window_uses_the_inactive_opacity() {
        let tint = color(0.0, 0.0, 0.0, 0.6);
        let spec = BackdropLayerSpec {
            base_tint: tint,
            active_opacity: 1.0,
            inactive_opacity: 0.5,
            ..clear_spec(BackdropAppearance::Light)
        };
        let active = FallbackBackdrop {
            spec,
            gradients: BackdropGradients::default(),
            active: true,
            over_material: false,
        };
        let inactive = FallbackBackdrop {
            active: false,
            ..active
        };
        assert!(close(
            active.color_at([10.0, 10.0], SIZE),
            over_material(&active, tint, 0.6)
        ));
        assert!(close(
            inactive.color_at([10.0, 10.0], SIZE),
            over_material(&inactive, tint, 0.3)
        ));
    }

    #[test]
    fn the_raster_keeps_the_window_aspect_and_is_opaque() {
        assert_eq!(FallbackBackdrop::raster_size(SIZE), [128, 81]);
        assert_eq!(FallbackBackdrop::raster_size([400.0, 900.0]), [57, 128]);
        assert_eq!(FallbackBackdrop::raster_size([0.0, 0.0]), [128, 128]);
        let backdrop = FallbackBackdrop {
            spec: BackdropLayerSpec {
                top: color(1.0, 1.0, 1.0, 1.0),
                mid: color(0.5, 0.5, 0.5, 1.0),
                bottom: color(0.0, 0.0, 0.0, 1.0),
                gradient_angle: 180.0,
                ..clear_spec(BackdropAppearance::Dark)
            },
            gradients: BackdropGradients::default(),
            active: true,
            over_material: false,
        };
        let raster = backdrop.raster(SIZE);
        assert_eq!(raster.dimensions(), (130, 83));
        assert!(raster.pixels().all(|pixel| pixel.0[3] == 255));
        assert!(raster.get_pixel(65, 1).0[0] > 240);
        assert!(raster.get_pixel(65, 81).0[0] < 15);
    }

    #[test]
    fn the_raster_repeats_its_edge_texels_in_a_one_texel_border() {
        let red = color(1.0, 0.0, 0.0, 1.0);
        let blue = color(0.0, 0.0, 1.0, 1.0);
        let backdrop = FallbackBackdrop {
            spec: clear_spec(BackdropAppearance::Dark),
            gradients: BackdropGradients {
                base: Some(BackdropGradient::even(&[red, blue], [0.0, 0.0], [1.0, 1.0])),
                overlay: None,
                opacity: 1.0,
            },
            active: true,
            over_material: false,
        };
        let raster = backdrop.raster(SIZE);
        let (width, height) = raster.dimensions();
        for column in 0..width {
            assert_eq!(raster.get_pixel(column, 0), raster.get_pixel(column, 1));
            assert_eq!(
                raster.get_pixel(column, height - 1),
                raster.get_pixel(column, height - 2)
            );
        }
        for row in 0..height {
            assert_eq!(raster.get_pixel(0, row), raster.get_pixel(1, row));
            assert_eq!(
                raster.get_pixel(width - 1, row),
                raster.get_pixel(width - 2, row)
            );
        }
        assert_ne!(raster.get_pixel(1, 1), raster.get_pixel(width - 2, 1));
    }

    #[test]
    fn the_image_reaches_one_texel_past_the_window_on_every_side() {
        let frame = Bounds::new(point(px(0.0), px(0.0)), size(px(1920.0), px(1080.0)));
        let interior = [128, 72];
        let painted = image_bounds(frame, interior);
        let texel = [1920.0 / 128.0, 1080.0 / 72.0];
        assert!((f32::from(painted.origin.x) + texel[0]).abs() < 1e-3);
        assert!((f32::from(painted.origin.y) + texel[1]).abs() < 1e-3);
        assert!((f32::from(painted.size.width) - (1920.0 + 2.0 * texel[0])).abs() < 1e-3);
        assert!((f32::from(painted.size.height) - (1080.0 + 2.0 * texel[1])).abs() < 1e-3);
        let texels = (interior[0] + 2 * RASTER_BORDER) as f32;
        let edge_uv = (f32::from(frame.origin.x) - f32::from(painted.origin.x))
            / f32::from(painted.size.width);
        assert!(
            (edge_uv - 1.0 / texels).abs() < 1e-5,
            "the window edge samples between the border texel and the first real one: {edge_uv}"
        );
        assert!(edge_uv > 0.5 / texels);
        assert_eq!(painted.intersect(&frame), frame);
    }

    fn grainy(appearance: BackdropAppearance, intensity: f32) -> FallbackBackdrop {
        FallbackBackdrop {
            spec: BackdropLayerSpec {
                grain_intensity: intensity,
                grain_texture: gpui::GrainTexture::Grain,
                ..clear_spec(appearance)
            },
            gradients: BackdropGradients::default(),
            active: true,
            over_material: false,
        }
    }

    fn composite(channel: f32, pixel: image::Rgba<u8>, opacity: f32) -> f32 {
        let unit = |byte: u8| f32::from(byte) / 255.0;
        let alpha = unit(pixel.0[3]) * opacity;
        unit(pixel.0[0]) * alpha + channel * (1.0 - alpha)
    }

    #[test]
    fn grain_paints_only_when_the_theme_asks_for_it() {
        for appearance in [BackdropAppearance::Light, BackdropAppearance::Dark] {
            assert_eq!(grainy(appearance, 0.0).grain_key(2.0), None);
            let key = grainy(appearance, 0.6).grain_key(2.0).expect("a grain");
            assert_eq!(key.texture, GrainTexture::Grain);
            assert_eq!(key.dark, appearance != BackdropAppearance::Light);
            assert!((grainy(appearance, 0.6).grain_opacity() - 0.6).abs() < 1e-6);
        }
        let inactive = FallbackBackdrop {
            spec: BackdropLayerSpec {
                inactive_opacity: 0.5,
                ..grainy(BackdropAppearance::Dark, 0.6).spec
            },
            active: false,
            ..grainy(BackdropAppearance::Dark, 0.6)
        };
        assert!((inactive.grain_opacity() - 0.3).abs() < 1e-6);
        assert_eq!(
            grainy(BackdropAppearance::Dark, f32::NAN).grain_key(2.0),
            None
        );
    }

    #[test]
    fn every_platform_texture_paints_its_own_theme_tile() {
        let named = [
            (gpui::GrainTexture::Film, GrainTexture::Film),
            (gpui::GrainTexture::Grain, GrainTexture::Grain),
            (gpui::GrainTexture::Sand, GrainTexture::Sand),
            (gpui::GrainTexture::Denim, GrainTexture::Denim),
            (gpui::GrainTexture::Tweed, GrainTexture::Tweed),
        ];
        for (platform, theme) in named {
            let backdrop = FallbackBackdrop {
                spec: BackdropLayerSpec {
                    grain_texture: platform,
                    ..grainy(BackdropAppearance::Light, 1.0).spec
                },
                ..grainy(BackdropAppearance::Light, 1.0)
            };
            assert_eq!(backdrop.grain_texture(), theme);
        }
    }

    #[test]
    fn the_grain_tile_samples_the_theme_texture_one_to_one_on_device_pixels() {
        let tile = GrainTile::get(GrainTexture::Grain);
        assert_eq!(grain_side(GrainTexture::Grain, 2.0), 1024);
        assert_eq!(grain_side(GrainTexture::Grain, 1.0), 512);
        assert_eq!(grain_side(GrainTexture::Film, 1.0), 1024);
        assert_eq!(grain_side(GrainTexture::Grain, 1.25), 640);
        assert_eq!(grain_side(GrainTexture::Grain, f32::NAN), 512);
        let retina = grain_raster(GrainKey {
            texture: GrainTexture::Grain,
            dark: false,
            side: 1024,
        });
        assert_eq!(retina.dimensions(), (1024, 1024));
        for (x, y, pixel) in retina.enumerate_pixels() {
            assert_eq!(pixel.0[3], tile.alpha_at(x as i64, y as i64));
        }
        let standard = grain_raster(GrainKey {
            texture: GrainTexture::Grain,
            dark: false,
            side: 512,
        });
        for (x, y, pixel) in standard.enumerate_pixels() {
            assert_eq!(pixel.0[3], tile.alpha_at(2 * x as i64, 2 * y as i64));
        }
    }

    #[test]
    fn light_grain_darkens_and_dark_grain_lifts_like_the_native_layer() {
        for texture in GrainTexture::ALL {
            let tile = GrainTile::get(texture);
            let raster = |dark| {
                grain_raster(GrainKey {
                    texture,
                    dark,
                    side: tile.side as u32,
                })
            };
            let (light, dark) = (raster(false), raster(true));
            assert!(
                light.pixels().all(|pixel| pixel.0[..3] == [0, 0, 0]),
                "{texture:?} light grain is pure black darkening"
            );
            assert!(light.pixels().any(|pixel| pixel.0[3] > 0));
            assert!(
                dark.pixels().any(|pixel| pixel.0[0] > 0),
                "{texture:?} dark grain carries luminous highlights"
            );
            for (pixel, alpha) in light.pixels().zip(tile.alpha.iter()) {
                assert_eq!(pixel.0[3], *alpha);
            }
            for opacity in [0.2_f32, 0.8] {
                for (index, (shown_dark, shown_light)) in
                    dark.pixels().zip(light.pixels()).enumerate().step_by(13)
                {
                    let alpha = tile.alpha[index];
                    let want_dark = tile.composite_channel(0.15, alpha, opacity, true);
                    let want_light = tile.composite_channel(0.85, alpha, opacity, false);
                    assert!(
                        (composite(0.15, *shown_dark, opacity) - want_dark).abs() < 2.0 / 255.0,
                        "{texture:?} dark texel {index}"
                    );
                    assert!(
                        (composite(0.85, *shown_light, opacity) - want_light).abs() < 1e-5,
                        "{texture:?} light texel {index}"
                    );
                }
            }
        }
    }

    const WEAVE: usize = 20;
    const NEAREST_LAG: usize = 16;
    const FARTHEST_LAG: usize = 500;
    const PATCH: usize = 48;

    fn strongest_repeat(texture: GrainTexture, scale_factor: f32) -> (f64, usize) {
        let raster = grain_raster(GrainKey {
            texture,
            dark: false,
            side: grain_side(texture, scale_factor),
        });
        let side = raster.width() as usize;
        let alpha: Vec<f64> = raster.pixels().map(|pixel| f64::from(pixel.0[3])).collect();
        let class = |index: usize| (index / side % WEAVE) * WEAVE + index % side % WEAVE;
        let mut totals = [(0.0_f64, 0.0_f64); WEAVE * WEAVE];
        for (index, value) in alpha.iter().enumerate() {
            let total = &mut totals[class(index)];
            *total = (total.0 + value, total.1 + 1.0);
        }
        let noise: Vec<f64> = alpha
            .iter()
            .enumerate()
            .map(|(index, value)| {
                let (sum, count) = totals[class(index)];
                value - sum / count
            })
            .collect();
        let shown = |x: usize, y: usize| noise[y % side * side + x % side];
        let mut strongest = (0.0_f64, 0);
        for lag in NEAREST_LAG..=FARTHEST_LAG {
            for (dx, dy) in [(lag, 0), (0, lag), (lag, lag)] {
                let (mut both, mut here, mut there) = (0.0, 0.0, 0.0);
                for y in 0..PATCH {
                    for x in 0..PATCH {
                        let (a, b) = (shown(x, y), shown(x + dx, y + dy));
                        both += a * b;
                        here += a * a;
                        there += b * b;
                    }
                }
                let match_strength = (both / (here * there).sqrt()).abs();
                if match_strength > strongest.0 {
                    strongest = (match_strength, lag);
                }
            }
        }
        strongest
    }

    #[test]
    fn rendered_grain_never_repeats_within_five_hundred_device_pixels() {
        for texture in GrainTexture::ALL {
            for scale_factor in [1.0, 1.25, 2.0] {
                let (strength, lag) = strongest_repeat(texture, scale_factor);
                assert!(
                    strength < 0.2,
                    "{texture:?} at {scale_factor}x repeats after {lag} px (correlation {strength:.2})"
                );
            }
        }
    }

    #[test]
    fn centered_grain_starts_on_whole_points_so_its_texels_stay_one_to_one() {
        for (width, height) in [(261.0, 701.0), (240.0, 700.0), (513.0, 1025.0)] {
            let frame = Bounds::new(point(px(8.0), px(9.0)), size(px(width), px(height)));
            let tiles = centered_grain_tiles(frame, 512.0);
            let covered: f32 = tiles
                .iter()
                .map(|tile| tile.intersect(&frame))
                .map(|shown| f32::from(shown.size.width) * f32::from(shown.size.height))
                .sum();
            assert_eq!(covered, width * height);
            for tile in tiles {
                assert_eq!(f32::from(tile.origin.x).fract(), 0.0, "{width}x{height}");
                assert_eq!(f32::from(tile.origin.y).fract(), 0.0, "{width}x{height}");
            }
        }
    }

    #[test]
    fn grain_tiles_repeat_at_their_point_size_and_never_stretch() {
        let frame = Bounds::new(point(px(0.0), px(0.0)), size(px(1000.0), px(130.0)));
        let tiles = grain_tiles(frame, 64.0);
        assert_eq!(tiles.len(), 16 * 3);
        assert!(
            tiles
                .iter()
                .all(|tile| tile.size == size(px(64.0), px(64.0)))
        );
        assert_eq!(tiles[0].origin, frame.origin);
        assert_eq!(tiles[1].origin, point(px(64.0), px(0.0)));
        assert_eq!(tiles[16].origin, point(px(0.0), px(64.0)));
        let reach = tiles.iter().fold([0.0_f32; 2], |reach, tile| {
            [
                reach[0].max(f32::from(tile.right())),
                reach[1].max(f32::from(tile.bottom())),
            ]
        });
        assert!(reach[0] >= 1000.0 && reach[1] >= 130.0);
        assert!(grain_tiles(frame, 0.0).is_empty());
        assert!(grain_tiles(frame, f32::NAN).is_empty());
    }

    #[test]
    fn angled_gradients_project_in_unit_space_like_core_animation() {
        let size = [800.0, 200.0];
        let (start, end) = gpui::arc_base_points(135.0, size);
        let gradient = BackdropGradient::even(
            &[color(0.0, 0.0, 0.0, 1.0), color(1.0, 1.0, 1.0, 1.0)],
            start,
            end,
        );
        let s = [start[0], 1.0 - start[1]];
        let g = [end[0] - start[0], start[1] - end[1]];
        let g2 = g[0] * g[0] + g[1] * g[1];
        for at in [[450.0, 120.0], [0.0, 0.0], [800.0, 200.0], [200.0, 160.0]] {
            let model = ((at[0] / size[0] - s[0]) * g[0] + (at[1] / size[1] - s[1]) * g[1]) / g2;
            let shown = gradient_position(&gradient, at, size);
            assert!(
                (shown - model).abs() < 1e-4,
                "{at:?}: {shown} against the theme model's {model}"
            );
        }
        assert!((gradient_position(&gradient, [450.0, 120.0], size) - 0.7765).abs() < 1e-3);
    }
}
