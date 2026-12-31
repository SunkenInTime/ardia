use super::{
    drawable_budget::{FRAME_DRAWABLE_WAIT, quantize_drawable_size},
    frame_drawable::{Acquisition, FrameRequest},
    layout_writes::{self, Writer},
    liquid_glass::{
        configure_glass, glass_class, mask_layer, new_glass_view, ns_color, set_layer_color,
        transparent_class, with_disabled_actions,
    },
    sliding_layer,
};
use gpui::{
    Bounds, CompositedGroup, DevicePixels, GlassClip, GlassHole, LiquidGlassRegion,
    LiquidGlassStyle, Rgba, ScaledPixels, Size,
};
use gpui_apple::metal_renderer::DrawablesInUse;
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, ProtocolObject},
};
use objc2_app_kit::{NSView, NSWindowOrderingMode};
use objc2_core_graphics::{CGMutablePath, CGPath};
use objc2_foundation::{NSPoint, NSRect, NSSize, ns_string};
use objc2_metal::{MTLPixelFormat, MTLTexture};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use std::{cell::Cell, ptr, sync::OnceLock, time::Instant};

const COMPOSITED_DRAWABLES: usize = 3;

fn container_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| transparent_class(c"GPUICompositedGroupView", class!(NSView)))
}

fn content_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| transparent_class(c"GPUICompositedContentView", class!(NSView)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PixelRect {
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl PixelRect {
    pub(super) fn covering(
        bounds: Bounds<ScaledPixels>,
        window: Size<DevicePixels>,
    ) -> Option<Self> {
        let left = bounds.left().0.floor().max(0.);
        let top = bounds.top().0.floor().max(0.);
        let right = bounds.right().0.ceil().min(window.width.0 as f32);
        let bottom = bounds.bottom().0.ceil().min(window.height.0 as f32);
        (right.is_finite() && bottom.is_finite() && right > left && bottom > top).then_some(Self {
            x: left as u32,
            y: top as u32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        })
    }

    fn backing(self) -> (u32, u32) {
        quantize_drawable_size(self.width, self.height)
    }

    fn backing_size(self) -> NSSize {
        let (width, height) = self.backing();
        NSSize::new(f64::from(width), f64::from(height))
    }

    fn viewport(self) -> NSRect {
        let (width, height) = self.backing();
        NSRect::new(
            NSPoint::new(0., f64::from(height - self.height) / f64::from(height)),
            NSSize::new(
                f64::from(self.width) / f64::from(width),
                f64::from(self.height) / f64::from(height),
            ),
        )
    }

    pub(super) fn frame_in_host(self, scale_factor: f64, gpui_frame: [f64; 4]) -> [f64; 4] {
        let [gpui_x, gpui_y, _, _] = gpui_frame;
        let [x, y, width, height] = self.frame_in_gpui_view(scale_factor, gpui_frame[3]);
        [gpui_x + x, gpui_y + y, width, height]
    }

    pub(super) fn frame_in_gpui_view(self, scale_factor: f64, gpui_height: f64) -> [f64; 4] {
        let points = |pixels: u32| f64::from(pixels) / scale_factor;
        [
            points(self.x),
            gpui_height - points(self.y) - points(self.height),
            points(self.width),
            points(self.height),
        ]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PreparedGroup {
    pub(super) group: CompositedGroup,
    pub(super) pixels: PixelRect,
}

pub(super) struct Prepared {
    pub(super) groups: Vec<PreparedGroup>,
    pub(super) targets: Vec<gpui_apple::metal_renderer::CompositedTarget>,
}

impl Prepared {
    pub(super) fn missing_visible_glass(
        &self,
        groups: &[CompositedGroup],
        window: Size<DevicePixels>,
    ) -> bool {
        groups.iter().any(|group| {
            group.glass.is_some()
                && PixelRect::covering(group.bounds, window).is_some()
                && !self
                    .groups
                    .iter()
                    .any(|ready| ready.group.index == group.index)
        })
    }

    fn keep_paint_order(&mut self, groups: &[CompositedGroup]) {
        let mut inline: Vec<Bounds<ScaledPixels>> = Vec::new();
        for group in groups.iter().rev() {
            let shown = group.slide.map_or(group.bounds, |slide| slide.clip);
            let is_ready = |ready: &PreparedGroup| ready.group.index == group.index;
            if inline.iter().any(|over| over.intersects(&shown))
                || group.slide.is_some() && !self.groups.iter().any(is_ready)
            {
                inline.push(shown);
                self.groups.retain(|ready| !is_ready(ready));
                self.targets.retain(|target| target.index != group.index);
            }
        }
    }

    pub(super) fn none() -> Self {
        Self {
            groups: Vec::new(),
            targets: Vec::new(),
        }
    }
}

pub(super) struct GroupLayer {
    group: PreparedGroup,
    in_use: DrawablesInUse,
    format: MTLPixelFormat,
    request: FrameRequest,
    deadline: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SurfaceGlass {
    pub(super) corner_radius: f64,
    pub(super) tint: Option<Rgba>,
    pub(super) style: LiquidGlassStyle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ChildGlass {
    pub(super) id: u64,
    pub(super) frame: [f64; 4],
    pub(super) look: SurfaceGlass,
    pub(super) alpha: f64,
}

impl ChildGlass {
    fn on(
        region: &LiquidGlassRegion,
        pixels: PixelRect,
        stage_origin: [f64; 2],
        scale_factor: f64,
    ) -> Self {
        let points = |value: f32| f64::from(value) / scale_factor;
        let width = points(region.bounds.size.width.0);
        let height = points(region.bounds.size.height.0);
        let top = points(region.bounds.origin.y.0) - f64::from(pixels.y) / scale_factor;
        Self {
            id: region.id,
            frame: [
                points(region.bounds.origin.x.0)
                    - f64::from(pixels.x) / scale_factor
                    - stage_origin[0],
                f64::from(pixels.height) / scale_factor - top - height - stage_origin[1],
                width,
                height,
            ],
            look: SurfaceGlass {
                corner_radius: points(region.corner_radius.0),
                tint: region.tint,
                style: region.style,
            },
            alpha: f64::from(region.alpha).clamp(0., 1.),
        }
    }
}

fn surface_frame_in_container(
    surface: &gpui::NativeGlassSurface,
    pixels: PixelRect,
    scale_factor: f64,
) -> [f64; 4] {
    let points = |value: f32| f64::from(value) / scale_factor;
    let width = points(surface.bounds.size.width.0);
    let height = points(surface.bounds.size.height.0);
    let top = points(surface.bounds.origin.y.0) - f64::from(pixels.y) / scale_factor;
    [
        points(surface.bounds.origin.x.0) - f64::from(pixels.x) / scale_factor,
        f64::from(pixels.height) / scale_factor - top - height,
        width,
        height,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ContainerClip {
    pub(super) frame: [f64; 4],
    pub(super) radii: [f64; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ContainerHole {
    pub(super) alpha: f32,
    pub(super) frame: [f64; 4],
    pub(super) clip: [f64; 4],
    pub(super) radii: [f64; 4],
    pub(super) triangle: Option<[[f64; 2]; 3]>,
}

fn rect_in_container(
    bounds: Bounds<ScaledPixels>,
    pixels: PixelRect,
    scale_factor: f64,
) -> Option<[f64; 4]> {
    let points = |value: f32| f64::from(value) / scale_factor;
    let width = points(bounds.size.width.0);
    let height = points(bounds.size.height.0);
    if !(width > 0. && height > 0.) {
        return None;
    }
    let top = points(bounds.origin.y.0) - f64::from(pixels.y) / scale_factor;
    Some([
        points(bounds.origin.x.0) - f64::from(pixels.x) / scale_factor,
        f64::from(pixels.height) / scale_factor - top - height,
        width,
        height,
    ])
}

fn clamped_radii(
    c: gpui::Corners<ScaledPixels>,
    width: f64,
    height: f64,
    scale_factor: f64,
) -> [f64; 4] {
    let max_r = (width.min(height) * 0.5).max(0.);
    let clamp = |r: f32| {
        let v = f64::from(r) / scale_factor;
        if v.is_finite() && v > 0. {
            v.min(max_r)
        } else {
            0.
        }
    };
    [
        clamp(c.top_left.0),
        clamp(c.top_right.0),
        clamp(c.bottom_right.0),
        clamp(c.bottom_left.0),
    ]
}

fn clip_in_container(
    clip: &GlassClip,
    pixels: PixelRect,
    scale_factor: f64,
) -> Option<ContainerClip> {
    let frame = rect_in_container(clip.bounds, pixels, scale_factor)?;
    let radii = clamped_radii(clip.corner_radii, frame[2], frame[3], scale_factor);
    Some(ContainerClip { frame, radii })
}

fn hole_in_container(
    hole: &GlassHole,
    pixels: PixelRect,
    scale_factor: f64,
) -> Option<ContainerHole> {
    let frame = rect_in_container(hole.bounds, pixels, scale_factor)?;
    let clip = rect_in_container(hole.clip, pixels, scale_factor)?;
    let radii = clamped_radii(hole.corner_radii, frame[2], frame[3], scale_factor);
    let triangle = hole.triangle.map(|corners| {
        let [left, bottom, width, height] = frame;
        corners.map(|[ux, uy]| {
            [
                left + width * f64::from(ux),
                bottom + height * (1. - f64::from(uy)),
            ]
        })
    });
    Some(ContainerHole {
        alpha: hole.alpha,
        frame,
        clip,
        radii,
        triangle,
    })
}

fn add_rounded_rect(
    path: &CGMutablePath,
    [left, bottom, width, height]: [f64; 4],
    [tl, tr, br, bl]: [f64; 4],
) {
    if tl == 0. && tr == 0. && br == 0. && bl == 0. {
        unsafe {
            CGMutablePath::add_rect(
                Some(path),
                ptr::null(),
                NSRect::new(NSPoint::new(left, bottom), NSSize::new(width, height)),
            );
        }
        return;
    }
    let (right, top) = (left + width, bottom + height);
    let no_transform = ptr::null();
    unsafe {
        CGMutablePath::move_to_point(Some(path), no_transform, left + tl, top);
        CGMutablePath::add_arc_to_point(Some(path), no_transform, right, top, right, top - tr, tr);
        CGMutablePath::add_arc_to_point(
            Some(path),
            no_transform,
            right,
            bottom,
            right - br,
            bottom,
            br,
        );
        CGMutablePath::add_arc_to_point(
            Some(path),
            no_transform,
            left,
            bottom,
            left,
            bottom + bl,
            bl,
        );
        CGMutablePath::add_arc_to_point(Some(path), no_transform, left, top, left + tl, top, tl);
    }
    CGMutablePath::close_subpath(Some(path));
}

fn rect_cg_path([left, bottom, width, height]: [f64; 4]) -> impl std::ops::Deref<Target = CGPath> {
    let path = CGMutablePath::new();
    unsafe {
        CGMutablePath::add_rect(
            Some(&path),
            ptr::null(),
            NSRect::new(NSPoint::new(left, bottom), NSSize::new(width, height)),
        );
    }
    CGPath::new_copy(Some(&path)).expect("cg path copy")
}

fn rounded_rect_cg_path(frame: [f64; 4], radii: [f64; 4]) -> impl std::ops::Deref<Target = CGPath> {
    let path = CGMutablePath::new();
    add_rounded_rect(&path, frame, radii);
    CGPath::new_copy(Some(&path)).expect("cg path copy")
}

fn build_container_mask_path<'a>(
    size: [f64; 2],
    rounded_clips: &[ContainerClip],
    holes: impl IntoIterator<Item = &'a ContainerHole>,
) -> impl std::ops::Deref<Target = CGPath> {
    let base = CGMutablePath::new();
    unsafe {
        CGMutablePath::add_rect(
            Some(&base),
            ptr::null(),
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(size[0], size[1])),
        );
    }
    let mut visible = CGPath::new_copy(Some(&base)).expect("cg path copy");
    for clip in rounded_clips {
        let clip_path = rounded_rect_cg_path(clip.frame, clip.radii);
        if let Some(next) =
            CGPath::new_copy_by_intersecting_path(Some(&visible), Some(&*clip_path), false)
        {
            visible = next;
        }
    }
    for hole in holes {
        let mut hole_path = match hole.triangle {
            Some(tri) => {
                let p = CGMutablePath::new();
                unsafe {
                    CGMutablePath::move_to_point(Some(&p), ptr::null(), tri[0][0], tri[0][1]);
                    CGMutablePath::add_line_to_point(Some(&p), ptr::null(), tri[1][0], tri[1][1]);
                    CGMutablePath::add_line_to_point(Some(&p), ptr::null(), tri[2][0], tri[2][1]);
                }
                CGMutablePath::close_subpath(Some(&p));
                CGPath::new_copy(Some(&p)).expect("cg path copy")
            }
            None => {
                let p = CGMutablePath::new();
                add_rounded_rect(&p, hole.frame, hole.radii);
                CGPath::new_copy(Some(&p)).expect("cg path copy")
            }
        };
        if hole.clip != hole.frame {
            let clip_path = rect_cg_path(hole.clip);
            if let Some(next) =
                CGPath::new_copy_by_intersecting_path(Some(&hole_path), Some(&*clip_path), false)
            {
                hole_path = next;
            }
        }
        if let Some(next) =
            CGPath::new_copy_by_subtracting_path(Some(&visible), Some(&hole_path), false)
        {
            visible = next;
        }
    }
    visible
}

fn apply_container_mask(
    container: &NSView,
    size: [f64; 2],
    rounded_clips: &[ContainerClip],
    holes: &[ContainerHole],
) {
    let backing: Option<Retained<AnyObject>> = unsafe { msg_send![container, layer] };
    let Some(backing) = backing else {
        return;
    };
    update_container_mask(&backing, size, rounded_clips, holes);
}

fn update_container_mask(
    backing: &AnyObject,
    size: [f64; 2],
    rounded_clips: &[ContainerClip],
    holes: &[ContainerHole],
) {
    if rounded_clips.is_empty() && holes.is_empty() {
        unsafe {
            let _: () = msg_send![backing, setMask: ptr::null::<AnyObject>()];
        }
        return;
    }
    let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(size[0], size[1]));
    let attach = |parent: &AnyObject, path: &CGPath| {
        let mask = mask_layer(parent, true);
        let cg_path: *const CGPath = path;
        unsafe {
            let _: () = msg_send![&*mask, setFrame: frame];
            let _: () = msg_send![&*mask, setFillRule: ns_string!("non-zero")];
            let _: () = msg_send![&*mask, setPath: cg_path];
            let _: () = msg_send![parent, setMask: &*mask];
        }
        mask
    };
    let opaque = holes.iter().filter(|hole| hole.alpha >= 1.);
    let path = build_container_mask_path(size, rounded_clips, opaque);
    let mut mask = attach(backing, &path);
    for hole in holes.iter().filter(|hole| hole.alpha < 1.) {
        let inverse = build_container_mask_path(size, &[], [hole]);
        let next = attach(&mask, &inverse);
        let kept = objc2_app_kit::NSColor::blackColor()
            .colorWithAlphaComponent(f64::from(1. - hole.alpha));
        unsafe {
            set_layer_color(&next, Some(&kept));
        }
        mask = next;
    }
    unsafe {
        let _: () = msg_send![&*mask, setMask: ptr::null::<AnyObject>()];
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GlassSlide {
    pub(super) page: u64,
    pub(super) glass: u64,
    pub(super) offset: f32,
}

impl GlassSlide {
    pub(super) fn all(groups: &[CompositedGroup], scale_factor: f32) -> Vec<Self> {
        let slides = groups.iter().filter_map(|group| group.slide);
        let glass = slides.filter_map(|slide| {
            Some(Self {
                page: slide.key,
                glass: slide.glass?,
                offset: slide.offset.0 / scale_factor,
            })
        });
        glass.collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SlidePlacement {
    pub(super) offset: f32,
    pub(super) page: [f64; 4],
    pub(super) glass: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ContainerPlacement {
    pub(super) key: u64,
    pub(super) frame: [f64; 4],
    viewport: NSRect,
    pub(super) effect_origin: [f64; 2],
    pub(super) alpha: f64,
    pub(super) glass: Option<SurfaceGlass>,
    pub(super) glass_frame: Option<[f64; 4]>,
    pub(super) clipped: bool,
    pub(super) slide: Option<SlidePlacement>,
    pub(super) children: Vec<ChildGlass>,
    pub(super) rounded_clips: Vec<ContainerClip>,
    pub(super) holes: Vec<ContainerHole>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct CompositedLayout {
    pub(super) containers: Vec<ContainerPlacement>,
    pub(super) planned_after: u64,
}

impl CompositedLayout {
    pub(super) fn new(
        groups: &[PreparedGroup],
        scale_factor: f64,
        gpui_frame: [f64; 4],
        planned_after: u64,
        to_host: impl Fn([f64; 4]) -> [f64; 4],
    ) -> Self {
        Self {
            planned_after,
            containers: groups
                .iter()
                .map(|prepared| {
                    let [x, y, _, _] = prepared.pixels.frame_in_host(scale_factor, gpui_frame);
                    let mut shown = prepared
                        .pixels
                        .frame_in_gpui_view(scale_factor, gpui_frame[3]);
                    let slide = prepared.group.slide.map(|slide| {
                        let points = |value: ScaledPixels| f64::from(value.0) / scale_factor;
                        let [_, bottom, width, height] = shown;
                        shown = [
                            points(slide.clip.left()),
                            gpui_frame[3] - points(slide.clip.bottom()),
                            points(slide.clip.size.width),
                            points(slide.clip.size.height),
                        ];
                        let left = points(slide.page.left()) - shown[0];
                        let page = [left, bottom - shown[1], width, height];
                        SlidePlacement {
                            offset: slide.offset.0 / scale_factor as f32,
                            page,
                            glass: slide.glass,
                        }
                    });
                    let frame = to_host(shown);
                    let glass_frame = prepared.group.glass.as_ref().map(|surface| {
                        surface_frame_in_container(surface, prepared.pixels, scale_factor)
                    });
                    let clipped = glass_frame.is_some_and(|[gx, gy, gw, gh]| {
                        gx.abs() > 0.25
                            || gy.abs() > 0.25
                            || (gw - frame[2]).abs() > 0.25
                            || (gh - frame[3]).abs() > 0.25
                    });
                    let stage_origin = glass_frame.map_or([0., 0.], |[gx, gy, _, _]| [gx, gy]);
                    ContainerPlacement {
                        key: prepared.group.key,
                        viewport: prepared.pixels.viewport(),
                        frame,
                        effect_origin: [x, y],
                        alpha: f64::from(prepared.group.alpha).clamp(0., 1.),
                        glass: prepared.group.glass.map(|surface| SurfaceGlass {
                            corner_radius: f64::from(surface.corner_radius.0) / scale_factor,
                            tint: surface.tint,
                            style: surface.style,
                        }),
                        glass_frame,
                        clipped: clipped || slide.is_some(),
                        slide,
                        children: prepared
                            .group
                            .glass_children
                            .iter()
                            .map(|region| {
                                ChildGlass::on(region, prepared.pixels, stage_origin, scale_factor)
                            })
                            .collect(),
                        rounded_clips: prepared
                            .group
                            .rounded_clips
                            .iter()
                            .filter_map(|clip| {
                                clip_in_container(clip, prepared.pixels, scale_factor)
                            })
                            .collect(),
                        holes: prepared
                            .group
                            .holes
                            .iter()
                            .filter_map(|hole| {
                                hole_in_container(hole, prepared.pixels, scale_factor)
                            })
                            .collect(),
                    }
                })
                .collect(),
        }
    }

    pub(super) fn container(&self, key: u64) -> Option<&ContainerPlacement> {
        self.containers
            .iter()
            .find(|container| container.key == key)
    }
}

struct CompositedLayer {
    key: u64,
    container: Retained<NSView>,
    glass: Option<Retained<NSView>>,
    stage: Option<Retained<NSView>>,
    stage_hosted: bool,
    children: Vec<(u64, Retained<NSView>)>,
    content: Retained<NSView>,
    layer: Retained<CAMetalLayer>,
    in_use: DrawablesInUse,
    acquisition: Acquisition,
    applied: Option<ContainerPlacement>,
    motion: Option<gpui::LayerMotion>,
    slid: bool,
    below: Option<u64>,
    prepared: u64,
}

impl CompositedLayer {
    fn new(key: u64, like: &CAMetalLayer, glass: bool) -> Self {
        let zero = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
        let layer = CAMetalLayer::new();
        layer.setDevice(like.device().as_deref());
        layer.setPixelFormat(like.pixelFormat());
        layer.setColorspace(like.colorspace().as_deref());
        layer.setWantsExtendedDynamicRangeContent(like.wantsExtendedDynamicRangeContent());
        layer.setFramebufferOnly(like.framebufferOnly());
        layer.setOpaque(false);
        layer.setMaximumDrawableCount(COMPOSITED_DRAWABLES);
        layer.setAllowsNextDrawableTimeout(true);

        let content: Retained<NSView> =
            unsafe { msg_send![msg_send![content_class(), alloc], initWithFrame: zero] };
        unsafe {
            let _: () = msg_send![&*content, setLayer: &*layer];
        }
        content.setWantsLayer(true);
        let container: Retained<NSView> =
            unsafe { msg_send![msg_send![container_class(), alloc], initWithFrame: zero] };
        container.setWantsLayer(true);
        let glass = glass.then(|| {
            let view = new_glass_view(glass_class(), zero);
            view.setWantsLayer(true);
            container.addSubview(&view);
            let stage: Retained<NSView> =
                unsafe { msg_send![msg_send![content_class(), alloc], initWithFrame: zero] };
            stage.setWantsLayer(true);
            stage.addSubview(&content);
            let hosts_content: bool =
                unsafe { msg_send![&*view, respondsToSelector: objc2::sel!(setContentView:)] };
            if hosts_content {
                unsafe {
                    let _: () = msg_send![&*view, setContentView: &*stage];
                }
            } else {
                container.addSubview(&stage);
            }
            (view, stage, hosts_content)
        });
        let (glass, stage, stage_hosted) = match glass {
            Some((view, stage, hosted)) => (Some(view), Some(stage), hosted),
            None => (None, None, false),
        };
        if glass.is_none() {
            unsafe {
                let backing: Option<Retained<objc2::runtime::AnyObject>> =
                    msg_send![&*container, layer];
                if let Some(backing) = backing {
                    let _: () = msg_send![&*backing, setAllowsGroupOpacity: Bool::YES];
                }
            }
            container.addSubview(&content);
        }
        Self {
            key,
            container,
            glass,
            stage,
            stage_hosted,
            children: Vec::new(),
            content,
            layer,
            in_use: DrawablesInUse::default(),
            acquisition: Acquisition::default(),
            applied: None,
            motion: None,
            slid: false,
            below: None,
            prepared: 0,
        }
    }

    fn place(
        &mut self,
        placement: ContainerPlacement,
        host: &NSView,
        below: &NSView,
        reorder: bool,
    ) {
        if reorder
            || unsafe { self.container.superview() }
                .is_none_or(|superview| !std::ptr::eq(&*superview, host))
        {
            super::native_views::anchor_to_metal(&self.container, true);
            host.addSubview_positioned_relativeTo(
                &self.container,
                NSWindowOrderingMode::Above,
                Some(below),
            );
        }
        let [x, y, width, height] = placement.frame;
        let container_frame = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        if self.applied.as_ref() == Some(&placement) && self.container.frame() == container_frame {
            return;
        }
        if self.container.frame() != container_frame {
            layout_writes::record_in_view(Writer::VisualEffect, &self.container);
            self.container.setFrame(container_frame);
        }
        let [gx, gy, gw, gh] = placement.glass_frame.unwrap_or([0., 0., width, height]);
        let glass_rect = NSRect::new(NSPoint::new(gx, gy), NSSize::new(gw, gh));
        let stage_origin = if self.stage_hosted {
            NSPoint::new(0., 0.)
        } else {
            NSPoint::new(gx, gy)
        };
        let stage_rect = NSRect::new(stage_origin, NSSize::new(gw, gh));
        let content_frame = if self.stage.is_some() {
            NSRect::new(NSPoint::new(-gx, -gy), NSSize::new(width, height))
        } else {
            let whole = [0., 0., width, height];
            let [x, y, width, height] = placement.slide.map_or(whole, |slide| slide.page);
            NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
        };
        if self.applied.as_ref().map(|applied| applied.clipped) != Some(placement.clipped) {
            unsafe {
                let backing: Option<Retained<objc2::runtime::AnyObject>> =
                    msg_send![&*self.container, layer];
                if let Some(backing) = backing {
                    let _: () =
                        msg_send![&*backing, setMasksToBounds: Bool::new(placement.clipped)];
                }
            }
        }
        let mask_changed = self.applied.as_ref().is_none_or(|applied| {
            applied.holes != placement.holes
                || applied.rounded_clips != placement.rounded_clips
                || ((!placement.holes.is_empty() || !placement.rounded_clips.is_empty())
                    && applied.frame[2..4] != placement.frame[2..4])
        });
        if mask_changed {
            apply_container_mask(
                &self.container,
                [width, height],
                &placement.rounded_clips,
                &placement.holes,
            );
        }
        if let Some(glass) = &self.glass {
            if glass.frame() != glass_rect {
                layout_writes::record_in_view(Writer::VisualEffect, &self.container);
                glass.setFrame(glass_rect);
            }
            if let Some(look) = placement.glass
                && self.applied.as_ref().and_then(|applied| applied.glass) != Some(look)
            {
                look.apply(glass);
            }
        }
        if let Some(stage) = &self.stage {
            if stage.frame() != stage_rect {
                stage.setFrame(stage_rect);
            }
            place_children(
                &mut self.children,
                &placement.children,
                self.applied
                    .as_ref()
                    .map(|applied| applied.children.as_slice()),
                stage,
                &self.content,
            );
        }
        if self.content.frame() != content_frame {
            layout_writes::record_in_view(Writer::VisualEffect, &self.container);
            self.content.setFrame(content_frame);
        }
        if self.layer.contentsRect() != placement.viewport {
            self.layer.setContentsRect(placement.viewport);
        }
        if self.container.alphaValue() != placement.alpha {
            self.container.setAlphaValue(placement.alpha);
        }
        if self
            .applied
            .as_ref()
            .is_some_and(|old| old.frame != placement.frame)
            && self.in_use.has_free_drawable(COMPOSITED_DRAWABLES)
        {
            self.acquisition.prefetch(&self.layer);
        }
        self.applied = Some(placement);
    }

    fn remove(self) {
        self.container.removeFromSuperview();
    }
}

#[cfg(test)]
thread_local! {
    static GLASS_STYLE_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl SurfaceGlass {
    fn apply(&self, view: &NSView) {
        #[cfg(test)]
        GLASS_STYLE_WRITES.set(GLASS_STYLE_WRITES.get() + 1);
        let tint = self.tint.map(|tint| ns_color(tint, false));
        configure_glass(view, self.corner_radius, tint.as_deref(), self.style);
    }
}

fn place_children(
    shown: &mut Vec<(u64, Retained<NSView>)>,
    wanted: &[ChildGlass],
    previous: Option<&[ChildGlass]>,
    stage: &NSView,
    content: &NSView,
) {
    if previous == Some(wanted) {
        return;
    }
    shown.retain(|(id, view)| {
        let kept = wanted.iter().any(|child| child.id == *id);
        if !kept {
            view.removeFromSuperview();
        }
        kept
    });
    for (index, child) in wanted.iter().enumerate() {
        let applied = previous
            .and_then(|children| children.get(index))
            .filter(|previous| previous.id == child.id);
        if applied == Some(child) {
            continue;
        }
        let view = match shown.iter().find(|(id, _)| *id == child.id) {
            Some((_, view)) => view.clone(),
            None => {
                let zero = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
                let view = new_glass_view(glass_class(), zero);
                view.setWantsLayer(true);
                stage.addSubview_positioned_relativeTo(
                    &view,
                    NSWindowOrderingMode::Below,
                    Some(content),
                );
                shown.push((child.id, view.clone()));
                view
            }
        };
        let [x, y, width, height] = child.frame;
        let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        if view.frame() != frame {
            view.setFrame(frame);
        }
        if applied.is_none_or(|previous| previous.look != child.look) {
            child.look.apply(&view);
        }
        if view.alphaValue() != child.alpha {
            view.setAlphaValue(child.alpha);
        }
    }
}

impl CompositedLayer {
    fn withdraw(&mut self) {
        if unsafe { self.container.superview() }.is_some() {
            self.container.removeFromSuperview();
        }
        self.below = None;
        self.applied = None;
        self.motion = None;
    }
}

pub(super) struct Container<'a> {
    pub(super) key: u64,
    pub(super) view: &'a NSView,
    pub(super) content: &'a NSView,
}

#[derive(Default)]
pub(super) struct ShownSurfaces {
    pub(super) groups: Vec<PreparedGroup>,
    pub(super) scale: f64,
    pub(super) frame: [f64; 4],
}

impl ShownSurfaces {
    pub(super) fn changes(&self, groups: &[CompositedGroup], scale: f64, frame: [f64; 4]) -> bool {
        self.groups.len() != groups.len()
            || (!groups.is_empty() && (self.scale != scale || self.frame != frame))
            || self.groups.iter().zip(groups).any(|(shown, next)| {
                let old = &shown.group;
                let spans =
                    |group: &CompositedGroup| group.slide.map(|at| (at.clip, at.page, at.glass));
                !next.effects.is_empty()
                    || spans(old) != spans(next)
                    || !old.effects.is_empty()
                    || old.key != next.key
                    || old.bounds != next.bounds
                    || old.alpha != next.alpha
                    || old.glass != next.glass
                    || old.rounded_clips != next.rounded_clips
                    || old.holes != next.holes
                    || old.glass_children.len() != next.glass_children.len()
                    || old
                        .glass_children
                        .iter()
                        .zip(&next.glass_children)
                        .any(|(old, next)| {
                            LiquidGlassRegion {
                                order: next.order,
                                ..*old
                            } != *next
                        })
            })
    }
}

#[derive(Default)]
pub(super) struct CompositedHost {
    pub(super) surfaces: ShownSurfaces,
    deadline: Cell<Option<Instant>>,
    incoming: Cell<Vec<CompositedLayer>>,
    layers: Vec<CompositedLayer>,
    preparations: u64,
    shown: u64,
    torn_down: u64,
}

impl CompositedHost {
    pub(super) fn set_deadline(&self, deadline: Instant) {
        self.deadline.set(Some(deadline));
    }

    pub(super) fn moves_layer(&mut self, key: u64, motion: Option<&gpui::LayerMotion>) -> bool {
        let mut layers = self.layers.iter_mut();
        let shown = |layer: &&mut CompositedLayer| layer.slid && layer.applied.is_some();
        let Some(layer) = layers.find(|layer| layer.key == key && shown(layer)) else {
            return false;
        };
        if let Some(motion) = motion
            && layer.motion.as_ref() != Some(motion)
        {
            sliding_layer::drive(&layer.container, motion);
            layer.motion = Some(motion.clone());
        }
        layer.motion.is_some()
    }

    pub(super) fn keep_motions(&mut self, drawn: &[PreparedGroup]) {
        for layer in &mut self.layers {
            let slides = |ready: &PreparedGroup| ready.group.slide.map(|slide| slide.key);
            if !drawn.iter().any(|ready| slides(ready) == Some(layer.key)) {
                layer.motion = None;
            }
        }
    }

    pub(super) fn glass_under(&self, key: u64) -> Option<u64> {
        let layer = self.layers.iter().find(|layer| layer.key == key)?;
        layer.applied.as_ref()?.slide?.glass
    }

    pub(super) fn glass_motion(&self, slide: &GlassSlide) -> (u64, gpui::LayerMotion) {
        let layer = self.layers.iter().find(|layer| layer.key == slide.page);
        let layer = layer.filter(|layer| layer.slid && layer.applied.is_some());
        let motion = layer.and_then(|layer| layer.motion.clone());
        let drawn = gpui::LayerMotion::Idle(slide.offset);
        (slide.glass, motion.unwrap_or(drawn))
    }

    pub(super) fn is_idle(&self) -> bool {
        self.layers.is_empty()
    }

    pub(super) fn keys(&self) -> Vec<u64> {
        self.layers.iter().map(|layer| layer.key).collect()
    }

    pub(super) fn placed_keys(&self) -> Vec<u64> {
        self.layers
            .iter()
            .filter(|layer| layer.applied.is_some())
            .map(|layer| layer.key)
            .collect()
    }

    pub(super) fn preparations(&self) -> u64 {
        self.preparations
    }

    pub(super) fn shown(&self) -> u64 {
        self.shown
    }

    pub(super) fn torn_down(&self) -> u64 {
        self.torn_down
    }

    pub(super) fn prefetch(&self, groups: &[CompositedGroup], main: &CAMetalLayer) {
        let size = main.drawableSize();
        let window = gpui::size(
            DevicePixels(size.width as i32),
            DevicePixels(size.height as i32),
        );
        let mut incoming = self.incoming.take();
        incoming.retain(|surface| {
            groups.iter().any(|group| {
                group.key == surface.key && group.glass.is_some() == surface.glass.is_some()
            })
        });
        for group in groups {
            if self.layers.iter().any(|surface| surface.key == group.key) {
                continue;
            }
            let Some(pixels) = PixelRect::covering(group.bounds, window) else {
                continue;
            };
            let surface = match incoming.iter().position(|layer| layer.key == group.key) {
                Some(index) => &incoming[index],
                None => {
                    incoming.push(CompositedLayer::new(group.key, main, group.glass.is_some()));
                    incoming.last().unwrap()
                }
            };
            let backing = pixels.backing_size();
            if surface.layer.drawableSize() != backing {
                surface.acquisition.cancel_prefetch();
                surface.layer.setDrawableSize(backing);
            }
            surface.acquisition.prefetch(&surface.layer);
        }
        self.incoming.set(incoming);
        for layer in &self.layers {
            if layer.in_use.has_free_drawable(COMPOSITED_DRAWABLES)
                && let Some(group) = groups.iter().find(|group| group.key == layer.key)
                && group.glass.is_some() == layer.glass.is_some()
                && let Some(pixels) = PixelRect::covering(group.bounds, window)
                && layer.layer.pixelFormat() == main.pixelFormat()
                && layer.layer.drawableSize() == pixels.backing_size()
            {
                layer.acquisition.prefetch(&layer.layer);
            } else {
                layer.acquisition.cancel_prefetch();
            }
        }
    }

    #[cfg(feature = "test-support")]
    pub(super) fn wait_for_fetches(
        &self,
        groups: &[CompositedGroup],
        main: &CAMetalLayer,
        deadline: Instant,
    ) -> bool {
        self.prefetch(groups, main);
        let NSSize { width, height } = main.drawableSize();
        let window = gpui::size(DevicePixels(width as i32), DevicePixels(height as i32));
        let incoming = self.incoming.take();
        let landed = incoming
            .iter()
            .chain(&self.layers)
            .filter(|surface| {
                surface.in_use.has_free_drawable(COMPOSITED_DRAWABLES)
                    && surface.layer.pixelFormat() == main.pixelFormat()
                    && groups.iter().any(|group| {
                        group.key == surface.key
                            && group.glass.is_some() == surface.glass.is_some()
                            && PixelRect::covering(group.bounds, window).is_some_and(|pixels| {
                                surface.layer.drawableSize() == pixels.backing_size()
                            })
                    })
            })
            .all(|surface| {
                surface.acquisition.wait_for_fetch(&surface.layer, deadline) == Some(true)
            });
        self.incoming.set(incoming);
        landed
    }

    pub(super) fn cancel_prefetch(&self) {
        self.incoming.take();
        for layer in &self.layers {
            layer.acquisition.cancel_prefetch();
        }
    }

    pub(super) fn park_drawables(&self) {
        self.cancel_prefetch();
        let parked = NSSize::new(1., 1.);
        for layer in &self.layers {
            if layer.layer.drawableSize() != parked {
                layer.layer.setDrawableSize(parked);
            }
        }
    }

    pub(super) fn layers_for(
        &mut self,
        groups: &[CompositedGroup],
        like: &CAMetalLayer,
        scale_factor: f64,
        window: Size<DevicePixels>,
    ) -> Vec<GroupLayer> {
        self.layers.append(self.incoming.get_mut());
        let deadline = self
            .deadline
            .take()
            .unwrap_or_else(|| Instant::now() + FRAME_DRAWABLE_WAIT);
        self.preparations += 1;
        let preparation = self.preparations;
        groups
            .iter()
            .filter_map(|group| {
                let pixels = PixelRect::covering(group.bounds, window)?;
                let glass = group.glass.is_some();
                let index = match self.layers.iter().position(|layer| layer.key == group.key) {
                    Some(index) if self.layers[index].glass.is_some() == glass => index,
                    Some(index) => {
                        self.surfaces.groups.clear();
                        let stale = std::mem::replace(
                            &mut self.layers[index],
                            CompositedLayer::new(group.key, like, glass),
                        );
                        stale.remove();
                        index
                    }
                    None => {
                        self.layers
                            .push(CompositedLayer::new(group.key, like, glass));
                        self.layers.len() - 1
                    }
                };
                self.layers[index].prepared = preparation;
                let surface = &self.layers[index];
                let layer = &surface.layer;
                if layer.presentsWithTransaction() != like.presentsWithTransaction() {
                    with_disabled_actions(|| {
                        layer.setPresentsWithTransaction(like.presentsWithTransaction())
                    });
                }
                if layer.pixelFormat() != like.pixelFormat() {
                    surface.acquisition.cancel_prefetch();
                    layer.setPixelFormat(like.pixelFormat());
                    layer.setColorspace(like.colorspace().as_deref());
                }
                let size = pixels.backing_size();
                if layer.drawableSize() != size {
                    surface.acquisition.cancel_prefetch();
                    layer.setDrawableSize(size);
                }
                if layer.contentsScale() != scale_factor {
                    layer.setContentsScale(scale_factor);
                }
                if !surface.in_use.has_free_drawable(COMPOSITED_DRAWABLES) {
                    surface.acquisition.cancel_prefetch();
                    return None;
                }
                let request = surface.acquisition.frame_request(layer)?;
                Some(GroupLayer {
                    group: PreparedGroup {
                        group: group.clone(),
                        pixels,
                    },
                    request,
                    format: layer.pixelFormat(),
                    deadline,
                    in_use: surface.in_use.clone(),
                })
            })
            .collect()
    }

    pub(super) fn place(
        &mut self,
        layout: &CompositedLayout,
        host: &NSView,
        gpui_view: &NSView,
    ) -> Vec<Container<'_>> {
        let mut previous = None;
        let mut reorder = false;
        for placement in &layout.containers {
            let Some(layer) = self
                .layers
                .iter_mut()
                .find(|layer| layer.key == placement.key)
            else {
                continue;
            };
            if layer.applied.is_none() {
                self.shown += 1;
            }
            let below = previous.as_ref().map(|(key, _)| *key);
            reorder |= layer.below != below || layer.applied.is_none();
            layer.below = below;
            let anchor = previous
                .as_ref()
                .map_or(gpui_view, |(_, view): &(u64, Retained<NSView>)| &**view);
            layer.place(placement.clone(), host, anchor, reorder);
            let slid = std::mem::replace(&mut layer.slid, placement.slide.is_some());
            if layer.motion.is_none() && (slid || layer.slid) {
                let offset = placement.slide.map_or(0., |slide| slide.offset);
                sliding_layer::drive(&layer.container, &gpui::LayerMotion::Idle(offset));
            }
            previous = Some((layer.key, layer.container.clone()));
        }
        self.layers
            .iter()
            .filter(|layer| layout.container(layer.key).is_some())
            .map(|layer| Container {
                key: layer.key,
                view: &layer.container,
                content: &layer.content,
            })
            .collect()
    }

    pub(super) fn retire_unplaced(&mut self, layout: &CompositedLayout) {
        let mut index = 0;
        while index < self.layers.len() {
            let layer = &mut self.layers[index];
            if layout.container(layer.key).is_some() {
                index += 1;
            } else if layer.prepared > layout.planned_after {
                layer.withdraw();
                index += 1;
            } else {
                self.layers.remove(index).remove();
                self.torn_down += 1;
            }
        }
    }

    pub(super) fn remove(self) {
        for layer in self.layers {
            layer.remove();
        }
    }
}

pub(super) fn moves_groups(placed: &[u64], drawn: &[PreparedGroup]) -> bool {
    placed.len() != drawn.len()
        || drawn
            .iter()
            .any(|prepared| !placed.contains(&prepared.group.key))
}

fn drawable_fits(
    texture: &ProtocolObject<dyn MTLTexture>,
    pixels: PixelRect,
    format: MTLPixelFormat,
) -> bool {
    let (width, height) = pixels.backing();
    texture.width() == width as usize
        && texture.height() == height as usize
        && texture.pixelFormat() == format
}

pub(super) fn prepare(
    groups: &[CompositedGroup],
    acquire: impl FnOnce(&[CompositedGroup]) -> Vec<GroupLayer>,
) -> Prepared {
    if groups.is_empty() {
        return Prepared::none();
    }
    let layers = acquire(groups);
    let mut prepared = Prepared::none();
    for GroupLayer {
        group,
        request,
        format,
        deadline,
        in_use,
    } in layers
    {
        let Some(drawable) = request.drawable(deadline) else {
            continue;
        };
        let texture = drawable.texture();
        if !drawable_fits(&texture, group.pixels, format) {
            continue;
        }
        prepared
            .targets
            .push(gpui_apple::metal_renderer::CompositedTarget {
                index: group.group.index,
                origin: [group.pixels.x as f32, group.pixels.y as f32],
                drawable,
                texture,
                lease: in_use.lease(),
            });
        prepared.groups.push(group);
    }
    prepared.keep_paint_order(groups);
    prepared
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn the_glass_of_a_page_without_a_drawable_stays_with_its_inline_paint() {
        let mut page = test_glass_group();
        page.glass = None;
        page.slide = Some(gpui::LayerSlide {
            key: 9,
            clip: page.bounds,
            page: page.bounds,
            offset: ScaledPixels(-90.),
            glass: Some(7),
            layered: true,
        });
        let plain = CompositedGroup {
            slide: None,
            ..page.clone()
        };
        let slides = GlassSlide::all(&[page, plain], 2.);
        assert_eq!(slides.len(), 1);
        let motion = CompositedHost::default().glass_motion(&slides[0]);
        assert_eq!(motion, (7, gpui::LayerMotion::Idle(-45.)));
    }

    #[test]
    fn collecting_the_glass_starts_its_wait_anew() {
        let host = CompositedHost::default();
        let before_drawing = Instant::now();
        let after_drawing = before_drawing + FRAME_DRAWABLE_WAIT;
        host.set_deadline(before_drawing);
        host.set_deadline(after_drawing);
        assert_eq!(host.deadline.get(), Some(after_drawing));
    }

    fn scaled(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(y)),
            size: size(ScaledPixels(width), ScaledPixels(height)),
        }
    }

    fn test_glass_group() -> CompositedGroup {
        let bounds = scaled(20., 20., 200., 100.);
        CompositedGroup {
            index: 0,
            key: 9,
            bounds,
            alpha: 1.,
            effects: Vec::new(),
            glass: Some(gpui::NativeGlassSurface {
                id: 9,
                bounds,
                content_mask: bounds,
                corner_radius: ScaledPixels(24.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            }),
            glass_children: Vec::new(),
            rounded_clips: Vec::new(),
            holes: Vec::new(),
            slide: None,
        }
    }

    #[test]
    fn only_missing_visible_glass_requires_another_drawable() {
        let window = size(DevicePixels(800), DevicePixels(600));
        let group = test_glass_group();
        let mut prepared = Prepared::none();
        let mut plain = group.clone();
        plain.glass = None;
        plain.index = 1;
        assert!(!prepared.missing_visible_glass(std::slice::from_ref(&plain), window));
        assert!(!prepared.missing_visible_glass(
            std::slice::from_ref(&group),
            size(DevicePixels(10), DevicePixels(10))
        ));
        assert!(prepared.missing_visible_glass(std::slice::from_ref(&group), window));
        prepared.groups.push(PreparedGroup {
            group: group.clone(),
            pixels: PixelRect::covering(group.bounds, window).unwrap(),
        });
        assert!(!prepared.missing_visible_glass(&[group, plain], window));
    }

    #[test]
    fn only_native_surface_changes_require_a_transaction() {
        let group = test_glass_group();
        let bounds = group.bounds;
        let frame = [0., 0., 400., 300.];
        assert!(ShownSurfaces::default().changes(std::slice::from_ref(&group), 2., frame));
        let shown = ShownSurfaces {
            groups: vec![PreparedGroup {
                group: group.clone(),
                pixels: PixelRect::covering(bounds, size(DevicePixels(800), DevicePixels(600)))
                    .unwrap(),
            }],
            scale: 2.,
            frame,
        };
        let changes = |next| shown.changes(&[next], 2., frame);
        for index in 0..5 {
            assert!(!changes(CompositedGroup {
                index,
                ..group.clone()
            }));
        }
        assert!(changes(CompositedGroup {
            bounds: scaled(21., 20., 200., 100.),
            ..group.clone()
        }));
        assert!(changes(CompositedGroup {
            bounds: scaled(20., 20., 201., 100.),
            ..group.clone()
        }));
        assert!(changes(CompositedGroup {
            alpha: 0.5,
            ..group.clone()
        }));
        let mut styled = group.clone();
        styled.glass.as_mut().unwrap().corner_radius = ScaledPixels(12.);
        assert!(changes(styled));
        let mut clipped = group.clone();
        clipped.rounded_clips.push(GlassClip {
            bounds,
            corner_radii: gpui::Corners::all(ScaledPixels(16.)),
        });
        assert!(changes(clipped));
        assert!(shown.changes(&[], 2., frame));
        let mut upper = shown.groups[0].clone();
        upper.group.key = 10;
        upper.group.glass = None;
        let mut stacked = shown;
        stacked.groups.push(upper.clone());
        assert!(!stacked.changes(&[group.clone(), upper.group.clone()], 2., frame));
        assert!(stacked.changes(&[upper.group, group], 2., frame));
    }

    #[test]
    fn a_group_covers_whole_device_pixels_within_the_window() {
        let window = size(DevicePixels(400), DevicePixels(300));
        assert_eq!(
            PixelRect::covering(scaled(10.5, 20.25, 100., 50.), window),
            Some(PixelRect {
                x: 10,
                y: 20,
                width: 101,
                height: 51,
            })
        );
        assert_eq!(
            PixelRect::covering(scaled(-8., -4., 20., 10.), window),
            Some(PixelRect {
                x: 0,
                y: 0,
                width: 12,
                height: 6,
            })
        );
        assert_eq!(
            PixelRect::covering(scaled(500., 0., 20., 10.), window),
            None
        );
    }

    fn drawn(keys: &[u64]) -> Vec<PreparedGroup> {
        keys.iter()
            .enumerate()
            .map(|(index, &key)| PreparedGroup {
                group: CompositedGroup {
                    index,
                    key,
                    bounds: scaled(20., 20., 200., 100.),
                    alpha: 0.5,
                    effects: vec![key],
                    glass: None,
                    glass_children: Vec::new(),
                    rounded_clips: Vec::new(),
                    holes: Vec::new(),
                    slide: None,
                },
                pixels: PixelRect {
                    x: 20,
                    y: 20,
                    width: 200,
                    height: 100,
                },
            })
            .collect()
    }

    #[test]
    fn a_frame_moves_groups_only_when_it_places_or_withdraws_a_layer() {
        assert!(!moves_groups(&[], &drawn(&[])));
        assert!(!moves_groups(&[7], &drawn(&[7])));
        assert!(!moves_groups(&[7, 9], &drawn(&[9, 7])));
        assert!(moves_groups(&[7], &drawn(&[])), "the fade ends inline");
        assert!(
            moves_groups(&[], &drawn(&[7])),
            "the fade starts in its layer"
        );
        assert!(moves_groups(&[7], &drawn(&[9])));
        assert!(moves_groups(&[7, 9], &drawn(&[7])));
    }

    #[test]
    fn a_withdrawn_container_no_longer_counts_as_placed() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let like = CAMetalLayer::new();
        like.setDevice(Some(&device));
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(400., 300.));
        let host: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        let gpui_view: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        host.addSubview(&gpui_view);
        let window = size(DevicePixels(800), DevicePixels(600));
        let group = CompositedGroup {
            index: 0,
            key: 7,
            bounds: scaled(20., 20., 200., 100.),
            alpha: 0.5,
            effects: vec![7],
            glass: None,
            glass_children: Vec::new(),
            rounded_clips: Vec::new(),
            holes: Vec::new(),
            slide: None,
        };
        let mut composited = CompositedHost::default();
        like.setDrawableSize(NSSize::new(800., 600.));
        composited.prefetch(std::slice::from_ref(&group), &like);
        assert!(composited.layers.is_empty());
        let warming = composited.incoming.get_mut()[0].layer.clone();
        composited.prefetch(std::slice::from_ref(&group), &like);
        let prepared = composited.layers_for(std::slice::from_ref(&group), &like, 2., window);
        assert!(composited.incoming.get_mut().is_empty());
        assert!(std::ptr::eq(&*warming, &*composited.layers[0].layer));
        let groups = prepared
            .into_iter()
            .map(|layer| layer.group)
            .collect::<Vec<_>>();
        let shown = CompositedLayout::new(
            &groups,
            2.,
            [0., 0., 400., 300.],
            composited.preparations(),
            |rect| rect,
        );
        drop(composited.place(&shown, &host, &gpui_view));
        assert_eq!(composited.placed_keys(), vec![7]);
        let planned_before_the_next_fade = composited.preparations();
        composited.layers_for(std::slice::from_ref(&group), &like, 2., window);
        let without = CompositedLayout {
            planned_after: planned_before_the_next_fade,
            ..CompositedLayout::default()
        };
        composited.retire_unplaced(&without);
        assert_eq!(composited.keys(), vec![7], "the later fade keeps its layer");
        assert!(
            composited.placed_keys().is_empty(),
            "a withdrawn container is out of the window, so the stacking must be redone"
        );
        assert_eq!(host.subviews().len(), 1);
    }

    #[test]
    fn a_page_without_a_drawable_keeps_the_pages_under_it_inline_too() {
        let page = |index: usize, left: f32| {
            let clip = scaled(left, 20., 100., 100.);
            let mut group = test_glass_group();
            (group.index, group.key, group.glass) = (index, index as u64, None);
            group.slide = Some(gpui::LayerSlide {
                key: group.key,
                clip,
                page: clip,
                offset: ScaledPixels(0.),
                glass: None,
                layered: true,
            });
            group
        };
        let groups = [page(0, 0.), page(1, 50.), page(2, 400.)];
        let shown = |ready: &[usize]| {
            let mut prepared = Prepared::none();
            prepared
                .groups
                .extend(ready.iter().map(|index| PreparedGroup {
                    group: groups[*index].clone(),
                    pixels: PixelRect {
                        x: 0,
                        y: 20,
                        width: 100,
                        height: 100,
                    },
                }));
            prepared.keep_paint_order(&groups);
            let kept = prepared.groups.iter().map(|ready| ready.group.index);
            kept.collect::<Vec<_>>()
        };
        assert_eq!(shown(&[0, 1, 2]), [0, 1, 2]);
        assert_eq!(shown(&[0, 2]), [2], "the page under a missing one");
        assert_eq!(shown(&[1, 2]), [1, 2], "the page over a missing one");
        assert_eq!(shown(&[0, 1]), [0, 1], "a missing page elsewhere");
    }

    #[test]
    fn glass_under_a_page_without_a_drawable_waits_for_it() {
        let glass = test_glass_group();
        let mut page = test_glass_group();
        (page.index, page.key, page.glass) = (1, 1, None);
        page.slide = Some(gpui::LayerSlide {
            key: 1,
            clip: scaled(100., 20., 200., 100.),
            page: scaled(100., 20., 200., 100.),
            offset: ScaledPixels(0.),
            glass: None,
            layered: true,
        });
        let window = size(DevicePixels(800), DevicePixels(600));
        let ready = |group: &CompositedGroup| PreparedGroup {
            group: group.clone(),
            pixels: PixelRect::covering(group.bounds, window).unwrap(),
        };
        let groups = [glass.clone(), page.clone()];
        let mut both = Prepared::none();
        both.groups.extend([ready(&glass), ready(&page)]);
        both.keep_paint_order(&groups);
        assert_eq!(both.groups.len(), 2);
        assert!(!both.missing_visible_glass(&groups, window));
        let mut without_page = Prepared::none();
        without_page.groups.push(ready(&glass));
        without_page.keep_paint_order(&groups);
        assert!(without_page.groups.is_empty(), "glass would cover the page");
        assert!(without_page.missing_visible_glass(&groups, window));
    }

    #[test]
    fn a_sliding_page_is_clipped_and_takes_motion_only_while_it_is_placed() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let like = CAMetalLayer::new();
        like.setDevice(Some(&device));
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(400., 300.));
        let host: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        let gpui_view: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        host.addSubview(&gpui_view);
        let window = size(DevicePixels(800), DevicePixels(600));
        let clip = scaled(20.75, 20.5, 99.5, 99.);
        let group = CompositedGroup {
            index: 0,
            key: 7,
            bounds: scaled(0., 20., 300., 100.),
            alpha: 1.,
            effects: Vec::new(),
            glass: None,
            glass_children: Vec::new(),
            rounded_clips: Vec::new(),
            holes: Vec::new(),
            slide: Some(gpui::LayerSlide {
                key: 7,
                clip,
                page: scaled(220., 20., 300., 100.),
                offset: ScaledPixels(60.),
                glass: None,
                layered: true,
            }),
        };
        let mut composited = CompositedHost::default();
        let groups = composited
            .layers_for(std::slice::from_ref(&group), &like, 2., window)
            .into_iter()
            .map(|layer| layer.group)
            .collect::<Vec<_>>();
        let motion = gpui::LayerMotion::Tracking(45.);
        assert!(
            !composited.moves_layer(7, Some(&motion)),
            "nothing is placed yet"
        );
        let layout = CompositedLayout::new(
            &groups,
            2.,
            [0., 0., 400., 300.],
            composited.preparations(),
            |rect| rect,
        );
        assert!(layout.containers[0].clipped);
        let placed = composited.place(&layout, &host, &gpui_view);
        let shown = placed[0].view.frame();
        assert_eq!(shown.origin, NSPoint::new(10.375, 300. - 59.75));
        assert_eq!(shown.size, NSSize::new(49.75, 49.5), "exactly the clip");
        let page = placed[0].content.frame();
        assert_eq!(shown.origin.x + page.origin.x, 110.);
        assert_eq!(shown.origin.y + page.origin.y, 300. - 60.);
        assert_eq!(page.size, NSSize::new(150., 50.), "every page pixel");
        drop(placed);
        assert!(!composited.moves_layer(7, None));
        assert!(composited.moves_layer(7, Some(&motion)));
        assert!(composited.moves_layer(7, None));
        composited.keep_motions(&groups);
        assert!(composited.moves_layer(7, None));
        composited.keep_motions(&[]);
        assert!(
            !composited.moves_layer(7, None),
            "a page drawn inline redraws before its layer is withdrawn"
        );
        assert!(composited.moves_layer(7, Some(&motion)));
        let before = CompositedLayout {
            planned_after: 0,
            ..CompositedLayout::default()
        };
        composited.retire_unplaced(&before);
        assert!(
            !composited.moves_layer(7, None),
            "a withdrawn page redraws again"
        );
    }

    #[test]
    fn a_container_reused_without_a_slide_sheds_its_offset() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let like = CAMetalLayer::new();
        like.setDevice(Some(&device));
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(400., 300.));
        let host: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        let gpui_view: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        host.addSubview(&gpui_view);
        let window = size(DevicePixels(800), DevicePixels(600));
        let mut group = test_glass_group();
        group.glass = None;
        let plain = group.clone();
        group.slide = Some(gpui::LayerSlide {
            key: group.key,
            clip: group.bounds,
            page: group.bounds,
            offset: ScaledPixels(60.),
            glass: None,
            layered: true,
        });
        let mut composited = CompositedHost::default();
        composited.layers_for(std::slice::from_ref(&group), &like, 2., window);
        let place = |composited: &mut CompositedHost, group: &CompositedGroup| {
            let groups = [PreparedGroup {
                group: group.clone(),
                pixels: PixelRect::covering(group.bounds, window).unwrap(),
            }];
            let view = [0., 0., 400., 300.];
            let layout =
                CompositedLayout::new(&groups, 2., view, composited.preparations(), |rect| rect);
            composited.keep_motions(&groups);
            let placed = composited.place(&layout, &host, &gpui_view);
            let path = objc2_foundation::ns_string!("sublayerTransform.translation.x");
            unsafe {
                let layer: Retained<AnyObject> = msg_send![placed[0].view, layer];
                let offset: Retained<AnyObject> = msg_send![&*layer, valueForKeyPath: path];
                let offset: f64 = msg_send![&*offset, doubleValue];
                offset
            }
        };
        assert_eq!(place(&mut composited, &group), 30.);
        let motion = gpui::LayerMotion::Tracking(45.);
        assert!(composited.moves_layer(9, Some(&motion)));
        assert_eq!(place(&mut composited, &group), 45.);
        assert_eq!(place(&mut composited, &plain), 0.);
        assert!(!composited.moves_layer(9, Some(&motion)));
        assert_eq!(place(&mut composited, &plain), 0.);
    }

    #[test]
    fn a_glass_surface_puts_its_content_on_glass_above_gpui_and_lets_hits_through() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let like = CAMetalLayer::new();
        like.setDevice(Some(&device));
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(400., 300.));
        let host: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        let gpui_view: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        host.addSubview(&gpui_view);
        let group = CompositedGroup {
            index: 0,
            key: 9,
            bounds: scaled(20., 20., 200., 100.),
            alpha: 1.,
            effects: Vec::new(),
            glass: Some(gpui::NativeGlassSurface {
                id: 9,
                bounds: scaled(20., 20., 200., 100.),
                content_mask: scaled(20., 20., 200., 100.),
                corner_radius: ScaledPixels(24.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            }),
            glass_children: vec![LiquidGlassRegion {
                id: 4,
                order: 0,
                bounds: scaled(40., 60., 40., 20.),
                content_mask: scaled(40., 60., 40., 20.),
                corner_radius: ScaledPixels(8.),
                tint: None,
                style: LiquidGlassStyle::InteractiveClear,
                group_id: None,
                alpha: 0.4,
                triangle: None,
            }],
            rounded_clips: Vec::new(),
            holes: Vec::new(),
            slide: None,
        };
        let mut composited = CompositedHost::default();
        let groups = composited
            .layers_for(
                std::slice::from_ref(&group),
                &like,
                2.,
                size(DevicePixels(800), DevicePixels(600)),
            )
            .into_iter()
            .map(|layer| layer.group)
            .collect::<Vec<_>>();
        let layout = CompositedLayout::new(
            &groups,
            2.,
            [0., 0., 400., 300.],
            composited.preparations(),
            |rect| rect,
        );
        assert_eq!(layout.containers[0].glass.unwrap().corner_radius, 12.);
        let containers = composited.place(&layout, &host, &gpui_view);
        let container = containers[0].view;
        let content = containers[0].content;
        let subviews = host.subviews();
        assert!(std::ptr::eq(&*subviews.objectAtIndex(1), container));
        let glass = container.subviews().objectAtIndex(0);
        assert!(!std::ptr::eq(&*glass, content));
        assert_eq!(glass.frame().size, NSSize::new(100., 50.));
        assert_eq!(content.frame().size, NSSize::new(100., 50.));
        let stage = unsafe { content.superview() }.expect("content is on the glass");
        assert!(!std::ptr::eq(&*stage, &*host) && !std::ptr::eq(&*stage, container));
        let staged = stage.subviews();
        assert_eq!(staged.len(), 2, "the tile's glass and then the content");
        let tile = staged.objectAtIndex(0);
        assert!(std::ptr::eq(&*staged.objectAtIndex(1), content));
        crate::window::liquid_glass::assert_adaptive_appearance_off(&glass);
        crate::window::liquid_glass::assert_adaptive_appearance_off(&tile);
        assert_eq!(
            tile.frame(),
            NSRect::new(NSPoint::new(10., 20.), NSSize::new(20., 10.)),
            "the tile sits where it was painted on the surface"
        );
        assert!((tile.alphaValue() - 0.4).abs() < 1e-6);
        let inside = NSPoint::new(50., 260.);
        assert_eq!(
            container.frame(),
            NSRect::new(NSPoint::new(10., 240.), NSSize::new(100., 50.))
        );
        let hit: Option<Retained<NSView>> = unsafe { msg_send![&*host, hitTest: inside] };
        assert!(hit.is_some_and(|hit| std::ptr::eq(&*hit, &*gpui_view)));

        let mut moved = layout.clone();
        let writes = GLASS_STYLE_WRITES.get();
        moved.containers[0].alpha = 0.8;
        composited.place(&moved, &host, &gpui_view);
        moved.containers[0].children[0].frame[0] = 12.;
        moved.containers[0].children[0].alpha = 0.75;
        composited.place(&moved, &host, &gpui_view);
        assert_eq!(tile.frame().origin.x, 12.);
        assert_eq!(tile.alphaValue(), 0.75);
        assert_eq!(GLASS_STYLE_WRITES.get(), writes);
        moved.containers[0].children[0].look.corner_radius += 1.;
        composited.place(&moved, &host, &gpui_view);
        assert_eq!(GLASS_STYLE_WRITES.get(), writes + 1);
    }

    #[test]
    fn later_overlap_is_above_glass_and_passes_hits_to_gpui() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let like = CAMetalLayer::new();
        like.setDevice(Some(&device));
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(400., 300.));
        let host: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        let gpui_view: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        host.addSubview(&gpui_view);
        let mut scene = gpui::Scene::default();
        let quad = |x| {
            let bounds = scaled(x, 40., 40., 20.);
            gpui::Quad {
                bounds,
                content_mask: gpui::ContentMask { bounds },
                background: gpui::red().into(),
                ..Default::default()
            }
        };
        scene.insert_primitive(quad(30.));
        scene.push_group(0.5);
        scene.push_glass_surface(
            gpui::NativeGlassSurface {
                id: 9,
                bounds: scaled(20., 20., 200., 100.),
                content_mask: scaled(20., 20., 200., 100.),
                corner_radius: ScaledPixels(24.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            },
            1.,
        );
        scene.pop_group();
        scene.pop_group();
        scene.insert_primitive(quad(40.));
        scene.insert_primitive(quad(260.));
        scene.finish();
        assert_eq!(
            scene.quads.iter().map(|q| q.bounds).collect::<Vec<_>>(),
            [quad(30.).bounds, quad(260.).bounds]
        );
        let mut composited = CompositedHost::default();
        let groups = composited
            .layers_for(
                &scene.composited_groups(),
                &like,
                2.,
                size(DevicePixels(800), DevicePixels(600)),
            )
            .into_iter()
            .map(|layer| layer.group)
            .collect::<Vec<_>>();
        let layout = CompositedLayout::new(
            &groups,
            2.,
            [0., 0., 400., 300.],
            composited.preparations(),
            |rect| rect,
        );
        assert_eq!(layout.containers.len(), 2);
        let mut reversed = layout.clone();
        reversed.containers.reverse();
        drop(composited.place(&reversed, &host, &gpui_view));
        let containers = composited.place(&layout, &host, &gpui_view);
        let subviews = host.subviews();
        assert!(std::ptr::eq(
            &*subviews.objectAtIndex(1),
            containers[0].view
        ));
        assert!(std::ptr::eq(
            &*subviews.objectAtIndex(2),
            containers[1].view
        ));
        assert_eq!(containers[0].view.alphaValue(), 0.5);
        assert_eq!(containers[1].view.alphaValue(), 1.);
        assert_eq!(containers[1].view.frame().size, NSSize::new(20., 10.));
        let hit: Option<Retained<NSView>> =
            unsafe { msg_send![&*host, hitTest: NSPoint::new(25., 275.)] };
        assert!(hit.is_some_and(|hit| std::ptr::eq(&*hit, &*gpui_view)));
    }

    #[test]
    fn bucket_padding_below_and_right_of_the_top_left_viewport_is_cropped() {
        for width in 1..=2048 {
            let pixels = PixelRect {
                x: 7,
                y: 9,
                width,
                height: 2049 - width,
            };
            let (w, h) = pixels.backing();
            let viewport = pixels.viewport();
            assert_eq!(viewport.origin.x, 0.);
            assert_eq!(
                (viewport.origin.y * f64::from(h)).round() as u32,
                h - pixels.height
            );
            assert_eq!(
                ((viewport.origin.y + viewport.size.height) * f64::from(h)).round() as u32,
                h
            );
            assert_eq!((viewport.size.width * f64::from(w)).round() as u32, width);
            assert_eq!(
                (viewport.size.height * f64::from(h)).round() as u32,
                pixels.height
            );
        }
    }

    #[test]
    fn a_group_drawable_of_another_format_is_not_drawn_into() {
        use objc2_metal::MTLDevice as _;
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let pixels = PixelRect {
            x: 0,
            y: 0,
            width: 64,
            height: 32,
        };
        let texture = |format: MTLPixelFormat, width: usize| {
            let descriptor = objc2_metal::MTLTextureDescriptor::new();
            unsafe {
                descriptor.setWidth(width);
                descriptor.setHeight(32);
            }
            descriptor.setPixelFormat(format);
            descriptor.setUsage(objc2_metal::MTLTextureUsage::RenderTarget);
            device
                .newTextureWithDescriptor(&descriptor)
                .expect("a texture")
        };
        let eight_bit = texture(MTLPixelFormat::BGRA8Unorm, 64);
        let deep = texture(MTLPixelFormat::RGBA16Float, 64);
        let narrow = texture(MTLPixelFormat::RGBA16Float, 32);
        assert!(drawable_fits(&deep, pixels, MTLPixelFormat::RGBA16Float));
        assert!(!drawable_fits(
            &eight_bit,
            pixels,
            MTLPixelFormat::RGBA16Float
        ));
        assert!(!drawable_fits(&deep, pixels, MTLPixelFormat::BGRA8Unorm));
        assert!(!drawable_fits(&narrow, pixels, MTLPixelFormat::RGBA16Float));
    }

    #[test]
    fn a_container_sits_where_its_pixels_are_in_the_host() {
        let pixels = PixelRect {
            x: 20,
            y: 40,
            width: 200,
            height: 100,
        };
        assert_eq!(
            pixels.frame_in_host(2., [0., 0., 400., 300.]),
            [10., 300. - 20. - 50., 100., 50.]
        );
        assert_eq!(
            pixels.frame_in_host(2., [30., 12., 400., 300.]),
            [40., 12. + 300. - 20. - 50., 100., 50.]
        );
        assert_eq!(pixels.frame_in_gpui_view(2., 300.), [10., 230., 100., 50.]);
    }

    #[test]
    fn clipped_glass_surface_masks_container_and_preserves_full_glass_frame() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let like = CAMetalLayer::new();
        like.setDevice(Some(&device));
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(400., 300.));
        let host: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        let gpui_view: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        host.addSubview(&gpui_view);
        let group = CompositedGroup {
            index: 0,
            key: 17,
            bounds: scaled(20., 60., 200., 60.),
            alpha: 1.,
            effects: Vec::new(),
            glass: Some(gpui::NativeGlassSurface {
                id: 17,
                bounds: scaled(20., 20., 200., 100.),
                content_mask: scaled(20., 60., 200., 200.),
                corner_radius: ScaledPixels(24.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            }),
            glass_children: Vec::new(),
            rounded_clips: Vec::new(),
            holes: Vec::new(),
            slide: None,
        };
        let mut composited = CompositedHost::default();
        let groups = composited
            .layers_for(
                std::slice::from_ref(&group),
                &like,
                2.,
                size(DevicePixels(800), DevicePixels(600)),
            )
            .into_iter()
            .map(|layer| layer.group)
            .collect::<Vec<_>>();
        let layout = CompositedLayout::new(
            &groups,
            2.,
            [0., 0., 400., 300.],
            composited.preparations(),
            |rect| rect,
        );
        assert!(layout.containers[0].clipped);
        let containers = composited.place(&layout, &host, &gpui_view);
        let container = containers[0].view;
        let glass = container.subviews().objectAtIndex(0);
        let masks: Bool = unsafe {
            let layer: Retained<objc2::runtime::AnyObject> = msg_send![container, layer];
            msg_send![&*layer, masksToBounds]
        };
        assert!(masks.as_bool());
        assert_eq!(container.frame().size, NSSize::new(100., 30.));
        assert_eq!(
            glass.frame(),
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(100., 50.))
        );
    }

    #[test]
    fn holes_mask_and_clear_on_composited_glass_container() {
        let Some(device) = objc2_metal::MTLCreateSystemDefaultDevice() else {
            return;
        };
        let like = CAMetalLayer::new();
        like.setDevice(Some(&device));
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(400., 300.));
        let host: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        let gpui_view: Retained<NSView> =
            unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
        host.addSubview(&gpui_view);
        let mut group = test_glass_group();
        group.holes.push(GlassHole {
            alpha: 1.,
            bounds: scaled(20., 20., 100., 100.),
            clip: scaled(20., 20., 100., 100.),
            corner_radii: gpui::Corners::all(ScaledPixels(16.)),
            triangle: None,
        });
        let mut composited = CompositedHost::default();
        let groups = composited
            .layers_for(
                std::slice::from_ref(&group),
                &like,
                2.,
                size(DevicePixels(800), DevicePixels(600)),
            )
            .into_iter()
            .map(|layer| layer.group)
            .collect::<Vec<_>>();
        let layout = CompositedLayout::new(
            &groups,
            2.,
            [0., 0., 400., 300.],
            composited.preparations(),
            |rect| rect,
        );
        assert_eq!(layout.containers[0].holes.len(), 1);
        assert_eq!(layout.containers[0].holes[0].frame, [0., 0., 50., 50.]);
        let containers = composited.place(&layout, &host, &gpui_view);
        let has_mask = |view: &NSView| -> bool {
            let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
            layer
                .and_then(|layer| {
                    let mask: Option<Retained<AnyObject>> = unsafe { msg_send![&*layer, mask] };
                    mask
                })
                .is_some()
        };
        assert!(has_mask(containers[0].view));
        drop(containers);

        let mut cleared_layout = layout.clone();
        cleared_layout.containers[0].holes.clear();
        let containers = composited.place(&cleared_layout, &host, &gpui_view);
        assert!(!has_mask(containers[0].view));
    }

    #[test]
    fn fading_glass_occluders_multiply_only_inside_their_clips_and_clear_on_reuse() {
        use objc2_core_graphics::{
            CGBitmapContextCreate, CGBitmapContextGetData, CGColorSpace, CGImageAlphaInfo,
            kCGColorSpaceSRGB,
        };

        let layer: Retained<AnyObject> = unsafe { msg_send![class!(CALayer), layer] };
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(100., 100.));
        unsafe {
            let _: () = msg_send![&*layer, setFrame: frame];
            set_layer_color(&layer, Some(&objc2_app_kit::NSColor::blackColor()));
        }
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        let sample = |holes: &[ContainerHole]| {
            update_container_mask(&layer, [100., 100.], &[], holes);
            let context = unsafe {
                CGBitmapContextCreate(
                    ptr::null_mut(),
                    100,
                    100,
                    8,
                    400,
                    Some(&space),
                    CGImageAlphaInfo::PremultipliedLast.0,
                )
            }
            .unwrap();
            unsafe {
                let _: () = msg_send![&*layer, renderInContext: &*context];
            }
            let pixels = CGBitmapContextGetData(Some(&context)).cast::<u8>();
            [5, 20, 40, 70, 90].map(|x| unsafe { *pixels.add(400 * 50 + 4 * x + 3) })
        };
        let hole = |alpha, left, width| ContainerHole {
            alpha,
            frame: [0., 0., 100., 100.],
            clip: [left, 0., width, 100.],
            radii: [0.; 4],
            triangle: None,
        };
        let opaque = hole(1., 0., 10.);
        for alpha in [0.01, 0.5, 0.99, 1., 0.5, 0.01] {
            let samples = sample(&[opaque, hole(alpha, 0., 60.), hole(0.25, 30., 50.)]);
            let kept = 1. - alpha;
            for (value, expected) in samples.into_iter().zip([0., kept, kept * 0.75, 0.75, 1.]) {
                assert!(
                    (f32::from(value) - expected * 255.).abs() <= 2.,
                    "{alpha}: {samples:?}"
                );
            }
        }
        assert_eq!(sample(&[opaque]), [0, 255, 255, 255, 255]);
        assert_eq!(sample(&[]), [255; 5]);
    }

    #[test]
    fn mask_subtracts_overlapping_duplicate_clipped_triangle_holes_and_keeps_rounded_clip() {
        let contains = |path: &CGPath, x: f64, y: f64| unsafe {
            CGPath::contains_point(Some(path), ptr::null(), NSPoint::new(x, y), false)
        };
        let overlap = build_container_mask_path(
            [100., 100.],
            &[],
            &[
                ContainerHole {
                    alpha: 1.,
                    frame: [0., 0., 60., 60.],
                    clip: [0., 0., 60., 60.],
                    radii: [0.; 4],
                    triangle: None,
                },
                ContainerHole {
                    alpha: 1.,
                    frame: [30., 30., 60., 60.],
                    clip: [30., 30., 60., 60.],
                    radii: [0.; 4],
                    triangle: None,
                },
                ContainerHole {
                    alpha: 1.,
                    frame: [30., 30., 60., 60.],
                    clip: [30., 30., 60., 60.],
                    radii: [0.; 4],
                    triangle: None,
                },
            ],
        );
        assert!(!contains(&overlap, 31., 31.));
        assert!(!contains(&overlap, 10., 10.));
        assert!(!contains(&overlap, 80., 80.));
        assert!(contains(&overlap, 10., 90.));

        let clipped_round = build_container_mask_path(
            [100., 100.],
            &[ContainerClip {
                frame: [0., 0., 100., 100.],
                radii: [40., 40., 40., 40.],
            }],
            &[],
        );
        assert!(!contains(&clipped_round, 2., 2.));
        assert!(contains(&clipped_round, 50., 50.));

        let clipped_hole_only = build_container_mask_path(
            [100., 100.],
            &[],
            &[ContainerHole {
                alpha: 1.,
                frame: [0., 0., 100., 100.],
                clip: [1., 0., 99., 100.],
                radii: [40., 40., 40., 40.],
                triangle: None,
            }],
        );
        assert!(contains(&clipped_hole_only, 2., 2.));
        assert!(!contains(&clipped_hole_only, 50., 50.));

        let tri_mask = build_container_mask_path(
            [100., 100.],
            &[],
            &[ContainerHole {
                alpha: 1.,
                frame: [0., 0., 100., 100.],
                clip: [0., 0., 100., 100.],
                radii: [0.; 4],
                triangle: Some([[0., 0.], [100., 0.], [50., 100.]]),
            }],
        );
        assert!(!contains(&tri_mask, 50., 20.));
        assert!(contains(&tri_mask, 5., 90.));
    }
}
