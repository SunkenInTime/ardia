use std::{cell::RefCell, mem, rc::Rc};

use super::glass_holes::{clip_hole, rect_covered_by_clipped_triangle, rect_fully_covered};
use super::underlay::{GlassShape, fold_underlay};
use super::{
    Bounds, ContentMask, Corners, DrawOrder, HitboxId, LiquidGlassRegion, NativeViewId,
    PaintNativeView, PaintOperation, Point, Primitive, PrimitiveBatch, ScaledPixels, Scene,
    VisualEffectRegion, point, size,
};
use crate::{LiquidGlassStyle, Rgba, SceneSnapshot};

const MAX_SLIDING_PIXELS: f32 = 8. * 1024. * 1024.;

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct GlassClip {
    pub bounds: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct GlassHole {
    pub alpha: f32,
    pub bounds: Bounds<ScaledPixels>,
    pub clip: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub triangle: Option<[[f32; 2]; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct ScrollBlur {
    pub bounds: Bounds<ScaledPixels>,
    pub top: ScaledPixels,
    pub bottom: ScaledPixels,
    pub radius: ScaledPixels,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct NativeGlassSurface {
    pub id: u64,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: Bounds<ScaledPixels>,
    pub corner_radius: ScaledPixels,
    pub style: LiquidGlassStyle,
    pub tint: Option<Rgba>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct LayerSlide {
    pub key: u64,
    pub clip: Bounds<ScaledPixels>,
    pub page: Bounds<ScaledPixels>,
    pub offset: ScaledPixels,
    pub glass: Option<u64>,
    pub layered: bool,
}

impl LayerSlide {
    pub(crate) fn texture(&self) -> Bounds<ScaledPixels> {
        let origin = point(ScaledPixels(0.), self.page.origin.y);
        Bounds::new(origin, self.page.size)
    }

    fn on_screen(&self) -> Bounds<ScaledPixels> {
        let end = self.clip.bottom_right().map(|edge| edge.round());
        Bounds::from_corners(self.clip.origin.map(|edge| edge.round()), end)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GroupStyle {
    pub alpha: f32,
    pub blur: Option<ScrollBlur>,
    pub surface: Option<NativeGlassSurface>,
    pub slide: Option<LayerSlide>,
}

impl SceneSnapshot {
    pub(crate) fn glass_rows(
        &self,
        rest: Point<ScaledPixels>,
        clip: Bounds<ScaledPixels>,
    ) -> Bounds<ScaledPixels> {
        let glass = self.paint_operations.iter().filter_map(|operation| {
            let PaintOperation::LiquidGlass(region) = operation else {
                return None;
            };
            let shown = region.visible_bounds();
            let origin = point(clip.origin.x, shown.origin.y + rest.y);
            Some(Bounds::new(
                origin,
                size(clip.size.width, shown.size.height),
            ))
        });
        let rows = glass.filter(|row| !row.is_empty());
        rows.reduce(|rows, row| rows.join(&row)).unwrap_or_default()
    }

    pub(crate) fn slide(
        &self,
        key: u64,
        rest: Point<ScaledPixels>,
        clip: Bounds<ScaledPixels>,
        offset: ScaledPixels,
    ) -> Option<LayerSlide> {
        let mut painted = Bounds::default();
        let mut glass = None;
        for operation in &self.paint_operations {
            match operation {
                PaintOperation::LiquidGlass(region)
                    if region.triangle.is_none()
                        && region.group_id.is_some()
                        && glass.is_none_or(|id| region.group_id == Some(id)) =>
                {
                    glass = region.group_id;
                }
                PaintOperation::Primitive(Primitive::NativeView(_)) => return None,
                PaintOperation::Primitive(primitive) => {
                    let mut shown = primitive.clipped_bounds();
                    if let Primitive::MonochromeSprite(sprite) = primitive
                        && self.animations.get(sprite.animation.0 as usize).is_some()
                    {
                        shown = shown.dilate(shown.size.width.max(shown.size.height));
                    }
                    painted = shown.join(&painted);
                }
                PaintOperation::StartGroup(style) if style.surface.is_none() => {}
                PaintOperation::StartLayer(_)
                | PaintOperation::EndLayer
                | PaintOperation::EndGroup => {}
                _ => return None,
            }
        }
        let left = (painted.left() + rest.x).0.floor();
        let width = (painted.right() + rest.x).0.ceil() - left;
        let page = Bounds {
            origin: point(ScaledPixels(left), clip.origin.y),
            size: size(ScaledPixels(width), clip.size.height),
        };
        Some(LayerSlide {
            key,
            clip,
            page,
            offset,
            glass,
            layered: false,
        })
    }
}

#[derive(Clone)]
#[allow(missing_docs)]
pub struct PaintGroup {
    pub order: DrawOrder,
    pub(super) operation: usize,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub alpha: f32,
    pub scroll_blur: Option<ScrollBlur>,
    pub surface: Option<NativeGlassSurface>,
    pub slide: Option<LayerSlide>,
    pub(crate) upper_key: Option<u64>,
    pub surface_glass: Rc<[LiquidGlassRegion]>,
    pub(crate) rounded_clips: Rc<[GlassClip]>,
    pub(super) surface_holes: Rc<[GlassHole]>,
    pub(super) surface_occluded: bool,
    pub content: Rc<RefCell<Scene>>,
    pub(super) natives: Rc<[GroupNative]>,
    pub(super) holes: Rc<[(usize, Bounds<ScaledPixels>)]>,
    pub(super) backings: Rc<[LiftedGlassBacking]>,
}

pub(super) type LiftedNatives = (
    Rc<[GroupNative]>,
    Rc<[(usize, Bounds<ScaledPixels>)]>,
    Rc<[LiftedGlassBacking]>,
);

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct LiftedGlassBacking {
    pub id: u64,
    pub color: Rgba,
    pub under: Bounds<ScaledPixels>,
}

fn backed_alpha(alpha: f32, group_alpha: f32) -> f32 {
    let unit = |value: f32| {
        if value.is_nan() {
            1.
        } else {
            value.clamp(0., 1.)
        }
    };
    let shown = unit(alpha) * unit(group_alpha);
    let group_kept = 1. - unit(group_alpha);
    if shown + group_kept <= 0. {
        0.
    } else {
        (shown / (shown + group_kept)).clamp(0., 1.)
    }
}

#[derive(Debug)]
#[allow(missing_docs)]
pub enum SceneBatch {
    Primitives(PrimitiveBatch),
    Group(usize),
}

pub(super) struct OpenGroup {
    style: GroupStyle,
    pub(super) scene: Scene,
}

impl OpenGroup {
    pub(super) fn slides(&self) -> bool {
        self.style.slide.is_some()
    }
}

#[derive(Clone)]
pub(super) enum GroupNative {
    Glass(LiquidGlassRegion),
    Effect(VisualEffectRegion),
    View(PaintNativeView),
}

impl GroupNative {
    fn order(&self) -> DrawOrder {
        match self {
            GroupNative::Glass(region) => region.order,
            GroupNative::Effect(region) => region.order,
            GroupNative::View(view) => view.order,
        }
    }

    fn faded(self, alpha: f32) -> Self {
        match self {
            GroupNative::Glass(region) => GroupNative::Glass(LiquidGlassRegion {
                alpha: region.alpha * alpha,
                ..region
            }),
            GroupNative::Effect(region) => GroupNative::Effect(VisualEffectRegion {
                alpha: region.alpha * alpha,
                ..region
            }),
            GroupNative::View(view) => GroupNative::View(PaintNativeView {
                opacity: view.opacity * alpha,
                ..view
            }),
        }
    }

    fn alpha(&self) -> f32 {
        match self {
            GroupNative::Glass(region) => region.alpha,
            GroupNative::Effect(region) => region.alpha,
            GroupNative::View(view) => view.opacity,
        }
    }

    pub(super) fn visible_bounds(&self) -> Bounds<ScaledPixels> {
        match self {
            GroupNative::Glass(region) => region.visible_bounds(),
            GroupNative::Effect(region) => region.visible_bounds(),
            GroupNative::View(view) => view.bounds.intersect(&view.content_mask.bounds),
        }
    }
}

#[allow(missing_docs)]
impl Scene {
    pub fn push_group(&mut self, alpha: f32) {
        self.push_styled_group(GroupStyle {
            alpha,
            blur: None,
            surface: None,
            slide: None,
        });
    }

    pub fn push_glass_surface(&mut self, surface: NativeGlassSurface, alpha: f32) {
        self.push_styled_group(GroupStyle {
            alpha,
            blur: None,
            surface: Some(surface),
            slide: None,
        });
    }

    #[allow(missing_docs)]
    pub fn push_scroll_blur(&mut self, blur: ScrollBlur) {
        self.push_styled_group(GroupStyle {
            alpha: 1.,
            blur: Some(blur),
            surface: None,
            slide: None,
        });
    }

    pub(crate) fn place_slides(&mut self, place: &mut dyn FnMut(&mut LayerSlide)) {
        for operation in &mut self.paint_operations {
            if let PaintOperation::StartGroup(style) = operation {
                style.slide.iter_mut().for_each(&mut *place);
            }
        }
        for group in &mut self.groups {
            if let Some(slide) = &mut group.slide {
                let before = slide.offset;
                place(slide);
                if !slide.layered {
                    let by = slide.offset - before;
                    shift_glass(&mut self.liquid_glass_regions, slide.glass, by);
                }
            }
            if group.upper_key.is_some() {
                group.content.borrow_mut().place_slides(place);
            }
        }
    }

    pub(crate) fn try_push_sliding_layer(&mut self, slide: LayerSlide) -> bool {
        let empty = slide.on_screen().is_empty() || slide.page.is_empty();
        let nested = !self.layer_stack.is_empty() || self.fast_rounded_clip.is_active();
        if empty || nested || self.effects_active() {
            return false;
        }
        self.push_styled_group(GroupStyle {
            alpha: 1.,
            blur: None,
            surface: None,
            slide: Some(slide),
        });
        true
    }

    pub(super) fn choose_sliding_layers(&mut self) {
        if self.groups.iter().all(|group| group.slide.is_none()) {
            return;
        }
        let taken = |key: u64| {
            let slides = self.groups.iter().filter_map(|group| group.slide);
            let mut surfaces = self.groups.iter().filter_map(|group| group.surface);
            slides.filter(|slide| slide.key == key).count() > 1
                || surfaces.any(|surface| surface.id == key)
                || self
                    .visual_effect_regions
                    .iter()
                    .any(|region| region.id == key)
        };
        let (mut open_layers, mut nested) = (0usize, Vec::new());
        for operation in &self.paint_operations {
            match operation {
                PaintOperation::StartLayer(_) => open_layers += 1,
                PaintOperation::EndLayer => open_layers = open_layers.saturating_sub(1),
                PaintOperation::StartGroup(style) if open_layers > 0 => {
                    nested.extend(style.slide.map(|slide| slide.key));
                }
                _ => {}
            }
        }
        let (mut layered, mut inline) = (Vec::new(), Vec::<Bounds<ScaledPixels>>::new());
        let (mut spent, mut inside) = (0., false);
        for operation in self.paint_operations.iter().rev() {
            let shown = match operation {
                PaintOperation::StartGroup(style) if style.slide.is_some() => {
                    inside = false;
                    continue;
                }
                _ if inside => continue,
                PaintOperation::Primitive(Primitive::Group(PaintGroup {
                    slide: Some(slide),
                    ..
                })) => {
                    inside = true;
                    let pixels = slide.page.size.width.0 * slide.page.size.height.0;
                    if spent + pixels <= MAX_SLIDING_PIXELS
                        && !taken(slide.key)
                        && !nested.contains(&slide.key)
                        && !inline.iter().any(|over| over.intersects(&slide.clip))
                    {
                        spent += pixels;
                        layered.push(slide.key);
                        continue;
                    }
                    slide.clip
                }
                PaintOperation::Primitive(primitive) => primitive.clipped_bounds(),
                PaintOperation::LiquidGlass(region) => region.visible_bounds(),
                PaintOperation::VisualEffect(region) => region.visible_bounds(),
                _ => continue,
            };
            inline.push(shown);
        }
        for group in &mut self.groups {
            if let Some(slide) = &mut group.slide {
                slide.layered = layered.contains(&slide.key);
                if !slide.layered {
                    shift_glass(&mut self.liquid_glass_regions, slide.glass, slide.offset);
                }
            }
        }
    }

    pub(crate) fn push_styled_group(&mut self, style: GroupStyle) {
        self.glass_surface_paints += usize::from(style.surface.is_some());
        self.paint_operations
            .push(PaintOperation::StartGroup(style));
        self.open_groups.push(OpenGroup {
            style,
            scene: Scene::default(),
        });
    }

    #[cold]
    #[inline(never)]
    pub fn pop_group(&mut self) {
        let Some(OpenGroup {
            style:
                GroupStyle {
                    alpha,
                    blur,
                    surface,
                    slide,
                },
            mut scene,
        }) = self.open_groups.pop()
        else {
            return;
        };
        self.paint_operations.push(PaintOperation::EndGroup);
        let surface_glass: Rc<[LiquidGlassRegion]> = if surface.is_some() {
            mem::take(&mut scene.liquid_glass_regions).into()
        } else {
            Rc::from([])
        };
        let backings = if surface.is_none() && self.open_groups.is_empty() && alpha > 0. {
            scene
                .liquid_glass_regions
                .iter()
                .filter_map(|region| scene.lifted_backing_of(region))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut natives = mem::take(&mut scene.liquid_glass_regions)
            .into_iter()
            .map(GroupNative::Glass)
            .chain(
                mem::take(&mut scene.visual_effect_regions)
                    .into_iter()
                    .map(GroupNative::Effect),
            )
            .chain(
                scene
                    .attached_native_views()
                    .copied()
                    .map(GroupNative::View),
            )
            .collect::<Vec<_>>();
        if let Some(slide) = slide {
            for native in &mut natives {
                if let GroupNative::Glass(region) = native {
                    region.bounds.origin.x += slide.page.origin.x;
                    region.content_mask.origin.x = slide.clip.origin.x;
                    region.content_mask.size.width = slide.clip.size.width;
                }
            }
        }
        scene.adopted_native_views.clear();
        super::sort_small_by_order(&mut natives, GroupNative::order);
        scene.finish();
        let lifted = scene
            .groups
            .extract_if(.., |group| {
                group.surface.is_some() || group.upper_key.is_some()
            })
            .collect::<Vec<_>>();
        let insert_lifted = |parent: &mut Scene| {
            for mut group in lifted {
                group.alpha *= alpha;
                group.upper_key = None;
                parent.try_insert_primitive(Primitive::Group(group));
            }
        };
        let bounds = natives
            .iter()
            .map(GroupNative::visible_bounds)
            .chain(scene.painted_bounds())
            .filter(|bounds| !bounds.is_empty())
            .reduce(|joined, bounds| joined.join(&bounds));
        let bounds = match surface {
            Some(surface) if !surface.bounds.is_empty() => Some(surface.bounds),
            _ => slide.map(|slide| slide.on_screen()).or(bounds),
        };
        let Some(bounds) = bounds else {
            insert_lifted(self);
            return;
        };
        let natives = natives
            .into_iter()
            .map(|native| match native {
                GroupNative::Glass(region)
                    if backings.iter().any(|backing| backing.id == region.id) =>
                {
                    GroupNative::Glass(LiquidGlassRegion {
                        alpha: backed_alpha(region.alpha, alpha),
                        ..region
                    })
                }
                native => native.faded(alpha),
            })
            .filter(|native| matches!(native, GroupNative::View(_)) || native.alpha() > 0.)
            .collect::<Vec<_>>();
        let holes = natives
            .iter()
            .enumerate()
            .filter(|_| slide.is_none())
            .flat_map(|(index, native)| {
                scene
                    .holes_above(native.order(), native.visible_bounds())
                    .into_iter()
                    .map(move |hole| (index, hole))
            })
            .collect::<Vec<_>>();
        let content_mask = match surface {
            Some(surface) => ContentMask {
                bounds: surface.content_mask,
            },
            None => ContentMask { bounds },
        };
        self.try_insert_primitive(Primitive::Group(PaintGroup {
            order: 0,
            operation: self.paint_operations.len(),
            bounds,
            content_mask,
            alpha,
            scroll_blur: blur,
            surface,
            slide,
            upper_key: None,
            surface_glass,
            rounded_clips: Rc::from([]),
            surface_holes: Rc::from([]),
            surface_occluded: false,
            content: Rc::new(RefCell::new(scene)),
            natives: natives.into(),
            holes: holes.into(),
            backings: backings.into(),
        }));
        insert_lifted(self);
    }

    pub(crate) fn allows_glass_surface(&self) -> bool {
        self.open_groups
            .iter()
            .all(|open| open.style.surface.is_none() && open.style.blur.is_none())
    }

    pub(crate) fn glass_surface_count(&self) -> usize {
        self.glass_surface_paints
    }

    pub fn holds_groups(&self) -> bool {
        !self.groups.is_empty()
            || self.layers.frames.iter().any(|frame| {
                frame.content.operations().any(|operation| {
                    matches!(operation, PaintOperation::Primitive(Primitive::Group(_)))
                })
            })
    }

    pub fn is_painting_group(&self) -> bool {
        !self.open_groups.is_empty()
    }

    pub fn liquid_glass_count(&self) -> usize {
        self.liquid_glass_regions.len()
            + self
                .open_groups
                .iter()
                .map(|open| open.scene.liquid_glass_regions.len())
                .sum::<usize>()
    }

    pub fn visual_effect_count(&self) -> usize {
        self.visual_effect_regions.len()
            + self
                .open_groups
                .iter()
                .map(|open| open.scene.visual_effect_regions.len())
                .sum::<usize>()
    }

    pub fn has_native_views(&self) -> bool {
        !self.native_views.is_empty() || self.groups.iter().any(|group| !group.natives.is_empty())
    }

    pub(super) fn fallback_beneath_group(
        &self,
        alpha: f32,
        visible: Bounds<ScaledPixels>,
        fallback: Option<&Vec<Primitive>>,
    ) -> Option<Vec<Primitive>> {
        let fallback = fallback?;
        if alpha.is_nan() || alpha >= 1. {
            return None;
        }
        let placed = |scene: &Scene| {
            scene
                .underlay_steps(None, visible)
                .into_iter()
                .map(|(_, layer)| layer)
                .chain(scene.queued_underlay_steps(visible))
                .collect::<Vec<_>>()
        };
        let steps = placed(self)
            .into_iter()
            .chain(self.open_groups.iter().flat_map(|open| placed(&open.scene)));
        fold_underlay(Some(0.), steps)
            .is_none()
            .then(|| fallback.clone())
    }

    fn lifted_backing_of(&self, region: &LiquidGlassRegion) -> Option<LiftedGlassBacking> {
        if self.lifted_glass.contains(&region.id) {
            return None;
        }
        let (color, under) = self.uniform_paint_beneath(region.order, region)?;
        Some(LiftedGlassBacking {
            id: region.id,
            color,
            under,
        })
    }

    pub fn lifted_glass_backing(&self, id: u64) -> Option<&LiftedGlassBacking> {
        self.lifted_glass_backings
            .iter()
            .find(|backing| backing.id == id)
    }

    pub fn glass_backing(
        &self,
        region: &LiquidGlassRegion,
    ) -> Option<(Rgba, Bounds<ScaledPixels>)> {
        match self.lifted_glass_backing(region.id) {
            Some(lifted) => Some((lifted.color, lifted.under)),
            None => self.paint_beneath(region.order, region.visible_bounds()),
        }
    }

    pub(super) fn backs_glass_in_open_group(&self, region: &LiquidGlassRegion) -> bool {
        let visible = region.visible_bounds();
        match &*self.open_groups {
            [only] => {
                only.scene.rests_glass_on_its_own_material(region)
                    || only.scene.queued_underlay_steps(visible).is_empty()
                        && only
                            .scene
                            .uniform_paint_beneath(DrawOrder::MAX, region)
                            .is_some()
            }
            _ => false,
        }
    }

    pub(super) fn frost_over_group_paint(
        &self,
        glass: &GlassShape,
        fallback: Option<&Vec<Primitive>>,
    ) -> Option<Vec<Primitive>> {
        let fallback = fallback?;
        let fading = self.open_groups.iter().any(|open| open.style.alpha < 1.);
        (fading
            && self
                .open_groups
                .iter()
                .any(|open| open.scene.shows_paint_on(glass)))
        .then(|| fallback.clone())
    }

    pub(super) fn insert_native_into_group(
        &mut self,
        fallback: Option<Vec<Primitive>>,
        insert: impl FnOnce(&mut Scene),
    ) {
        let Some(open) = self.open_groups.last_mut() else {
            return;
        };
        match fallback {
            Some(primitives) => {
                for primitive in primitives {
                    open.scene.try_insert_primitive(primitive);
                }
            }
            None => insert(&mut open.scene),
        }
    }

    pub fn batches_with_groups(&self) -> impl Iterator<Item = SceneBatch> + '_ {
        let mut batches = self.batch_iterator();
        if !self.groups.is_empty() {
            batches.groups_iter = Some(self.groups.iter().peekable());
        }
        std::iter::from_fn(move || batches.next_batch())
    }

    pub fn painted_bounds(&self) -> Option<Bounds<ScaledPixels>> {
        let clipped = |bounds: Bounds<ScaledPixels>, mask: &ContentMask<ScaledPixels>| {
            bounds.intersect(&mask.bounds)
        };
        let animated = self
            .animations
            .iter()
            .filter_map(|animation| self.monochrome_sprites.get(animation.sprite_index))
            .map(|sprite| sprite.content_mask.bounds);
        let all = self
            .shadows
            .iter()
            .map(|shadow| clipped(shadow.bounds, &shadow.content_mask))
            .chain(
                self.quads
                    .iter()
                    .map(|quad| clipped(quad.bounds, &quad.content_mask)),
            )
            .chain(
                self.paths
                    .iter()
                    .map(|path| clipped(path.bounds, &path.paint.content_mask)),
            )
            .chain(
                self.underlines
                    .iter()
                    .map(|underline| clipped(underline.bounds, &underline.content_mask)),
            )
            .chain(self.monochrome_sprites.iter().map(|sprite| {
                clipped(
                    sprite.transformation.transform_bounds(sprite.bounds),
                    &sprite.content_mask,
                )
            }))
            .chain(animated)
            .chain(self.subpixel_sprites.iter().map(|sprite| {
                clipped(
                    sprite.transformation.transform_bounds(sprite.bounds),
                    &sprite.content_mask,
                )
            }))
            .chain(
                self.polychrome_sprites
                    .iter()
                    .map(|sprite| clipped(sprite.bounds, &sprite.content_mask)),
            )
            .chain(
                self.surfaces
                    .iter()
                    .map(|surface| clipped(surface.bounds, &surface.content_mask)),
            )
            .chain(
                self.native_views
                    .iter()
                    .map(|view| clipped(view.bounds, &view.content_mask)),
            )
            .chain(self.groups.iter().map(|group| group.bounds));
        all.filter(|bounds| !bounds.is_empty())
            .reduce(|joined, bounds| joined.join(&bounds))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn flatten_groups(&self) -> Scene {
        let mut flat = Scene {
            shadows: self.shadows.clone(),
            quads: self.quads.clone(),
            paths: self.paths.clone(),
            underlines: self.underlines.clone(),
            monochrome_sprites: self.monochrome_sprites.clone(),
            subpixel_sprites: self.subpixel_sprites.clone(),
            polychrome_sprites: self.polychrome_sprites.clone(),
            surfaces: self.surfaces.clone(),
            native_views: self.native_views.clone(),
            liquid_glass_regions: self.liquid_glass_regions.clone(),
            visual_effect_regions: self.visual_effect_regions.clone(),
            adopted_native_views: self.adopted_native_views.clone(),
            native_holes: self.native_holes.clone(),
            lifted_glass_backings: self.lifted_glass_backings.clone(),
            attached_in_order: self.attached_in_order.clone(),
            ..Scene::default()
        };
        for group in self.groups.iter().filter(|group| group.alpha > 0.) {
            let content = group.content.borrow().flatten_groups();
            let lifted_order = |content_order: DrawOrder| {
                group.natives.iter().find_map(|native| match native {
                    GroupNative::Glass(region) if region.order == content_order => self
                        .liquid_glass_regions
                        .iter()
                        .find(|placed| placed.id == region.id)
                        .map(|placed| placed.order),
                    GroupNative::Effect(region) if region.order == content_order => self
                        .visual_effect_regions
                        .iter()
                        .find(|placed| placed.id == region.id)
                        .map(|placed| placed.order),
                    _ => None,
                })
            };
            let primitives = content
                .shadows
                .iter()
                .copied()
                .map(Primitive::from)
                .chain(content.quads.iter().copied().map(Primitive::from))
                .chain(content.paths.iter().cloned().map(Primitive::from))
                .chain(content.underlines.iter().copied().map(Primitive::from))
                .chain(
                    content
                        .monochrome_sprites
                        .iter()
                        .copied()
                        .map(Primitive::from),
                )
                .chain(
                    content
                        .subpixel_sprites
                        .iter()
                        .copied()
                        .map(Primitive::from),
                )
                .chain(
                    content
                        .polychrome_sprites
                        .iter()
                        .copied()
                        .map(Primitive::from),
                )
                .chain(content.surfaces.iter().cloned().map(Primitive::from));
            for primitive in primitives {
                if let Some(faded) = primitive.with_alpha(group.alpha) {
                    flat.push_primitive(faded, group.order);
                }
            }
            for view in content
                .native_views
                .iter()
                .filter(|view| view.id == NativeViewId::LIQUID_GLASS)
            {
                let order = lifted_order(view.order).unwrap_or(group.order);
                flat.native_views.push(PaintNativeView {
                    order,
                    opacity: view.opacity * group.alpha,
                    ..*view
                });
            }
        }
        const ROUNDED_CLIP_TEXTURE_BASE: u32 = 0xF100_0000;
        const ROUNDED_CLIP_KEY_BASE: u32 = 0x0100_0000;
        const ROUNDED_CLIP_GEOMETRY_KEY: crate::LayerKey = crate::LayerKey(u32::MAX);
        let clip_orders: Vec<(u32, DrawOrder)> = flat
            .polychrome_sprites
            .iter()
            .filter(|sprite| sprite.tile.texture_id.index >= ROUNDED_CLIP_TEXTURE_BASE)
            .map(|sprite| {
                (
                    ROUNDED_CLIP_KEY_BASE
                        + (sprite.tile.texture_id.index - ROUNDED_CLIP_TEXTURE_BASE),
                    sprite.order,
                )
            })
            .collect();
        flat.polychrome_sprites
            .retain(|sprite| sprite.tile.texture_id.index < ROUNDED_CLIP_TEXTURE_BASE);
        let flattened_clips: Vec<(DrawOrder, Scene)> = self
            .layers
            .frames
            .iter()
            .filter(|frame| frame.tile_size == 0 && frame.key != ROUNDED_CLIP_GEOMETRY_KEY)
            .filter_map(|frame| {
                let scene = frame.content.scene()?;
                let order = clip_orders
                    .iter()
                    .find(|(key, _)| *key == frame.key.0)
                    .map_or(0, |(_, order)| *order);
                Some((order, scene.flatten_groups()))
            })
            .collect();
        if !flattened_clips.is_empty() {
            let mut keys: Vec<(DrawOrder, u32)> = Vec::new();
            keys.extend(flat.shadows.iter().map(|p| (p.order, 0)));
            keys.extend(flat.quads.iter().map(|p| (p.order, 0)));
            keys.extend(flat.paths.iter().map(|p| (p.order, 0)));
            keys.extend(flat.underlines.iter().map(|p| (p.order, 0)));
            keys.extend(flat.monochrome_sprites.iter().map(|p| (p.order, 0)));
            keys.extend(flat.subpixel_sprites.iter().map(|p| (p.order, 0)));
            keys.extend(flat.polychrome_sprites.iter().map(|p| (p.order, 0)));
            keys.extend(flat.surfaces.iter().map(|p| (p.order, 0)));
            keys.extend(flat.native_views.iter().map(|p| (p.order, 0)));
            keys.extend(flat.liquid_glass_regions.iter().map(|p| (p.order, 0)));
            keys.extend(flat.visual_effect_regions.iter().map(|p| (p.order, 0)));
            for (carrier_order, content) in &flattened_clips {
                keys.extend(
                    content
                        .shadows
                        .iter()
                        .map(|p| (*carrier_order, p.order.saturating_add(1)))
                        .chain(
                            content
                                .quads
                                .iter()
                                .map(|p| (*carrier_order, p.order.saturating_add(1))),
                        )
                        .chain(
                            content
                                .paths
                                .iter()
                                .map(|p| (*carrier_order, p.order.saturating_add(1))),
                        )
                        .chain(
                            content
                                .underlines
                                .iter()
                                .map(|p| (*carrier_order, p.order.saturating_add(1))),
                        )
                        .chain(
                            content
                                .monochrome_sprites
                                .iter()
                                .map(|p| (*carrier_order, p.order.saturating_add(1))),
                        )
                        .chain(
                            content
                                .subpixel_sprites
                                .iter()
                                .map(|p| (*carrier_order, p.order.saturating_add(1))),
                        )
                        .chain(
                            content
                                .polychrome_sprites
                                .iter()
                                .map(|p| (*carrier_order, p.order.saturating_add(1))),
                        )
                        .chain(
                            content
                                .surfaces
                                .iter()
                                .map(|p| (*carrier_order, p.order.saturating_add(1))),
                        ),
                );
            }
            keys.sort_unstable();
            keys.dedup();
            let rank = |primary: DrawOrder, secondary: u32| -> DrawOrder {
                keys.binary_search(&(primary, secondary))
                    .expect("registered order key") as DrawOrder
            };
            for p in &mut flat.shadows {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.quads {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.paths {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.underlines {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.monochrome_sprites {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.subpixel_sprites {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.polychrome_sprites {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.surfaces {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.native_views {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.liquid_glass_regions {
                p.order = rank(p.order, 0);
            }
            for p in &mut flat.visual_effect_regions {
                p.order = rank(p.order, 0);
            }
            for (carrier_order, content) in flattened_clips {
                let primitives = content
                    .shadows
                    .iter()
                    .copied()
                    .map(|p| (p.order, Primitive::from(p)))
                    .chain(
                        content
                            .quads
                            .iter()
                            .copied()
                            .map(|p| (p.order, Primitive::from(p))),
                    )
                    .chain(
                        content
                            .paths
                            .iter()
                            .cloned()
                            .map(|p| (p.order, Primitive::from(p))),
                    )
                    .chain(
                        content
                            .underlines
                            .iter()
                            .copied()
                            .map(|p| (p.order, Primitive::from(p))),
                    )
                    .chain(
                        content
                            .monochrome_sprites
                            .iter()
                            .copied()
                            .map(|p| (p.order, Primitive::from(p))),
                    )
                    .chain(
                        content
                            .subpixel_sprites
                            .iter()
                            .copied()
                            .map(|p| (p.order, Primitive::from(p))),
                    )
                    .chain(
                        content
                            .polychrome_sprites
                            .iter()
                            .copied()
                            .map(|p| (p.order, Primitive::from(p))),
                    )
                    .chain(
                        content
                            .surfaces
                            .iter()
                            .cloned()
                            .map(|p| (p.order, Primitive::from(p))),
                    );
                for (child_order, primitive) in primitives {
                    flat.push_primitive(
                        primitive,
                        rank(carrier_order, child_order.saturating_add(1)),
                    );
                }
            }
        }
        flat.finish();
        flat.copy_platform_state_from(self);
        flat
    }

    pub(super) fn group_natives_of(primitive: &Primitive) -> Option<LiftedNatives> {
        match primitive {
            Primitive::Group(group) if group.surface.is_some() || !group.natives.is_empty() => {
                Some((
                    group.natives.clone(),
                    group.holes.clone(),
                    group.backings.clone(),
                ))
            }
            _ => None,
        }
    }

    fn holes_above(
        &self,
        order: DrawOrder,
        visible: Bounds<ScaledPixels>,
    ) -> Vec<Bounds<ScaledPixels>> {
        let carried = self
            .native_holes
            .iter()
            .filter(|(at, _)| *at == order)
            .map(|(_, hole)| *hole);
        let covering = self
            .quads
            .iter()
            .filter(|quad| quad.order > order && fills_opaquely(&quad.background))
            .flat_map(opaque_bands);
        carried
            .chain(covering)
            .map(|hole| hole.intersect(&visible))
            .filter(|hole| !hole.is_empty())
            .collect()
    }

    pub(super) fn place_group_natives(&mut self, (natives, holes, backings): &LiftedNatives) {
        self.lifted_glass_backings.extend(backings.iter().copied());
        for (index, native) in natives.iter().enumerate() {
            let order = crate::fast::beyond_window::bands::order(
                self,
                native.visible_bounds(),
                self.paint_operations.len(),
            );
            self.native_holes.extend(
                holes
                    .iter()
                    .filter(|(at, _)| *at == index)
                    .map(|(_, hole)| (order, *hole)),
            );
            match native.clone() {
                GroupNative::Glass(region) => {
                    self.lifted_glass.push(region.id);
                    self.liquid_glass_regions
                        .push(LiquidGlassRegion { order, ..region })
                }
                GroupNative::Effect(region) => self
                    .visual_effect_regions
                    .push(VisualEffectRegion { order, ..region }),
                GroupNative::View(view) => self
                    .adopted_native_views
                    .push(PaintNativeView { order, ..view }),
            }
        }
    }

    pub(super) fn drop_unkept_group_views(&self, kept: &[(NativeViewId, HitboxId)]) {
        for group in &self.groups {
            let mut content = group.content.borrow_mut();
            content.native_views.retain(|view| {
                view.id == NativeViewId::LIQUID_GLASS || kept.contains(&(view.id, view.hitbox_id))
            });
            content.drop_unkept_group_views(kept);
        }
    }

    pub(super) fn order_attached_native_views(&mut self) {
        self.attached_in_order.clear();
        if self.adopted_native_views.is_empty() {
            return;
        }
        let mut attached = self
            .native_views
            .iter()
            .filter(|native_view| native_view.id != NativeViewId::LIQUID_GLASS)
            .chain(self.adopted_native_views.iter())
            .copied()
            .collect::<Vec<_>>();
        super::sort_small_by_order(&mut attached, |native_view| native_view.order);
        self.attached_in_order = attached;
    }
}

#[derive(Clone, Debug, PartialEq)]
#[allow(missing_docs)]
pub struct CompositedGroup {
    pub index: usize,
    pub key: u64,
    pub bounds: Bounds<ScaledPixels>,
    pub alpha: f32,
    pub effects: Vec<u64>,
    pub glass: Option<NativeGlassSurface>,
    pub glass_children: Vec<LiquidGlassRegion>,
    pub rounded_clips: Vec<GlassClip>,
    pub holes: Vec<GlassHole>,
    pub slide: Option<LayerSlide>,
}

#[allow(missing_docs)]
impl CompositedGroup {
    pub fn alpha_within(&self, region: &VisualEffectRegion) -> f32 {
        if self.alpha > 0. {
            (region.alpha / self.alpha).clamp(0., 1.)
        } else {
            1.
        }
    }
}

#[allow(missing_docs)]
impl Scene {
    fn push_glass_piece(
        &mut self,
        mut primitive: Primitive,
        at: DrawOrder,
        bounds: Bounds<ScaledPixels>,
        animation: Option<super::SpriteAnimation>,
    ) {
        primitive.content_mask_mut().bounds = bounds;
        if let Primitive::Group(group) = &mut primitive {
            group.bounds = bounds;
        }
        if let Primitive::MonochromeSprite(sprite) = &mut primitive
            && let Some(mut animation) = animation
        {
            animation.sprite_index = self.monochrome_sprites.len();
            sprite.animation = super::SpriteAnimationId(self.animations.len() as u32);
            self.animations.push(animation);
        }
        self.push_primitive(primitive, at);
    }

    fn lift_primitive(
        &mut self,
        upper: &mut Scene,
        primitive: Primitive,
        at: DrawOrder,
        glass: Bounds<ScaledPixels>,
    ) -> Option<Bounds<ScaledPixels>> {
        if matches!(&primitive, Primitive::Group(group) if group.surface.is_some() || group.slide.is_some_and(|slide| slide.layered) || group.upper_key.is_some())
        {
            self.push_primitive(primitive, at);
            return None;
        }
        let animation = match &primitive {
            Primitive::MonochromeSprite(sprite) => self.animation_for(sprite.animation),
            _ => None,
        };
        let visible = if animation.is_some() {
            primitive.content_mask().bounds
        } else {
            primitive.clipped_bounds()
        };
        let overlap = visible.intersect(&glass);
        if overlap.is_empty() {
            self.push_primitive(primitive, at);
            return None;
        }
        if visible != overlap {
            for outside in super::underlay::outside(visible, glass) {
                self.push_glass_piece(primitive.clone(), at, outside, animation);
            }
        }
        if let Primitive::PolychromeSprite(sprite) = &primitive
            && sprite.tile.texture_id.index >= 0xF100_0000
        {
            let key = crate::LayerKey(0x0100_0000 + (sprite.tile.texture_id.index - 0xF100_0000));
            if !upper.layers.frames.iter().any(|frame| frame.key == key)
                && let Some(frame) = self.layers.frames.iter().find(|frame| frame.key == key)
            {
                upper.layers.frames.push(frame.clone());
            }
        }
        upper.push_glass_piece(primitive, at, overlap, animation);
        Some(overlap)
    }

    fn surface_occluders(
        &self,
        order: DrawOrder,
        bounds: Bounds<ScaledPixels>,
    ) -> (Vec<GlassHole>, bool) {
        let to_rect = |b: Bounds<ScaledPixels>| [b.left().0, b.top().0, b.right().0, b.bottom().0];
        let from_rect = |r: [f32; 4]| Bounds {
            origin: point(ScaledPixels(r[0]), ScaledPixels(r[1])),
            size: size(ScaledPixels(r[2] - r[0]), ScaledPixels(r[3] - r[1])),
        };
        let surface_rect = to_rect(bounds);
        let mut opaque = Vec::new();
        let mut holes = Vec::new();
        let mut occluded_by_triangle = false;
        let mut add = |mut hole: GlassHole| {
            if hole.alpha <= 0. || !hole.clip.intersects(&bounds) {
                return;
            }
            hole.alpha = hole.alpha.min(1.);
            if let Some(tri) = hole.triangle {
                if hole.alpha >= 1. {
                    let points = tri.map(|[ux, uy]| {
                        [
                            hole.bounds.origin.x.0 + hole.bounds.size.width.0 * ux,
                            hole.bounds.origin.y.0 + hole.bounds.size.height.0 * uy,
                        ]
                    });
                    occluded_by_triangle |=
                        rect_covered_by_clipped_triangle(surface_rect, to_rect(hole.clip), points);
                }
                hole.corner_radii = Corners::default();
            } else {
                let c = hole.corner_radii;
                let Some(rect) = clip_hole(
                    to_rect(hole.bounds),
                    to_rect(hole.clip),
                    [
                        c.top_left.0,
                        c.top_right.0,
                        c.bottom_right.0,
                        c.bottom_left.0,
                    ],
                ) else {
                    return;
                };
                if hole.alpha >= 1. {
                    opaque.push(rect);
                }
                hole.bounds = from_rect(rect.bounds);
                hole.clip = from_rect(rect.clip);
                hole.corner_radii = Corners {
                    top_left: ScaledPixels(rect.radii[0]),
                    top_right: ScaledPixels(rect.radii[1]),
                    bottom_right: ScaledPixels(rect.radii[2]),
                    bottom_left: ScaledPixels(rect.radii[3]),
                };
            }
            holes.push(hole);
        };
        for region in &self.liquid_glass_regions {
            if region.order > order {
                add(GlassHole {
                    alpha: region.alpha,
                    bounds: region.bounds,
                    clip: region.visible_bounds(),
                    corner_radii: Corners::all(region.corner_radius),
                    triangle: region.triangle,
                });
            }
        }
        for region in &self.visual_effect_regions {
            if region.order > order {
                add(GlassHole {
                    alpha: region.alpha,
                    bounds: region.bounds,
                    clip: region.visible_bounds(),
                    corner_radii: region.corner_radii,
                    triangle: region.triangle,
                });
            }
        }
        for view in self.attached_native_views() {
            if view.order > order {
                let clip = view.bounds.intersect(&view.content_mask.bounds);
                add(GlassHole {
                    alpha: view.opacity,
                    bounds: if view.round_visible_clip {
                        clip
                    } else {
                        view.bounds
                    },
                    clip,
                    corner_radii: view.hole_corner_radii,
                    triangle: None,
                });
            }
        }
        let occluded = occluded_by_triangle || rect_fully_covered(surface_rect, &opaque);
        (holes, occluded)
    }

    pub(super) fn lift_paint_over_glass(&mut self) {
        let mut occlusions = Vec::new();
        for (index, group) in self.groups.iter().enumerate() {
            let Some(_) = group.surface else {
                continue;
            };
            let bounds = group.bounds.intersect(&group.content_mask.bounds);
            if group.alpha <= 0. || bounds.is_empty() {
                continue;
            }
            let (holes, occluded) = self.surface_occluders(group.order, bounds);
            occlusions.push((index, holes, occluded));
        }
        for (index, holes, occluded) in occlusions {
            self.groups[index].surface_holes = holes.into();
            self.groups[index].surface_occluded = occluded;
        }
        let surfaces = self
            .groups
            .iter()
            .filter_map(|group| {
                let surface = group.surface?;
                let bounds = group.bounds.intersect(&group.content_mask.bounds);
                (group.alpha > 0. && !group.surface_occluded && !bounds.is_empty()).then_some((
                    group.order,
                    surface.id,
                    bounds,
                ))
            })
            .collect::<Vec<_>>();
        for (order, id, glass) in surfaces.into_iter().rev() {
            let mut upper = Scene::default();
            let mut bounds: Option<Bounds<ScaledPixels>> = None;
            macro_rules! lift {
                ($field:ident, $kind:ident) => {
                    let start = self.$field.partition_point(|item| item.order <= order);
                    for item in self.$field.split_off(start) {
                        let at = item.order;
                        if let Some(visible) =
                            self.lift_primitive(&mut upper, Primitive::$kind(item), at, glass)
                        {
                            bounds = Some(bounds.map_or(visible, |prior| prior.join(&visible)));
                        }
                    }
                };
            }
            lift!(shadows, Shadow);
            lift!(quads, Quad);
            lift!(paths, Path);
            lift!(underlines, Underline);
            lift!(monochrome_sprites, MonochromeSprite);
            lift!(subpixel_sprites, SubpixelSprite);
            lift!(polychrome_sprites, PolychromeSprite);
            lift!(surfaces, Surface);
            lift!(groups, Group);
            let Some(bounds) = bounds else { continue };
            let mut key = !id;
            while self.groups.iter().any(|group| {
                group.surface.is_some_and(|surface| surface.id == key)
                    || group.slide.is_some_and(|slide| slide.key == key)
                    || group.upper_key == Some(key)
            }) || self
                .visual_effect_regions
                .iter()
                .any(|region| region.id == key)
            {
                key = key.wrapping_add(1);
            }
            let index = self
                .groups
                .iter()
                .rposition(|group| group.surface.is_some_and(|surface| surface.id == id))
                .unwrap();
            let upper_clips = if upper.shadows.is_empty()
                && upper.quads.is_empty()
                && upper.paths.is_empty()
                && upper.underlines.is_empty()
                && upper.monochrome_sprites.is_empty()
                && upper.subpixel_sprites.is_empty()
                && upper.polychrome_sprites.is_empty()
                && upper.surfaces.is_empty()
                && !upper.groups.is_empty()
                && !upper.groups[0].rounded_clips.is_empty()
                && upper
                    .groups
                    .iter()
                    .all(|g| g.rounded_clips == upper.groups[0].rounded_clips)
            {
                upper.groups[0].rounded_clips.clone()
            } else {
                Rc::from([])
            };
            self.groups.insert(
                index + 1,
                PaintGroup {
                    operation: self.groups[index].operation,
                    order,
                    bounds,
                    content_mask: ContentMask { bounds },
                    alpha: 1.,
                    scroll_blur: None,
                    surface: None,
                    slide: None,
                    upper_key: Some(key),
                    surface_glass: Rc::from([]),
                    rounded_clips: upper_clips,
                    surface_holes: Rc::from([]),
                    surface_occluded: false,
                    content: Rc::new(RefCell::new(upper)),
                    natives: Rc::from([]),
                    holes: Rc::from([]),
                    backings: Rc::from([]),
                },
            );
        }
    }

    pub fn has_composited_groups(&self) -> bool {
        !self.composited_groups().is_empty()
    }
    pub fn composited_groups(&self) -> Vec<CompositedGroup> {
        if self.groups.is_empty() {
            return Vec::new();
        }
        let candidates = self
            .groups
            .iter()
            .enumerate()
            .filter_map(|(index, group)| self.composited_group(index, group))
            .collect::<Vec<_>>();
        candidates
            .iter()
            .filter(|group| {
                candidates
                    .iter()
                    .filter(|other| other.key == group.key)
                    .count()
                    == 1
            })
            .cloned()
            .collect()
    }

    fn composited_group(&self, index: usize, group: &PaintGroup) -> Option<CompositedGroup> {
        let slide = group.slide.filter(|slide| slide.layered);
        if let Some(key) = group.upper_key.or(slide.map(|slide| slide.key)) {
            return Some(CompositedGroup {
                index,
                key,
                bounds: slide.map_or(group.bounds, |slide| slide.texture()),
                alpha: 1.,
                effects: Vec::new(),
                glass: None,
                glass_children: Vec::new(),
                rounded_clips: group.rounded_clips.to_vec(),
                holes: Vec::new(),
                slide,
            });
        }
        if let Some(surface) = group.surface {
            let bounds = group.bounds.intersect(&group.content_mask.bounds);
            return (!group.surface_occluded && !bounds.is_empty() && group.alpha > 0.).then(
                || CompositedGroup {
                    index,
                    key: surface.id,
                    bounds,
                    alpha: group.alpha.min(1.),
                    effects: Vec::new(),
                    glass: Some(surface),
                    glass_children: group.surface_glass.to_vec(),
                    rounded_clips: group.rounded_clips.to_vec(),
                    holes: group.surface_holes.to_vec(),
                    slide: None,
                },
            );
        }
        if !(group.alpha > 0. && group.alpha < 1.) {
            return None;
        }
        let [GroupNative::Effect(region)] = &*group.natives else {
            return None;
        };
        let opaque_within = (region.alpha - group.alpha).abs() <= group.alpha * 1e-4;
        if region.blending != super::VisualEffectBlending::BehindWindow || !opaque_within {
            return None;
        }

        if group
            .content
            .borrow()
            .native_views
            .iter()
            .any(|view| view.id != NativeViewId::LIQUID_GLASS)
        {
            return None;
        }
        let shared_id = self
            .visual_effect_regions
            .iter()
            .filter(|placed| placed.id == region.id)
            .nth(1)
            .is_some();
        let bounds = group.bounds.intersect(&group.content_mask.bounds);
        if shared_id || bounds.is_empty() || self.paints_over(group, bounds) {
            return None;
        }
        Some(CompositedGroup {
            index,
            key: region.id,
            bounds,
            alpha: group.alpha,
            effects: vec![region.id],
            glass: None,
            glass_children: Vec::new(),
            rounded_clips: Vec::new(),
            holes: Vec::new(),
            slide: None,
        })
    }

    fn paints_over(&self, group: &PaintGroup, bounds: Bounds<ScaledPixels>) -> bool {
        let indexed = matches!(self.paint_operations.get(group.operation),
            Some(PaintOperation::Primitive(Primitive::Group(painted))) if Rc::ptr_eq(&painted.content, &group.content));
        let mut depth = 0usize;
        let mut after = indexed;
        let start = if indexed { group.operation + 1 } else { 0 };
        for operation in &self.paint_operations[start..] {
            let visible = match operation {
                PaintOperation::StartGroup(_) => {
                    depth += 1;
                    None
                }
                PaintOperation::EndGroup => {
                    depth = depth.saturating_sub(1);
                    None
                }
                PaintOperation::Primitive(Primitive::Group(painted))
                    if depth == 0 && Rc::ptr_eq(&painted.content, &group.content) =>
                {
                    after = true;
                    None
                }
                _ if !after => None,
                PaintOperation::Primitive(primitive) => Some(primitive.clipped_bounds()),
                PaintOperation::LiquidGlass(region) => Some(region.visible_bounds()),
                PaintOperation::VisualEffect(region) => Some(region.visible_bounds()),
                PaintOperation::StartLayer(_)
                | PaintOperation::EndLayer
                | PaintOperation::FastRoundedClip(_) => None,
            };
            if visible.is_some_and(|visible| visible.intersects(&bounds)) {
                return true;
            }
        }
        !after
    }
}

fn shift_glass(regions: &mut [LiquidGlassRegion], group: Option<u64>, by: ScaledPixels) {
    let moved = |region: &&mut LiquidGlassRegion| group.is_some() && region.group_id == group;
    for region in regions.iter_mut().filter(moved) {
        region.bounds.origin.x += by;
    }
}

fn fills_opaquely(background: &crate::Background) -> bool {
    match background.tag {
        crate::BackgroundTag::Solid => background.solid.a >= 1.,
        crate::BackgroundTag::LinearGradient => {
            background.colors.iter().all(|stop| stop.color.a >= 1.)
        }
        crate::BackgroundTag::PatternSlash
        | crate::BackgroundTag::Checkerboard
        | crate::BackgroundTag::FrameBlur => false,
    }
}

fn opaque_bands(quad: &crate::Quad) -> impl Iterator<Item = Bounds<ScaledPixels>> + use<> {
    let bounds = quad.bounds;
    let radii = quad.corner_radii;
    let radius = radii
        .top_left
        .0
        .max(radii.top_right.0)
        .max(radii.bottom_right.0)
        .max(radii.bottom_left.0)
        .min(bounds.size.width.0.min(bounds.size.height.0) / 2.)
        .max(0.);
    let bands = if radius > 0. {
        [
            Bounds {
                origin: crate::point(bounds.origin.x, bounds.origin.y + ScaledPixels(radius)),
                size: crate::size(
                    bounds.size.width,
                    bounds.size.height - ScaledPixels(2. * radius),
                ),
            },
            Bounds {
                origin: crate::point(bounds.origin.x + ScaledPixels(radius), bounds.origin.y),
                size: crate::size(
                    bounds.size.width - ScaledPixels(2. * radius),
                    bounds.size.height,
                ),
            },
        ]
    } else {
        [bounds, Bounds::default()]
    };
    let mask = quad.content_mask.bounds;
    bands
        .into_iter()
        .map(move |band| band.intersect(&mask))
        .filter(|band| !band.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Context, Hsla, IntoElement, ParentElement, Render, Styled, TestAppContext, Window, div,
        point, px, size,
    };

    fn square(x: f32, width: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(0.)),
            size: size(ScaledPixels(width), ScaledPixels(10.)),
        }
    }

    fn opaque(x: f32, width: f32) -> crate::Quad {
        crate::Quad {
            bounds: square(x, width),
            content_mask: ContentMask {
                bounds: square(x, width),
            },
            background: crate::red().into(),
            ..Default::default()
        }
    }

    fn glass(x: f32) -> LiquidGlassRegion {
        LiquidGlassRegion {
            id: 7,
            order: 0,
            bounds: square(x, 10.),
            content_mask: square(x, 10.),
            corner_radius: ScaledPixels(0.),
            tint: None,
            style: Default::default(),
            group_id: None,
            alpha: 1.,
            triangle: None,
        }
    }

    fn overlapping_group(scene: &mut Scene, alpha: f32) {
        scene.insert_primitive(opaque(0., 40.));
        scene.push_group(alpha);
        scene.insert_primitive(opaque(5., 15.));
        scene.insert_primitive(opaque(10., 15.));
        scene.pop_group();
    }

    fn sliding(key: u64, clip: Bounds<ScaledPixels>) -> LayerSlide {
        LayerSlide {
            key,
            clip,
            page: clip,
            offset: ScaledPixels(5.),
            glass: None,
            layered: false,
        }
    }

    fn slide(scene: &mut Scene, key: u64) {
        slide_within(scene, key, square(0., 40.));
    }

    fn slide_within(scene: &mut Scene, key: u64, clip: Bounds<ScaledPixels>) {
        assert!(scene.try_push_sliding_layer(sliding(key, clip)));
        scene.insert_primitive(opaque(10., 5.));
        scene.pop_group();
    }

    #[test]
    fn a_page_drawn_inline_keeps_the_pages_under_it_inline_too() {
        let composited = |clips: &[(f32, f32)], over: (f32, f32)| {
            let mut scene = Scene::default();
            scene.insert_visual_effect(effect(0.));
            for (key, (left, right)) in (1..).zip(clips) {
                slide_within(&mut scene, key, square(*left, right - left));
            }
            scene.insert_primitive(opaque(over.0, over.1 - over.0));
            scene.finish();
            let groups = scene.composited_groups();
            groups.iter().map(|group| group.key).collect::<Vec<_>>()
        };
        let pair = [(0., 100.), (50., 150.)];
        assert!(composited(&pair, (120., 130.)).is_empty());
        assert_eq!(composited(&pair, (10., 20.)), [2]);
        assert_eq!(composited(&pair, (200., 210.)), [1, 2]);
        assert_eq!(composited(&[(0., 100.), (110., 150.)], (120., 130.)), [1]);
        let chain = [(0., 100.), (90., 200.), (190., 300.)];
        assert!(composited(&chain, (250., 260.)).is_empty());
        assert_eq!(composited(&chain, (120., 130.)), [3]);
    }

    #[test]
    fn sliding_pages_share_their_clip_and_only_later_paint_over_it_keeps_them_inline() {
        for (over, expected) in [(None, 2), (Some(60.), 2), (Some(30.), 0)] {
            let mut scene = Scene::default();
            scene.insert_visual_effect(effect(0.));
            slide(&mut scene, 1);
            slide(&mut scene, 2);
            if let Some(x) = over {
                scene.insert_primitive(opaque(x, 5.));
            }
            scene.finish();
            assert_eq!(scene.groups.len(), 2);
            let composited = scene.composited_groups();
            assert_eq!(composited.len(), expected, "{over:?}");
            assert!(composited.iter().all(|group| {
                group.slide.is_some() && group.alpha == 1. && group.bounds == square(0., 40.)
            }));
        }
    }

    #[test]
    fn a_page_slides_in_a_layer_when_it_shows_and_no_group_or_clip_is_open() {
        use crate::fast::rounded_clip::{ClipOperation, record};
        let mut scene = Scene::default();
        record(&mut scene, ClipOperation::Begin(rounded(square(0., 90.))));
        assert!(!scene.try_push_sliding_layer(sliding(1, square(0., 40.))));
        record(&mut scene, ClipOperation::End);
        assert!(!scene.try_push_sliding_layer(sliding(1, square(0., 0.4))));
        let mut blank = sliding(1, square(0., 40.));
        blank.page = square(0., 0.);
        assert!(!scene.try_push_sliding_layer(blank));
        assert!(scene.try_push_sliding_layer(sliding(1, square(0., 40.))));
        assert!(!scene.try_push_sliding_layer(sliding(2, square(0., 40.))));
        scene.pop_group();
    }

    #[test]
    fn a_page_inside_a_paint_layer_is_refused_because_nested_layers_draw_above_it() {
        let mut scene = Scene::default();
        scene.insert_visual_effect(effect(0.));
        scene.push_layer(square(0., 100.));
        scene.push_layer(square(10., 10.));
        scene.insert_primitive(opaque(10., 10.));
        scene.pop_layer();
        assert!(!scene.try_push_sliding_layer(sliding(1, square(0., 100.))));
        scene.pop_layer();
        assert!(scene.try_push_sliding_layer(sliding(1, square(0., 100.))));
        scene.pop_group();
    }

    #[test]
    fn a_cached_page_left_without_effects_around_it_keeps_rounded_clips_working() {
        use crate::fast::rounded_clip::{ClipOperation, record};
        let mut cached = Scene::default();
        cached.insert_visual_effect(effect(0.));
        let page = cached.len();
        slide_within(&mut cached, 1, square(0., 40.));
        cached.finish();
        let mut scene = Scene::default();
        record(&mut scene, ClipOperation::Begin(rounded(square(200., 40.))));
        scene.insert_primitive(opaque(200., 40.));
        record(&mut scene, ClipOperation::End);
        scene.replay(page..cached.len(), &cached);
        scene.finish();
        assert!(scene.fast_rounded_clip.compiled);
        assert_eq!(layered_keys(&scene), [1]);
    }

    #[test]
    fn a_cached_page_replayed_inside_a_paint_layer_is_drawn_inline() {
        let mut cached = Scene::default();
        cached.insert_visual_effect(effect(0.));
        let page = cached.len();
        slide_within(&mut cached, 1, square(0., 100.));
        cached.finish();
        for (in_layer, expected) in [(false, vec![1]), (true, vec![])] {
            let mut scene = Scene::default();
            scene.insert_visual_effect(effect(0.));
            if in_layer {
                scene.push_layer(square(0., 100.));
            }
            scene.replay(page..cached.len(), &cached);
            if in_layer {
                scene.pop_layer();
            }
            scene.finish();
            assert_eq!(scene.groups.len(), 1);
            assert_eq!(
                layered_keys(&scene),
                expected,
                "in a paint layer: {in_layer}"
            );
        }
    }

    fn layered_keys(scene: &Scene) -> Vec<u64> {
        let layers = scene.composited_groups().into_iter();
        layers.map(|group| group.key).collect()
    }

    fn wide_slide(scene: &mut Scene, key: u64, left: f32, megapixels: f32) {
        let mut page = sliding(key, square(left, 40.));
        page.page = square(left, megapixels * 1024. * 1024. / 10.);
        assert!(scene.try_push_sliding_layer(page));
        scene.pop_group();
    }

    #[test]
    fn cached_and_fresh_pages_share_one_pixel_budget() {
        let mut cached = Scene::default();
        cached.insert_visual_effect(effect(0.));
        wide_slide(&mut cached, 1, 100., 7.);
        cached.finish();
        assert_eq!(layered_keys(&cached), [1]);
        for left in [120., 200.] {
            let mut scene = Scene::default();
            scene.insert_visual_effect(effect(0.));
            wide_slide(&mut scene, 2, left, 2.);
            scene.replay(0..cached.len(), &cached);
            scene.finish();
            assert_eq!(scene.groups.len(), 2);
            assert_eq!(layered_keys(&scene), [1], "at {left}");
        }
        let mut scene = Scene::default();
        scene.replay(0..cached.len(), &cached);
        wide_slide(&mut scene, 2, 120., 2.);
        scene.finish();
        assert_eq!(layered_keys(&scene), [2], "the page on top keeps its layer");
    }

    #[test]
    fn a_page_under_one_that_shares_its_key_with_another_is_drawn_inline() {
        let mut scene = Scene::default();
        scene.insert_visual_effect(effect(0.));
        slide_within(&mut scene, 3, square(30., 40.));
        slide_within(&mut scene, 1, square(60., 40.));
        slide_within(&mut scene, 1, square(200., 40.));
        slide_within(&mut scene, 2, square(90., 40.));
        scene.finish();
        assert_eq!(layered_keys(&scene), [2]);
    }

    fn surface(id: u64, bounds: Bounds<ScaledPixels>) -> NativeGlassSurface {
        NativeGlassSurface {
            id,
            bounds,
            content_mask: bounds,
            corner_radius: ScaledPixels(4.),
            style: LiquidGlassStyle::Regular,
            tint: None,
        }
    }

    #[test]
    fn a_page_that_shares_its_key_with_glass_keeps_the_pages_under_it_inline() {
        for (id, expected) in [(7, vec![7]), (9, vec![9, 1, 7])] {
            let mut scene = Scene::default();
            scene.push_glass_surface(surface(id, square(300., 40.)), 1.);
            scene.insert_primitive(opaque(300., 40.));
            scene.pop_group();
            slide_within(&mut scene, 1, square(0., 100.));
            slide_within(&mut scene, 7, square(50., 100.));
            scene.finish();
            assert_eq!(layered_keys(&scene), expected, "glass {id}");
        }
    }

    #[test]
    fn paint_lifted_over_glass_never_takes_the_key_of_a_sliding_page() {
        let mut scene = Scene::default();
        scene.push_glass_surface(surface(7, square(0., 100.)), 1.);
        scene.insert_primitive(opaque(0., 100.));
        scene.pop_group();
        slide_within(&mut scene, !7, square(200., 40.));
        scene.insert_primitive(opaque(10., 10.));
        scene.finish();
        let keys = layered_keys(&scene);
        assert_eq!(keys.len(), 3, "{keys:?}");
        assert!(keys.contains(&!7));
    }

    fn rounded(bounds: Bounds<ScaledPixels>) -> crate::fast::rounded_clip::Shape {
        let radius = size(ScaledPixels(4.), ScaledPixels(4.));
        crate::fast::rounded_clip::Shape {
            bounds,
            radii: Corners {
                top_left: radius,
                top_right: radius,
                bottom_right: radius,
                bottom_left: radius,
            },
            force_with_effects: false,
        }
    }

    #[test]
    fn a_sliding_page_leaves_rounded_clips_elsewhere_as_they_are_at_rest() {
        use crate::fast::rounded_clip::{ClipOperation, record};
        for (fades, compiled) in [(false, true), (true, false)] {
            let mut scene = Scene::default();
            record(&mut scene, ClipOperation::Begin(rounded(square(200., 40.))));
            scene.insert_primitive(opaque(200., 40.));
            record(&mut scene, ClipOperation::End);
            assert!(scene.try_push_sliding_layer(sliding(1, square(0., 40.))));
            if fades {
                overlapping_group(&mut scene, 0.5);
            } else {
                scene.insert_primitive(opaque(10., 5.));
            }
            scene.pop_group();
            scene.finish();
            assert_eq!(scene.fast_rounded_clip.compiled, compiled, "fades: {fades}");
            assert_eq!(layered_keys(&scene), [1], "fades: {fades}");
        }
    }

    fn tile(group: u64, id: u64, x: f32) -> LiquidGlassRegion {
        LiquidGlassRegion {
            id,
            group_id: Some(group),
            alpha: 0.5,
            ..glass(x)
        }
    }

    fn slide_with_tile(scene: &mut Scene, key: u64, offset: f32) -> bool {
        let mut page = Scene::default();
        page.insert_primitive(opaque(0., 40.));
        page.insert_liquid_glass(tile(key + 100, key + 200, 10.));
        page.insert_primitive(opaque(12., 4.));
        let page = page.into_snapshot();
        let clip = square(0., 40.);
        let slide = page.slide(key, Point::default(), clip, ScaledPixels(offset));
        let slide = slide.expect("tiles of one group can slide");
        assert_eq!(slide.glass, Some(key + 100));
        let rows = page.glass_rows(Point::default(), clip);
        if scene.paints_beneath_slide(rows) || !scene.try_push_sliding_layer(slide) {
            return false;
        }
        let rest = point(-slide.page.origin.x, ScaledPixels(0.));
        scene.replay_snapshot_translated(&page, rest, slide.texture());
        scene.pop_group();
        true
    }

    fn tiles_at(scene: &Scene) -> Vec<(u64, f32)> {
        let regions = scene.liquid_glass_regions.iter();
        let mut tiles = regions
            .map(|region| (region.id, region.bounds.origin.x.0))
            .collect::<Vec<_>>();
        tiles.sort_by_key(|(id, _)| *id);
        tiles
    }

    #[test]
    fn the_glass_of_a_layered_page_rests_while_that_of_an_inline_page_moves() {
        for (covered, expected) in [
            (false, [(201, 10.), (202, 10.)]),
            (true, [(201, 5.), (202, 45.)]),
        ] {
            let mut scene = Scene::default();
            scene.insert_visual_effect(effect(0.));
            assert!(slide_with_tile(&mut scene, 1, -5.));
            assert!(slide_with_tile(&mut scene, 2, 35.));
            if covered {
                scene.insert_primitive(opaque(20., 5.));
            }
            scene.finish();
            assert_eq!(tiles_at(&scene), expected, "covered: {covered}");
            let slides = scene.composited_groups().into_iter();
            assert_eq!(slides.count(), if covered { 0 } else { 2 });
            scene.place_slides(&mut |slide| slide.offset += ScaledPixels(3.));
            let by = if covered { 3. } else { 0. };
            let moved = expected.map(|(id, x)| (id, x + by));
            assert_eq!(tiles_at(&scene), moved, "covered: {covered}");
        }
    }

    #[test]
    fn pages_that_bring_the_first_glass_of_a_scene_slide_in_layers() {
        let mut scene = Scene::default();
        assert!(slide_with_tile(&mut scene, 1, -5.));
        assert!(slide_with_tile(&mut scene, 2, 35.));
        scene.finish();
        assert_eq!(layered_keys(&scene), [1, 2]);
        assert_eq!(tiles_at(&scene), [(201, 10.), (202, 10.)]);
    }

    #[test]
    fn a_sliding_tile_keeps_the_height_its_list_shows_and_the_width_of_the_clip() {
        let mut scene = Scene::default();
        scene.insert_visual_effect(effect(0.));
        let mut half = tile(1, 1, 10.);
        half.content_mask.size.height = ScaledPixels(4.);
        let mut page = Scene::default();
        page.insert_primitive(opaque(0., 40.));
        page.insert_liquid_glass(half);
        let page = page.into_snapshot();
        let (rest, clip) = (Point::default(), square(0., 40.));
        let slide = page.slide(1, rest, clip, ScaledPixels(-9.)).unwrap();
        assert!(scene.try_push_sliding_layer(slide));
        scene.replay_snapshot_translated(&page, rest, slide.texture());
        scene.pop_group();
        scene.finish();
        let mask = scene.liquid_glass_regions[0].content_mask;
        assert_eq!((mask.origin.x, mask.size.width.0), (clip.origin.x, 40.));
        assert_eq!(mask.size.height.0, 4.);
    }

    #[test]
    fn a_page_with_glass_slides_only_where_nothing_is_painted_beneath_it() {
        for (x, slides) in [(20., false), (60., true)] {
            let mut scene = Scene::default();
            scene.insert_visual_effect(effect(0.));
            scene.insert_primitive(opaque(x, 5.));
            assert_eq!(slide_with_tile(&mut scene, 1, 0.), slides, "paint at {x}");
        }
        let mut scene = Scene::default();
        let mut above = opaque(0., 40.);
        above.bounds.origin.y = ScaledPixels(-6.);
        above.bounds.size.height = ScaledPixels(5.);
        above.content_mask.bounds = above.bounds;
        scene.insert_primitive(above);
        assert!(slide_with_tile(&mut scene, 1, 0.), "paint above the tiles");
        for (gap, alpha, slides) in [(5., 0.1, true), (3., 0.1, false), (5., 0.5, false)] {
            let shape = Bounds {
                origin: point(ScaledPixels(0.), ScaledPixels(-20. - gap)),
                size: size(ScaledPixels(40.), ScaledPixels(20.)),
            };
            let reach = shape.dilate(ScaledPixels(12.));
            let mut scene = Scene::default();
            scene.insert_primitive(crate::Shadow {
                order: 0,
                blur_radius: ScaledPixels(4.),
                bounds: reach,
                corner_radii: Default::default(),
                content_mask: ContentMask { bounds: reach },
                color: crate::black().opacity(alpha),
                shape_bounds: shape,
                shape_corner_radii: Default::default(),
                inset: false.into(),
                knockout: crate::Shadow::knockout_from_shape(Point::default()),
            });
            assert_eq!(slide_with_tile(&mut scene, 1, 0.), slides, "{gap} {alpha}");
        }
    }

    #[test]
    fn a_page_drawn_inline_over_glass_is_lifted_above_it() {
        for (over, lifted) in [(None, false), (Some(80.), true)] {
            let mut scene = Scene::default();
            scene.push_glass_surface(surface(7, square(0., 100.)), 1.);
            scene.insert_primitive(opaque(0., 100.));
            scene.pop_group();
            slide_within(&mut scene, 1, square(0., 100.));
            if let Some(x) = over {
                scene.insert_primitive(opaque(x, 10.));
            }
            scene.finish();
            let layers = scene.composited_groups();
            assert_eq!(layers.len(), 2);
            assert_eq!(layers[0].key, 7);
            assert_eq!(layers[1].slide.is_some(), !lifted);
            scene.place_slides(&mut |slide| slide.offset = ScaledPixels(9.));
            let top = &scene.groups[layers[1].index];
            let slide = match lifted {
                true => top.content.borrow().groups[0].slide,
                false => top.slide,
            };
            assert_eq!(slide.map(|slide| slide.offset), Some(ScaledPixels(9.)));
        }
    }

    #[test]
    fn a_page_with_a_spinner_slides_in_a_layer_that_keeps_turning_it() {
        let mut page = Scene::default();
        page.insert_primitive(opaque(0., 40.));
        let at = square(30., 10.);
        let turn = crate::TimedTransformation::new(std::time::Duration::from_secs(1))
            .to(crate::Transformation::rotate(crate::radians(3.)));
        page.insert_animated_sprite(
            crate::MonochromeSprite {
                order: 0,
                bounds: at,
                content_mask: ContentMask {
                    bounds: square(-500., 1000.),
                },
                color: crate::red(),
                tile: crate::AtlasTile {
                    texture_id: crate::AtlasTextureId {
                        index: 0,
                        kind: crate::AtlasTextureKind::Monochrome,
                    },
                    tile_id: crate::TileId(0),
                    padding: 0,
                    bounds: Default::default(),
                },
                transformation: crate::TransformationMatrix::unit(),
                animation: crate::scene::SpriteAnimationId::NONE,
            },
            crate::SpriteAnimation::new(turn, point(crate::px(35.), crate::px(5.)), 1.),
        );
        let page = page.into_snapshot();
        let slide = page
            .slide(1, Point::default(), square(0., 40.), ScaledPixels(-9.))
            .expect("a spinner is no reason to redraw the slide");
        assert_eq!(slide.page.right(), ScaledPixels(50.), "room to turn in");
        let mut scene = Scene::default();
        assert!(scene.try_push_sliding_layer(slide));
        scene.replay_snapshot_translated(&page, Point::default(), slide.texture());
        scene.pop_group();
        scene.finish();
        assert_eq!(layered_keys(&scene), [1]);
        assert_eq!(scene.animation_frame_interval(), Some(Default::default()));
        let turned =
            |scene: &Scene| scene.groups[0].content.borrow().monochrome_sprites[0].transformation;
        let before = turned(&scene);
        scene.advance_animations(std::time::Duration::from_millis(400));
        assert_ne!(turned(&scene), before);
    }

    #[test]
    fn a_page_drawn_inline_covers_the_pixels_whose_centers_are_in_its_clip() {
        let mut scene = Scene::default();
        scene.insert_visual_effect(effect(0.));
        slide_within(&mut scene, 1, square(20.75, 99.5));
        assert_eq!(scene.groups[0].bounds, square(21., 99.));
    }

    #[test]
    fn a_snapshot_with_native_content_stays_out_of_sliding_layers() {
        let fits = |build: &dyn Fn(&mut Scene)| {
            let mut scene = Scene::default();
            build(&mut scene);
            let clip = square(0., 40.);
            let slide = scene
                .into_snapshot()
                .slide(1, Point::default(), clip, ScaledPixels(0.));
            slide.is_some()
        };
        assert!(fits(&|scene| overlapping_group(scene, 0.5)));
        assert!(!fits(&|scene| scene.insert_liquid_glass(glass(0.))));
        assert!(!fits(&|scene| scene.insert_visual_effect(effect(0.))));
        assert!(fits(&|scene| scene.insert_liquid_glass(tile(1, 1, 0.))));
        assert!(!fits(&|scene| {
            scene.insert_liquid_glass(tile(1, 1, 0.));
            scene.insert_liquid_glass(tile(2, 2, 20.));
        }));
    }

    #[test]
    fn a_group_paints_its_overlapping_children_into_one_composite() {
        let mut scene = Scene::default();
        overlapping_group(&mut scene, 0.5);
        scene.finish();
        assert_eq!(scene.quads.len(), 1);
        assert_eq!(scene.groups.len(), 1);
        let group = &scene.groups[0];
        assert_eq!(group.alpha, 0.5);
        assert_eq!(group.bounds, square(5., 20.));
        assert!(group.order >= scene.quads[0].order);
        let content = group.content.borrow();
        assert_eq!(content.quads.len(), 2);
        assert!(
            content
                .quads
                .iter()
                .all(|quad| quad.background.solid.a == 1.)
        );
        assert_eq!(
            scene
                .batches_with_groups()
                .map(|batch| matches!(batch, SceneBatch::Group(0)))
                .collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(scene.batches().count(), 1);
    }

    #[test]
    fn replaying_a_group_rebuilds_it_and_skips_the_stored_composite() {
        let mut previous = Scene::default();
        overlapping_group(&mut previous, 0.25);
        previous.finish();
        let mut scene = Scene::default();
        scene.replay(0..previous.len(), &previous);
        scene.finish();
        assert_eq!(scene.len(), previous.len());
        assert_eq!(scene.quads.len(), 1);
        assert_eq!(scene.groups.len(), 1);
        assert_eq!(scene.groups[0].alpha, 0.25);
        assert_eq!(scene.groups[0].content.borrow().quads.len(), 2);
    }

    #[test]
    fn nested_groups_composite_inside_their_parent() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_primitive(opaque(0., 10.));
        scene.push_group(0.5);
        scene.insert_primitive(opaque(5., 10.));
        scene.pop_group();
        scene.pop_group();
        scene.finish();
        assert_eq!(scene.groups.len(), 1);
        assert!(scene.quads.is_empty());
        let outer = scene.groups[0].content.borrow();
        assert_eq!(outer.quads.len(), 1);
        assert_eq!(outer.groups.len(), 1);
        assert_eq!(outer.groups[0].content.borrow().quads.len(), 1);
    }

    #[test]
    fn native_glass_in_a_group_fades_at_the_group_alpha_and_opens_only_through_the_composite() {
        let mut scene = Scene::default();
        scene.insert_primitive(opaque(0., 40.));
        scene.push_group(0.5);
        scene.insert_liquid_glass(glass(10.));
        scene.insert_primitive(opaque(12., 4.));
        scene.pop_group();
        scene.finish();
        assert_eq!(scene.liquid_glass_regions.len(), 1);
        assert_eq!(scene.liquid_glass_regions[0].alpha, 0.5);
        assert!(scene.liquid_glass_regions[0].order < scene.groups[0].order);
        assert!(
            scene.native_views.is_empty(),
            "the parent is opened by the composite"
        );
        let content = scene.groups[0].content.borrow();
        assert!(content.liquid_glass_regions.is_empty());
        assert!(!content.native_views.is_empty());
        assert!(
            content
                .native_views
                .iter()
                .all(|cutout| cutout.opacity == 1.)
        );
        assert!(
            content
                .native_views
                .iter()
                .all(|cutout| cutout.order < content.quads[0].order)
        );
    }

    fn effect(x: f32) -> VisualEffectRegion {
        VisualEffectRegion {
            id: 9,
            order: 0,
            bounds: square(x, 10.),
            content_mask: square(x, 10.),
            continuous: false,
            corner_radii: crate::Corners::default(),
            material: crate::VisualEffectMaterial::Sidebar,
            blending: crate::VisualEffectBlending::BehindWindow,
            state: crate::VisualEffectState::FollowsWindowActiveState,
            emphasized: false,
            appearance: crate::BackdropAppearance::System,
            layers: None,
            alpha: 1.,
            triangle: None,
        }
    }

    #[test]
    fn natives_lifted_out_of_a_group_keep_their_paint_order() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_visual_effect(effect(0.));
        scene.insert_liquid_glass(glass(5.));
        scene.pop_group();
        scene.finish();
        assert!(scene.visual_effect_regions[0].order < scene.liquid_glass_regions[0].order);

        let mut layered = Scene::default();
        layered.push_layer(Bounds::default());
        layered.insert_primitive(opaque(0., 40.));
        layered.push_group(0.5);
        layered.insert_liquid_glass(glass(10.));
        layered.pop_group();
        layered.pop_layer();
        layered.finish();
        assert!(layered.quads[0].order <= layered.liquid_glass_regions[0].order);
        assert!(layered.liquid_glass_regions[0].order <= layered.groups[0].order);
    }

    #[test]
    fn a_native_view_kept_outside_a_group_is_dropped_from_the_group() {
        let first = HitboxId::placeholder().next();
        let second = first.next();
        let view = |x: f32, hitbox: HitboxId| {
            PaintNativeView::new(
                NativeViewId::for_test(4),
                hitbox,
                square(x, 10.),
                ContentMask {
                    bounds: square(x, 10.),
                },
                Hsla::default(),
            )
        };
        let mut scene = Scene::default();
        scene.insert_primitive(view(0., first));
        scene.push_group(0.5);
        scene.insert_primitive(opaque(20., 10.));
        scene.insert_primitive(view(20., second));
        scene.pop_group();
        scene.finish();
        let kept = scene.attached_native_views().collect::<Vec<_>>();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].hitbox_id, first);
        assert!(scene.groups[0].content.borrow().native_views.is_empty());
    }

    #[test]
    fn grouped_native_views_keep_the_layer_see_through() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_primitive(PaintNativeView::new(
            NativeViewId::for_test(4),
            HitboxId::placeholder(),
            square(0., 10.),
            ContentMask {
                bounds: square(0., 10.),
            },
            Hsla::default(),
        ));
        scene.pop_group();
        scene.finish();
        assert!(scene.native_views.is_empty());
        assert!(scene.has_native_views());
    }

    #[test]
    fn a_fading_glass_over_a_partial_root_material_is_frost_inside_a_group_too() {
        let frost = || vec![Primitive::Quad(opaque(5., 10.))];
        let faded_glass = LiquidGlassRegion {
            alpha: 0.7,
            ..glass(5.)
        };
        let mut rest = Scene::default();
        rest.insert_visual_effect(effect(0.));
        rest.insert_liquid_glass_with_fallback(faded_glass, frost());
        rest.finish();
        assert!(rest.liquid_glass_regions.is_empty(), "frost at rest");

        let mut fading = Scene::default();
        fading.insert_visual_effect(effect(0.));
        fading.push_group(0.75);
        fading.insert_liquid_glass_with_fallback(faded_glass, frost());
        fading.pop_group();
        fading.finish();
        assert!(fading.liquid_glass_regions.is_empty(), "frost while fading");
        let content = fading.groups[0].content.borrow();
        assert_eq!(content.quads.len(), 1);
        assert!(content.native_views.is_empty());
    }

    fn covering_material() -> VisualEffectRegion {
        VisualEffectRegion {
            bounds: square(0., 40.),
            content_mask: square(0., 40.),
            ..effect(0.)
        }
    }

    #[test]
    fn glass_resting_on_its_groups_own_material_stays_native_while_the_group_fades() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_primitive(opaque(0., 40.));
        scene.insert_visual_effect(covering_material());
        scene.insert_liquid_glass_with_group_frost(
            glass(5.),
            vec![Primitive::Quad(opaque(5., 10.))],
        );
        scene.pop_group();
        scene.finish();
        let lifted = scene
            .liquid_glass_regions
            .iter()
            .find(|region| region.id == 7)
            .expect("the glass stays native glass");
        assert!((lifted.alpha - 0.5).abs() < 1e-5, "{lifted:?}");
        assert!(scene.visual_effect_regions[0].order < lifted.order);
        assert!(
            scene.composited_groups().is_empty(),
            "a group lifting its glass fades its natives one by one"
        );
        assert_eq!(
            scene.groups[0].content.borrow().quads.len(),
            1,
            "no frost stands in for the glass"
        );
    }

    #[test]
    fn group_paint_between_its_material_and_a_glass_keeps_the_glass_frosted_while_fading() {
        let frosted = frost_or_glass(|scene, fading| {
            if fading {
                scene.push_group(0.75);
            }
            scene.insert_visual_effect(covering_material());
            scene.insert_primitive(opaque(8., 4.));
            scene.insert_liquid_glass_with_group_frost(
                glass(5.),
                vec![Primitive::Quad(opaque(5., 10.))],
            );
            if fading {
                scene.pop_group();
            }
        });
        assert_eq!(frosted, [false, true]);
    }

    #[test]
    fn a_nested_groups_native_between_the_material_and_a_glass_keeps_the_frost_while_fading() {
        let frosted = frost_or_glass(|scene, fading| {
            if fading {
                scene.push_group(0.75);
            }
            scene.insert_primitive(opaque(0., 40.));
            scene.insert_visual_effect(covering_material());
            scene.push_group(0.5);
            scene.insert_liquid_glass(LiquidGlassRegion { id: 8, ..glass(5.) });
            scene.pop_group();
            scene.insert_liquid_glass_with_group_frost(
                glass(5.),
                vec![Primitive::Quad(opaque(5., 10.))],
            );
            if fading {
                scene.pop_group();
            }
        });
        assert_eq!(frosted, [false, true]);
    }

    #[test]
    fn glass_reaching_past_its_groups_material_keeps_the_frost_while_fading() {
        let frosted = frost_or_glass(|scene, fading| {
            if fading {
                scene.push_group(0.75);
            }
            scene.insert_primitive(opaque(0., 40.));
            scene.insert_visual_effect(effect(0.));
            scene.insert_liquid_glass_with_group_frost(
                glass(5.),
                vec![Primitive::Quad(opaque(5., 10.))],
            );
            if fading {
                scene.pop_group();
            }
        });
        assert_eq!(frosted, [false, true]);
    }

    fn frost_or_glass(paint: impl Fn(&mut Scene, bool)) -> [bool; 2] {
        [false, true].map(|fading| {
            let mut scene = Scene::default();
            paint(&mut scene, fading);
            scene.finish();
            !scene
                .liquid_glass_regions
                .iter()
                .any(|region| region.id == 7)
        })
    }

    fn faded_glass_with_frost(scene: &mut Scene) {
        scene.insert_liquid_glass_with_fallback(
            LiquidGlassRegion {
                alpha: 0.7,
                ..glass(5.)
            },
            vec![Primitive::Quad(opaque(5., 10.))],
        );
    }

    #[test]
    fn a_partial_material_queued_in_the_same_layer_keeps_the_glass_frosted_while_fading() {
        let frosted = frost_or_glass(|scene, fading| {
            scene.push_layer(Bounds::default());
            scene.insert_visual_effect(effect(0.));
            if fading {
                scene.push_group(0.75);
            }
            faded_glass_with_frost(scene);
            if fading {
                scene.pop_group();
            }
            scene.pop_layer();
        });
        assert_eq!(frosted, [true, true]);
    }

    #[test]
    fn a_group_quad_over_a_covering_material_keeps_the_glass_frosted_while_fading() {
        let covering = VisualEffectRegion {
            bounds: square(0., 40.),
            content_mask: square(0., 40.),
            ..effect(0.)
        };
        let frosted = frost_or_glass(|scene, fading| {
            scene.insert_visual_effect(covering.clone());
            if fading {
                scene.push_group(0.75);
            }
            scene.insert_primitive(opaque(8., 4.));
            faded_glass_with_frost(scene);
            if fading {
                scene.pop_group();
            }
        });
        assert_eq!(frosted, [true, true]);
    }

    #[test]
    fn a_partial_material_lifted_from_a_queued_group_keeps_the_glass_frosted_while_fading() {
        let frosted = frost_or_glass(|scene, fading| {
            scene.push_layer(Bounds::default());
            scene.push_group(0.5);
            scene.insert_visual_effect(effect(0.));
            scene.pop_group();
            if fading {
                scene.push_group(0.75);
            }
            faded_glass_with_frost(scene);
            if fading {
                scene.pop_group();
            }
            scene.pop_layer();
        });
        assert_eq!(frosted, [true, true]);
    }

    fn card_with_tile(scene: &mut Scene, card_alpha: f32, tile_alpha: f32) {
        scene.push_group(card_alpha);
        scene.insert_primitive(opaque(0., 40.));
        scene.insert_liquid_glass_with_fallback(
            LiquidGlassRegion {
                alpha: tile_alpha,
                ..glass(5.)
            },
            vec![Primitive::Quad(opaque(5., 10.))],
        );
        scene.pop_group();
    }

    fn metal_group_composite(paint_beneath: f32, card_alpha: f32, scene: &Scene) -> [f32; 3] {
        let tile = scene
            .liquid_glass_regions
            .iter()
            .find(|region| region.id == 7)
            .expect("the tile stays native glass");
        let erased_before_card = scene
            .native_views
            .iter()
            .filter(|view| {
                view.order < scene.groups[0].order && view.bounds.intersects(&tile.bounds)
            })
            .map(|view| view.opacity)
            .fold(0., f32::max);
        let content = scene.groups[0].content.borrow();
        let mask = content
            .native_views
            .iter()
            .filter(|view| view.bounds.intersects(&tile.bounds))
            .map(|view| view.opacity)
            .fold(0., f32::max);
        let covered = 1. - mask;
        let group_erase = card_alpha * (covered + mask).clamp(0., 1.);
        let paint_left = paint_beneath * (1. - erased_before_card) * (1. - group_erase);
        let card_left = card_alpha * covered;
        let through = 1. - (paint_left + card_left);
        let native_beneath = 1. - paint_beneath;
        let shown = tile.alpha;
        let view = shown / (shown + native_beneath - shown * native_beneath);
        [paint_left, through * (1. - view), through * view]
    }

    #[test]
    fn a_glass_on_a_fading_card_stays_native_backed_by_the_card_and_composites_exactly() {
        let tile_alpha = 0.6;
        for paint_beneath in [0., 1.] {
            for step in 1..=10 {
                let card_alpha = step as f32 / 10.;
                let mut scene = Scene::default();
                if paint_beneath > 0. {
                    scene.insert_primitive(quad_at(0., 0., 40., 10., crate::blue()));
                }
                card_with_tile(&mut scene, card_alpha, tile_alpha);
                scene.finish();
                let tile = *scene
                    .liquid_glass_regions
                    .iter()
                    .find(|region| region.id == 7)
                    .unwrap_or_else(|| panic!("native at card alpha {card_alpha}"));
                let (color, under) = scene.glass_backing(&tile).expect("a backing");
                assert_eq!(color, crate::Rgba::from(Hsla::from(crate::red())));
                assert_eq!(under, square(0., 40.));
                assert!(
                    scene.groups[0]
                        .content
                        .borrow()
                        .quads
                        .iter()
                        .all(|quad| quad.bounds == square(0., 40.)),
                    "no frost is painted on the card"
                );
                let [beneath, page, glass] =
                    metal_group_composite(paint_beneath, card_alpha, &scene);
                let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
                assert!(
                    close(beneath, (1. - card_alpha) * paint_beneath),
                    "paint beneath at {card_alpha}: {beneath}"
                );
                assert!(
                    close(page, (1. - card_alpha) * (1. - paint_beneath)),
                    "native beneath at {card_alpha}: {page}"
                );
                assert!(
                    close(glass, card_alpha * tile_alpha),
                    "glass at {card_alpha}: {glass}"
                );
            }
        }

        let mut settled = Scene::default();
        card_with_tile(&mut settled, 1., tile_alpha);
        settled.finish();
        assert_eq!(settled.liquid_glass_regions[0].alpha, 1.);
    }

    #[test]
    fn a_glass_on_a_card_inside_another_fading_group_is_frost() {
        for intervening in [false, true] {
            let mut scene = Scene::default();
            scene.push_group(0.5);
            if intervening {
                scene.insert_primitive(quad_at(0., 0., 40., 10., crate::blue()));
            }
            card_with_tile(&mut scene, 0.5, 0.6);
            scene.pop_group();
            scene.finish();
            assert!(scene.liquid_glass_regions.is_empty(), "{intervening}");
            assert!(scene.lifted_glass_backings.is_empty(), "{intervening}");
        }
    }

    #[test]
    fn uneven_paint_between_the_card_and_its_glass_keeps_the_glass_frost() {
        let lifted = |paint: &dyn Fn(&mut Scene)| {
            let mut scene = Scene::default();
            scene.push_group(0.5);
            scene.insert_primitive(opaque(0., 40.));
            paint(&mut scene);
            scene.insert_liquid_glass_with_fallback(
                LiquidGlassRegion {
                    alpha: 0.6,
                    ..glass(5.)
                },
                vec![Primitive::Quad(opaque(5., 10.))],
            );
            scene.pop_group();
            scene.finish();
            scene
                .liquid_glass_regions
                .iter()
                .any(|region| region.id == 7)
        };
        assert!(lifted(&|_| {}));
        assert!(lifted(&|scene| {
            scene.insert_primitive(quad_at(0., 0., 40., 10., crate::blue().opacity(0.5)))
        }));
        assert!(!lifted(&|scene| {
            scene.insert_primitive(quad_at(8., 0., 4., 10., crate::blue().opacity(0.5)))
        }));
        assert!(!lifted(&|scene| {
            scene.insert_primitive(crate::Quad {
                border_widths: crate::Edges::all(ScaledPixels(2.)),
                border_color: crate::blue(),
                ..quad_at(6., 0., 30., 10., crate::transparent_black())
            })
        }));
        assert!(!lifted(&|scene| {
            let mut wedge = crate::PathBuilder::fill();
            wedge.move_to(point(px(6.), px(1.)));
            wedge.line_to(point(px(12.), px(1.)));
            wedge.line_to(point(px(6.), px(8.)));
            wedge.close();
            scene.insert_primitive(crate::PaintedPath::new(
                wedge.build().expect("a wedge"),
                1.,
                ContentMask {
                    bounds: Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(40.), px(10.)),
                    },
                },
                crate::blue().into(),
            ))
        }));
        assert!(!lifted(&|scene| {
            scene.insert_primitive(crate::MonochromeSprite {
                order: 0,
                animation: crate::scene::SpriteAnimationId::NONE,
                tile: crate::AtlasTile {
                    texture_id: crate::AtlasTextureId {
                        index: 0,
                        kind: crate::AtlasTextureKind::Monochrome,
                    },
                    tile_id: crate::TileId(0),
                    padding: 0,
                    bounds: Bounds {
                        origin: point(crate::DevicePixels(0), crate::DevicePixels(0)),
                        size: size(crate::DevicePixels(4), crate::DevicePixels(4)),
                    },
                },
                bounds: square(7., 4.),
                content_mask: ContentMask {
                    bounds: square(0., 40.),
                },
                color: crate::blue(),
                transformation: crate::TransformationMatrix::unit(),
            })
        }));
    }

    fn backed_tile_after(paint: &dyn Fn(&mut Scene)) -> bool {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_primitive(opaque(0., 40.));
        paint(&mut scene);
        scene.insert_liquid_glass_with_fallback(
            LiquidGlassRegion {
                alpha: 0.6,
                ..glass(5.)
            },
            vec![Primitive::Quad(opaque(5., 10.))],
        );
        scene.pop_group();
        scene.finish();
        scene
            .liquid_glass_regions
            .iter()
            .any(|region| region.id == 7)
            && scene.lifted_glass_backing(7).is_some()
    }

    fn tile_shadow(shape_x: f32) -> crate::Shadow {
        let still = 32768u32;
        crate::Shadow {
            order: 0,
            blur_radius: ScaledPixels(4.),
            bounds: square(0., 40.),
            corner_radii: crate::Corners::default(),
            content_mask: ContentMask {
                bounds: square(0., 40.),
            },
            color: crate::black().opacity(0.1),
            shape_bounds: square(shape_x, 10.),
            shape_corner_radii: crate::Corners::default(),
            inset: false.into(),
            knockout: still | (still << 16),
        }
    }

    #[test]
    fn the_plate_redrawn_over_other_paint_is_not_a_uniform_backing() {
        assert!(backed_tile_after(&|_| {}));
        assert!(!backed_tile_after(&|scene| {
            scene.insert_primitive(quad_at(0., 0., 40., 10., crate::blue().opacity(0.5)));
            scene.insert_primitive(crate::Quad {
                content_mask: ContentMask {
                    bounds: square(0., 10.),
                },
                ..opaque(0., 40.)
            });
        }));
    }

    #[test]
    fn a_shadow_tail_over_the_glass_keeps_it_frost_but_its_own_knocked_out_shadow_does_not() {
        assert!(backed_tile_after(&|scene| {
            scene.insert_primitive(tile_shadow(5.))
        }));
        assert!(!backed_tile_after(&|scene| {
            scene.insert_primitive(tile_shadow(17.))
        }));
        assert!(backed_tile_after(&|scene| {
            scene.insert_primitive(tile_shadow(17.));
            scene.insert_liquid_glass_with_fallback(
                LiquidGlassRegion {
                    id: 9,
                    alpha: 0.6,
                    ..glass(17.)
                },
                vec![Primitive::Quad(opaque(17., 10.))],
            );
        }));
    }

    #[test]
    fn a_rounded_glass_inside_its_own_rounded_shadow_knockout_stays_native() {
        let radius = ScaledPixels(4.);
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_primitive(opaque(0., 40.));
        scene.insert_primitive(crate::Shadow {
            shape_corner_radii: crate::Corners::all(radius),
            ..tile_shadow(5.)
        });
        scene.insert_liquid_glass_with_fallback(
            LiquidGlassRegion {
                alpha: 0.6,
                corner_radius: radius,
                ..glass(5.)
            },
            vec![Primitive::Quad(opaque(5., 10.))],
        );
        scene.pop_group();
        scene.finish();
        assert!(scene.lifted_glass_backing(7).is_some());
    }

    #[test]
    fn translucent_layers_over_the_plate_blend_once_each_in_paint_order() {
        let layers = [
            crate::blue().opacity(0.5),
            crate::green().opacity(0.5),
            crate::blue().opacity(0.5),
        ];
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_primitive(opaque(0., 40.));
        for layer in layers {
            scene.insert_primitive(quad_at(0., 0., 40., 10., layer));
        }
        scene.insert_liquid_glass_with_fallback(
            LiquidGlassRegion {
                alpha: 0.6,
                ..glass(5.)
            },
            vec![Primitive::Quad(opaque(5., 10.))],
        );
        scene.pop_group();
        scene.finish();
        let backing = scene.lifted_glass_backing(7).expect("a uniform backing");
        let mut expected = crate::Rgba::from(crate::red());
        for layer in layers {
            expected = expected.blend(crate::Rgba::from(layer));
        }
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(
            close(backing.color.r, expected.r)
                && close(backing.color.g, expected.g)
                && close(backing.color.b, expected.b),
            "{:?} vs {expected:?}",
            backing.color
        );
    }

    #[test]
    fn a_shadow_that_only_matches_a_glass_elsewhere_keeps_the_tile_frost() {
        assert!(!backed_tile_after(&|scene| {
            scene.insert_liquid_glass_with_fallback(
                LiquidGlassRegion {
                    id: 9,
                    alpha: 0.6,
                    ..glass(17.)
                },
                vec![Primitive::Quad(opaque(17., 10.))],
            );
            scene.insert_primitive(tile_shadow(17.));
        }));
    }

    #[test]
    fn a_glass_whose_corners_reach_past_a_rounder_knockout_keeps_it_frost() {
        let backed = |glass_radius: f32, knockout_radius: f32| {
            let mut scene = Scene::default();
            scene.push_group(0.5);
            scene.insert_primitive(opaque(0., 40.));
            scene.insert_primitive(crate::Shadow {
                shape_corner_radii: crate::Corners::all(ScaledPixels(knockout_radius)),
                ..tile_shadow(5.)
            });
            scene.insert_liquid_glass_with_fallback(
                LiquidGlassRegion {
                    alpha: 0.6,
                    corner_radius: ScaledPixels(glass_radius),
                    ..glass(5.)
                },
                vec![Primitive::Quad(opaque(5., 10.))],
            );
            scene.pop_group();
            scene.finish();
            scene.lifted_glass_backing(7).is_some()
        };
        assert!(backed(4., 4.));
        assert!(backed(5., 4.));
        assert!(!backed(3., 4.));
        assert!(!backed(0., 0.5));
    }

    #[test]
    fn a_native_layer_between_the_plate_and_the_glass_keeps_it_frost() {
        assert!(!backed_tile_after(&|scene| {
            scene.insert_liquid_glass_with_fallback(
                LiquidGlassRegion {
                    id: 8,
                    alpha: 0.6,
                    ..glass(8.)
                },
                vec![Primitive::Quad(opaque(8., 10.))],
            );
        }));
        assert!(!backed_tile_after(&|scene| {
            scene.insert_primitive(PaintNativeView::new(
                NativeViewId::for_test(3),
                HitboxId::placeholder(),
                square(0., 40.),
                ContentMask {
                    bounds: square(0., 40.),
                },
                Hsla::default(),
            ));
        }));
    }

    #[test]
    fn a_glass_with_no_paint_of_its_own_group_beneath_it_is_frost_over_a_fading_card() {
        let mut nested = Scene::default();
        nested.push_group(0.5);
        nested.insert_primitive(opaque(0., 40.));
        nested.push_group(0.5);
        nested.insert_liquid_glass_with_fallback(glass(5.), vec![Primitive::Quad(opaque(5., 10.))]);
        nested.pop_group();
        nested.pop_group();
        nested.finish();
        assert!(nested.liquid_glass_regions.is_empty());
    }

    #[test]
    fn a_glass_alone_in_its_fading_group_stays_native() {
        let mut scene = Scene::default();
        scene.insert_primitive(opaque(0., 40.));
        scene.push_group(0.5);
        scene.insert_liquid_glass_with_fallback(glass(5.), vec![Primitive::Quad(opaque(5., 10.))]);
        scene.insert_primitive(opaque(30., 10.));
        scene.pop_group();
        scene.finish();
        assert_eq!(scene.liquid_glass_regions.len(), 1);
        assert_eq!(scene.liquid_glass_regions[0].alpha, 0.5);
    }

    fn quad_at(x: f32, y: f32, width: f32, height: f32, color: Hsla) -> crate::Quad {
        let bounds = Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(y)),
            size: size(ScaledPixels(width), ScaledPixels(height)),
        };
        crate::Quad {
            bounds,
            content_mask: ContentMask { bounds },
            background: color.into(),
            ..Default::default()
        }
    }

    fn rounded_glass() -> LiquidGlassRegion {
        LiquidGlassRegion {
            corner_radius: ScaledPixels(5.),
            ..glass(10.)
        }
    }

    fn lifted_with(glass: LiquidGlassRegion, paint: impl Fn(&mut Scene)) -> bool {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        paint(&mut scene);
        scene.insert_liquid_glass_with_fallback(
            glass,
            vec![Primitive::Quad(quad_at(
                glass.bounds.origin.x.0,
                glass.bounds.origin.y.0,
                glass.bounds.size.width.0,
                glass.bounds.size.height.0,
                crate::red(),
            ))],
        );
        scene.pop_group();
        scene.finish();
        scene
            .liquid_glass_regions
            .iter()
            .any(|region| region.id == 7)
    }

    fn lifted_after(paint: impl Fn(&mut Scene)) -> bool {
        lifted_with(rounded_glass(), paint)
    }

    fn glass_in(x: f32, y: f32, width: f32, height: f32) -> LiquidGlassRegion {
        let bounds = Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(y)),
            size: size(ScaledPixels(width), ScaledPixels(height)),
        };
        LiquidGlassRegion {
            bounds,
            content_mask: bounds,
            ..glass(0.)
        }
    }

    fn tip_glass() -> LiquidGlassRegion {
        LiquidGlassRegion {
            triangle: Some([[0.5, 0.], [1., 1.], [0., 1.]]),
            ..glass(10.)
        }
    }

    fn upper_left_half(scene: &mut Scene) {
        let mut half = crate::PathBuilder::fill();
        half.move_to(point(px(0.), px(0.)));
        half.line_to(point(px(200.), px(0.)));
        half.line_to(point(px(0.), px(200.)));
        half.close();
        let mask = ContentMask {
            bounds: Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(400.), px(400.)),
            },
        };
        scene.insert_primitive(crate::PaintedPath::new(
            half.build().expect("a triangle"),
            1.,
            mask,
            crate::red().into(),
        ));
    }

    fn translucent() -> Hsla {
        crate::red().opacity(0.5)
    }

    fn rounded_card(scene: &mut Scene) {
        scene.insert_primitive(crate::Quad {
            corner_radii: crate::Corners::all(ScaledPixels(20.)),
            ..quad_at(0., 0., 40., 40., translucent())
        });
    }

    #[test]
    fn paint_on_a_round_rim_or_a_triangle_tip_frosts_the_glass() {
        let rim = || quad_at(14., 0., 2., 1., crate::red());
        assert!(!lifted_after(|scene| scene.insert_primitive(rim())));
        assert!(!lifted_with(tip_glass(), |scene| {
            scene.insert_primitive(rim())
        }));
        assert!(lifted_with(tip_glass(), |scene| {
            scene.insert_primitive(quad_at(10., 0., 2., 1., crate::red()))
        }));
    }

    #[test]
    fn a_glass_in_the_empty_part_of_a_path_or_rounded_quad_stays_native() {
        assert!(lifted_with(glass_in(170., 170., 15., 15.), upper_left_half));
        assert!(!lifted_with(glass_in(20., 20., 10., 10.), upper_left_half));
        assert!(lifted_with(glass_in(0., 0., 3., 3.), rounded_card));
        assert!(!lifted_with(glass_in(18., 18., 4., 4.), rounded_card));
    }

    #[test]
    fn a_sprite_that_animates_under_a_fading_glass_frosts_it() {
        let clip = square(0., 40.);
        let sprite = crate::MonochromeSprite {
            order: 0,
            animation: crate::scene::SpriteAnimationId::NONE,
            tile: crate::AtlasTile {
                texture_id: crate::AtlasTextureId {
                    index: 0,
                    kind: crate::AtlasTextureKind::Monochrome,
                },
                tile_id: crate::TileId(0),
                padding: 0,
                bounds: Bounds {
                    origin: point(crate::DevicePixels(0), crate::DevicePixels(0)),
                    size: size(crate::DevicePixels(4), crate::DevicePixels(4)),
                },
            },
            bounds: square(0., 4.),
            content_mask: ContentMask { bounds: clip },
            color: crate::red(),
            transformation: crate::TransformationMatrix::unit(),
        };
        let lifted = |animated: bool| {
            lifted_with(glass(25.), |scene| {
                if animated {
                    let slide = crate::TimedTransformation::new(std::time::Duration::from_secs(1))
                        .to(crate::Transformation::translate(point(px(25.), px(0.))));
                    scene.insert_animated_sprite(
                        sprite,
                        crate::SpriteAnimation::new(slide, point(px(2.), px(2.)), 1.),
                    );
                } else {
                    scene.insert_primitive(sprite);
                }
            })
        };
        assert!(
            lifted(false),
            "a still sprite beside the glass leaves it native"
        );
        assert!(
            !lifted(true),
            "a sprite that can slide anywhere in its clip may end under the glass"
        );
    }

    fn insert_path(scene: &mut Scene, rule: crate::FillRule, contours: &[&[(f32, f32)]]) {
        let mut builder =
            crate::PathBuilder::fill().with_style(crate::PathStyle::Fill(crate::FillOptions {
                fill_rule: rule,
            }));
        for contour in contours {
            let [first, rest @ ..] = *contour else {
                continue;
            };
            builder.move_to(point(px(first.0), px(first.1)));
            for (x, y) in rest {
                builder.line_to(point(px(*x), px(*y)));
            }
            builder.close();
        }
        let mask = ContentMask {
            bounds: Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(4000.), px(4000.)),
            },
        };
        scene.insert_primitive(crate::PaintedPath::new(
            builder.build().expect("a path"),
            1.,
            mask,
            crate::red().into(),
        ));
    }

    #[test]
    fn a_path_in_a_round_glass_corner_cutout_leaves_it_native() {
        let circle = LiquidGlassRegion {
            corner_radius: ScaledPixels(50.),
            ..glass_in(0., 0., 100., 100.)
        };
        assert!(lifted_with(circle, |scene| insert_path(
            scene,
            crate::FillRule::NonZero,
            &[&[(0., 0.), (20., 0.), (0., 20.)]],
        )));
        assert!(!lifted_with(circle, |scene| insert_path(
            scene,
            crate::FillRule::NonZero,
            &[&[(40., 40.), (60., 40.), (40., 60.)]],
        )));
    }

    #[test]
    fn contours_whose_fills_cancel_leave_a_fading_glass_native() {
        let square = |x: f32| [(x, 0.), (x + 40., 0.), (x + 40., 40.), (x, 40.)];
        let reversed = |x: f32| [(x, 0.), (x, 40.), (x + 40., 40.), (x + 40., 0.)];
        let over_cancelled = glass_in(10., 10., 20., 20.);
        let over_kept = glass_in(110., 10., 20., 20.);
        let even_odd = |scene: &mut Scene| {
            insert_path(
                scene,
                crate::FillRule::EvenOdd,
                &[&square(0.), &square(0.), &square(100.)],
            )
        };
        let nonzero = |scene: &mut Scene| {
            insert_path(
                scene,
                crate::FillRule::NonZero,
                &[&square(0.), &reversed(0.), &square(100.)],
            )
        };
        assert!(lifted_with(over_cancelled, even_odd));
        assert!(!lifted_with(over_kept, even_odd));
        assert!(lifted_with(over_cancelled, nonzero));
        assert!(!lifted_with(over_kept, nonzero));
    }

    #[test]
    fn a_glass_in_a_rounded_borders_opening_stays_native() {
        let ring = |scene: &mut Scene| {
            scene.insert_primitive(crate::Quad {
                border_color: crate::red(),
                border_widths: crate::Edges::all(ScaledPixels(10.)),
                corner_radii: crate::Corners::all(ScaledPixels(40.)),
                ..quad_at(0., 0., 100., 100., Hsla::transparent_black())
            })
        };
        assert!(lifted_with(glass_in(20., 20., 1., 1.), ring));
        assert!(!lifted_with(glass_in(4., 50., 2., 2.), ring));
    }

    #[test]
    fn a_path_covering_part_of_a_glass_pixel_frosts_it() {
        assert!(!lifted_with(
            glass_in(10., 0., 1., 1.),
            |scene| insert_path(
                scene,
                crate::FillRule::NonZero,
                &[&[(0., 0.), (12., 0.), (0., 2.)]],
            )
        ));
        assert!(!lifted_with(glass_in(0., 0., 100., 100.), |scene| {
            insert_path(
                scene,
                crate::FillRule::NonZero,
                &[&[(10., 10.1), (90., 10.1), (90., 10.3), (10., 10.3)]],
            )
        }));
    }

    fn bordered(radius: f32, widths: crate::Edges<ScaledPixels>) -> crate::Quad {
        crate::Quad {
            border_color: crate::red(),
            border_widths: widths,
            corner_radii: crate::Corners::all(ScaledPixels(radius)),
            ..quad_at(0., 0., 100., 100., Hsla::transparent_black())
        }
    }

    #[test]
    fn a_border_opening_is_the_one_metal_draws() {
        let even = crate::Edges::all(ScaledPixels(10.));
        assert!(!lifted_with(glass_in(23., 23., 1., 1.), |scene| {
            scene.insert_primitive(bordered(70., even))
        }));
        let wide_left = crate::Edges {
            left: ScaledPixels(60.),
            ..even
        };
        assert!(lifted_with(glass_in(55., 49., 1., 1.), |scene| {
            scene.insert_primitive(bordered(40., wide_left))
        }));
        let round = LiquidGlassRegion {
            corner_radius: ScaledPixels(9.),
            ..glass_in(17., 17., 18., 18.)
        };
        assert!(lifted_with(round, |scene| {
            scene.insert_primitive(bordered(40., even))
        }));
    }

    #[test]
    fn only_a_fading_group_trades_its_glass_for_frost() {
        let lifted = |alphas: &[f32]| {
            let mut scene = Scene::default();
            for alpha in alphas {
                scene.push_group(*alpha);
            }
            scene.insert_primitive(quad_at(0., 0., 40., 10., translucent()));
            scene.insert_liquid_glass_with_fallback(
                glass(5.),
                vec![Primitive::Quad(opaque(5., 10.))],
            );
            for _ in alphas {
                scene.pop_group();
            }
            scene.finish();
            scene
                .liquid_glass_regions
                .iter()
                .any(|region| region.id == 7)
        };
        assert!(lifted(&[1.]));
        assert!(!lifted(&[0.5, 1.]));
    }

    #[test]
    fn a_sprite_that_animates_from_no_alpha_never_frosts_the_glass() {
        let sprite = crate::MonochromeSprite {
            order: 0,
            animation: crate::scene::SpriteAnimationId::NONE,
            tile: crate::AtlasTile {
                texture_id: crate::AtlasTextureId {
                    index: 0,
                    kind: crate::AtlasTextureKind::Monochrome,
                },
                tile_id: crate::TileId(0),
                padding: 0,
                bounds: Bounds {
                    origin: point(crate::DevicePixels(0), crate::DevicePixels(0)),
                    size: size(crate::DevicePixels(4), crate::DevicePixels(4)),
                },
            },
            bounds: square(0., 4.),
            content_mask: ContentMask {
                bounds: square(0., 40.),
            },
            color: Hsla::transparent_black(),
            transformation: crate::TransformationMatrix::unit(),
        };
        assert!(lifted_with(glass(25.), |scene| {
            let slide = crate::TimedTransformation::new(std::time::Duration::from_secs(1))
                .to(crate::Transformation::translate(point(px(25.), px(0.))));
            scene.insert_animated_sprite(
                sprite,
                crate::SpriteAnimation::new(slide, point(px(2.), px(2.)), 1.),
            );
        }));
    }

    fn knocked_out_shadow() -> crate::Shadow {
        let around = Bounds {
            origin: point(ScaledPixels(0.), ScaledPixels(0.)),
            size: size(ScaledPixels(60.), ScaledPixels(60.)),
        };
        let shape = Bounds {
            origin: point(ScaledPixels(10.), ScaledPixels(10.)),
            size: size(ScaledPixels(40.), ScaledPixels(40.)),
        };
        let still = 32768u32;
        crate::Shadow {
            order: 0,
            blur_radius: ScaledPixels(5.),
            bounds: around,
            corner_radii: crate::Corners::default(),
            content_mask: ContentMask { bounds: around },
            color: crate::red(),
            shape_bounds: shape,
            shape_corner_radii: crate::Corners::default(),
            inset: false.into(),
            knockout: still | (still << 16),
        }
    }

    #[test]
    fn an_outside_only_shadow_tail_never_trades_glass_for_frost() {
        assert!(lifted_with(glass_in(20., 20., 10., 10.), |scene| {
            scene.insert_primitive(knocked_out_shadow())
        }));
        assert!(lifted_with(glass_in(5., 20., 10., 10.), |scene| {
            scene.insert_primitive(knocked_out_shadow())
        }));
        assert!(!lifted_with(glass_in(5., 20., 10., 10.), |scene| {
            scene.insert_primitive(crate::Shadow {
                knockout: 0,
                ..knocked_out_shadow()
            })
        }));
    }

    #[test]
    fn exact_shapes_decide_slivers_masks_and_edges() {
        assert!(lifted_with(glass_in(14., 0., 1., 0.25), rounded_card));
        assert!(lifted_with(glass_in(5., 20., 25., 10.), |scene| {
            let mut masked = bordered(0., crate::Edges::all(ScaledPixels(10.)));
            masked.content_mask = ContentMask {
                bounds: Bounds::from_corners(
                    point(ScaledPixels(15.), ScaledPixels(0.)),
                    point(ScaledPixels(100.), ScaledPixels(100.)),
                ),
            };
            scene.insert_primitive(masked)
        }));
        let triangle = |scene: &mut Scene| {
            insert_path(
                scene,
                crate::FillRule::NonZero,
                &[&[(0., 0.), (10.25, 0.), (0., 10.25)]],
            )
        };
        assert!(!lifted_with(glass_in(10., 0., 1., 10.), triangle));
        assert!(lifted_with(glass_in(10.25, 0., 1., 10.), triangle));
    }

    #[test]
    fn far_coordinates_still_finish_the_overlap_check() {
        let far = 16_777_216.;
        assert!(!lifted_with(glass_in(10., far + 10., 20., 20.), |scene| {
            scene.insert_primitive(crate::Quad {
                corner_radii: crate::Corners::all(ScaledPixels(20.)),
                ..quad_at(0., far, 40., 40., translucent())
            })
        }));
    }

    #[test]
    fn a_path_entering_the_glass_between_its_endpoints_frosts_it() {
        assert!(!lifted_with(glass_in(1980., 0., 20., 10.), |scene| {
            insert_path(
                scene,
                crate::FillRule::NonZero,
                &[&[(0., 0.), (2000., 0.), (0., 10.)]],
            )
        }));
    }

    #[test]
    fn a_path_too_costly_to_trace_frosts_the_glass_without_tracing_it() {
        let zigzag = (0..2000)
            .map(|index| ((index % 2) as f32 * 10., index as f32 * 0.05))
            .chain([(100., 100.), (100., 0.)])
            .collect::<Vec<_>>();
        assert!(!lifted_with(glass_in(0., 0., 100., 100.), |scene| {
            insert_path(scene, crate::FillRule::EvenOdd, &[&zigzag[..], &zigzag[..]])
        }));
    }

    #[test]
    fn a_dashed_border_leaves_its_gaps_clear() {
        let dashed = |scene: &mut Scene| {
            scene.insert_primitive(crate::Quad {
                border_style: crate::BorderStyle::Dashed,
                ..bordered(0., crate::Edges::all(ScaledPixels(4.)))
            })
        };
        assert!(lifted_with(glass_in(10., 1., 1., 1.), dashed));
        assert!(!lifted_with(glass_in(3., 1., 1., 1.), dashed));
    }

    #[test]
    fn a_thin_overlap_with_a_triangle_glass_does_not_depend_on_where_it_sits() {
        for x in [0., 4096.] {
            let tip = LiquidGlassRegion {
                triangle: Some([[0., 0.], [1., 0.], [0., 1.]]),
                ..glass_in(x, 0., 1., 1000.)
            };
            assert!(
                !lifted_with(tip, |scene| {
                    scene.insert_primitive(quad_at(x + 0.96, 0., 0.04, 1., crate::red()))
                }),
                "at x = {x}"
            );
        }
    }

    #[test]
    fn a_long_dashed_border_counts_the_dashes_under_the_glass() {
        let scrolled = |scene: &mut Scene| {
            scene.insert_primitive(crate::Quad {
                border_style: crate::BorderStyle::Dashed,
                border_color: crate::red(),
                border_widths: crate::Edges::all(ScaledPixels(1.)),
                ..quad_at(-15000., 0., 20000., 100., Hsla::transparent_black())
            })
        };
        assert!(!lifted_with(glass_in(1., 0., 1., 1.), scrolled));
    }

    fn dashed_ring(x: f32, y: f32, width: f32, height: f32) -> crate::Quad {
        crate::Quad {
            border_style: crate::BorderStyle::Dashed,
            border_color: crate::red(),
            border_widths: crate::Edges::all(ScaledPixels(1.)),
            ..quad_at(x, y, width, height, Hsla::transparent_black())
        }
    }

    #[test]
    fn a_tall_dashed_border_counts_the_dashes_its_mask_shows() {
        assert!(!lifted_with(glass_in(0., -14999., 1., 15000.), |scene| {
            let mut tall = dashed_ring(0., -14999.515625, 100., 20000.);
            tall.content_mask = ContentMask {
                bounds: Bounds::from_corners(
                    point(ScaledPixels(0.), ScaledPixels(-0.25)),
                    point(ScaledPixels(100.), ScaledPixels(0.515625)),
                ),
            };
            scene.insert_primitive(tall)
        }));
    }

    #[test]
    fn dashes_too_far_out_to_place_exactly_count_as_solid() {
        assert!(!lifted_with(glass_in(5., 0., 1., 1.), |scene| {
            scene.insert_primitive(dashed_ring(-10_000_000., 0., 20_000_000., 100.))
        }));
    }

    #[test]
    fn a_glass_inserted_while_its_layer_is_still_queued_sees_the_paint_before_it() {
        let lifted = |paint: crate::Quad| {
            let mut scene = Scene::default();
            scene.push_group(0.5);
            scene.push_layer(Bounds::default());
            scene.insert_primitive(paint);
            scene.insert_liquid_glass_with_fallback(
                rounded_glass(),
                vec![Primitive::Quad(opaque(10., 10.))],
            );
            scene.pop_layer();
            scene.pop_group();
            scene.finish();
            scene
                .liquid_glass_regions
                .iter()
                .any(|region| region.id == 7)
        };
        assert!(!lifted(quad_at(14., 4., 2., 2., crate::red())));
        assert!(lifted(quad_at(10., 0., 1., 1., crate::red())));
    }

    #[test]
    fn paint_the_glass_shape_never_reaches_leaves_a_fading_glass_native() {
        let corner = || quad_at(10., 0., 1., 1., crate::red());
        let beside = || quad_at(0., 0., 8., 10., crate::red());
        let clear = || quad_at(10., 0., 10., 10., Hsla::transparent_black());
        assert!(lifted_after(|scene| scene.insert_primitive(corner())));
        assert!(lifted_after(|scene| scene.insert_primitive(beside())));
        assert!(lifted_after(|scene| scene.insert_primitive(clear())));
        assert!(lifted_after(|scene| {
            scene.push_layer(Bounds::default());
            scene.insert_primitive(corner());
            scene.insert_primitive(clear());
            scene.pop_layer();
        }));
        assert!(lifted_after(|scene| {
            scene.push_group(0.5);
            scene.insert_primitive(corner());
            scene.insert_primitive(clear());
            scene.pop_group();
        }));
    }

    #[test]
    fn paint_inside_the_glass_shape_frosts_a_fading_glass_wherever_it_was_queued() {
        let center = || quad_at(14., 4., 2., 2., crate::red());
        assert!(!lifted_after(|scene| scene.insert_primitive(center())));
        assert!(!lifted_after(|scene| {
            scene.push_layer(Bounds::default());
            scene.insert_primitive(center());
            scene.pop_layer();
        }));
        assert!(!lifted_after(|scene| {
            scene.push_group(0.5);
            scene.insert_primitive(center());
            scene.pop_group();
        }));
    }

    #[test]
    fn an_attached_view_keeps_its_place_when_its_group_is_fully_faded() {
        let mut scene = Scene::default();
        scene.push_group(0.);
        scene.insert_primitive(PaintNativeView::new(
            NativeViewId::for_test(6),
            HitboxId::placeholder(),
            square(0., 10.),
            ContentMask {
                bounds: square(0., 10.),
            },
            Hsla::default(),
        ));
        scene.pop_group();
        scene.finish();
        let placed = scene.attached_native_views().collect::<Vec<_>>();
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].opacity, 0.);
    }

    #[test]
    fn a_glass_only_group_keeps_known_coverage_for_a_glass_inside_it() {
        let wide = LiquidGlassRegion {
            id: 11,
            bounds: square(0., 40.),
            content_mask: square(0., 40.),
            ..glass(0.)
        };
        let frosted = frost_or_glass(|scene, fading| {
            scene.push_group(0.5);
            scene.insert_liquid_glass(wide);
            scene.pop_group();
            if fading {
                scene.push_group(0.75);
            }
            faded_glass_with_frost(scene);
            if fading {
                scene.pop_group();
            }
        });
        assert_eq!(frosted, [false, false]);
    }

    #[test]
    fn a_popped_inner_layer_paints_above_a_group_in_its_outer_layer() {
        let frosted = frost_or_glass(|scene, fading| {
            scene.push_layer(Bounds::default());
            scene.push_layer(Bounds::default());
            scene.insert_visual_effect(effect(0.));
            scene.pop_layer();
            if fading {
                scene.push_group(0.75);
            }
            faded_glass_with_frost(scene);
            if fading {
                scene.pop_group();
            }
            scene.pop_layer();
        });
        assert_eq!(frosted, [false, false]);
    }

    #[test]
    fn opaque_paint_over_a_grouped_glass_is_cut_out_of_the_lifted_glass() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_liquid_glass(glass(0.));
        scene.insert_primitive(opaque(0., 5.));
        scene.pop_group();
        scene.finish();
        let placed = scene.liquid_glass_regions[0];
        assert_eq!(scene.native_holes, [(placed.order, square(0., 5.))]);

        let mut nested = Scene::default();
        nested.push_group(0.5);
        nested.push_group(0.5);
        nested.insert_liquid_glass(glass(0.));
        nested.pop_group();
        nested.insert_primitive(opaque(5., 5.));
        nested.pop_group();
        nested.finish();
        let placed = nested.liquid_glass_regions[0];
        assert_eq!(nested.native_holes, [(placed.order, square(5., 5.))]);
    }

    #[test]
    fn rounded_and_gradient_opaque_fills_cut_only_what_they_cover() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_liquid_glass(LiquidGlassRegion {
            bounds: square(0., 40.),
            content_mask: square(0., 40.),
            ..glass(0.)
        });
        scene.insert_primitive(crate::Quad {
            corner_radii: crate::Corners::all(ScaledPixels(2.)),
            ..opaque(0., 10.)
        });
        scene.insert_primitive(crate::Quad {
            background: crate::linear_gradient(
                90.,
                crate::linear_color_stop(crate::red(), 0.),
                crate::linear_color_stop(crate::blue(), 1.),
            ),
            ..opaque(20., 10.)
        });
        scene.pop_group();
        scene.finish();
        let holes = scene
            .native_holes
            .iter()
            .map(|(_, hole)| *hole)
            .collect::<Vec<_>>();
        let band = |x: f32, y: f32, width: f32, height: f32| Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(y)),
            size: size(ScaledPixels(width), ScaledPixels(height)),
        };
        assert_eq!(
            holes,
            [
                band(0., 2., 10., 6.),
                band(2., 0., 6., 10.),
                square(20., 10.)
            ]
        );
    }

    #[test]
    fn a_sprite_animating_under_a_fading_glass_keeps_it_frosted() {
        let sprite = |clip: Bounds<ScaledPixels>| crate::MonochromeSprite {
            order: 0,
            animation: crate::scene::SpriteAnimationId::NONE,
            tile: crate::AtlasTile {
                texture_id: crate::AtlasTextureId {
                    index: 0,
                    kind: crate::AtlasTextureKind::Monochrome,
                },
                tile_id: crate::TileId(0),
                padding: 0,
                bounds: Bounds {
                    origin: point(crate::DevicePixels(0), crate::DevicePixels(0)),
                    size: size(crate::DevicePixels(4), crate::DevicePixels(4)),
                },
            },
            bounds: square(0., 4.),
            content_mask: ContentMask { bounds: clip },
            color: Hsla::default(),
            transformation: crate::TransformationMatrix::unit(),
        };
        let frosted = frost_or_glass(|scene, fading| {
            scene.insert_visual_effect(VisualEffectRegion {
                bounds: square(0., 40.),
                content_mask: square(0., 40.),
                ..effect(0.)
            });
            scene.push_group(0.5);
            let slide = crate::TimedTransformation::new(std::time::Duration::from_secs(1))
                .to(crate::Transformation::translate(point(px(25.), px(0.))));
            scene.insert_animated_sprite(
                sprite(square(0., 40.)),
                crate::SpriteAnimation::new(slide, point(px(2.), px(2.)), 1.),
            );
            scene.pop_group();
            if fading {
                scene.push_group(0.75);
            }
            scene.insert_liquid_glass_with_fallback(
                LiquidGlassRegion {
                    alpha: 0.7,
                    ..glass(25.)
                },
                vec![Primitive::Quad(opaque(25., 10.))],
            );
            if fading {
                scene.pop_group();
            }
        });
        assert_eq!(frosted, [true, true]);
    }

    #[test]
    fn a_group_covers_the_whole_clip_of_an_animated_sprite() {
        let clip = square(0., 40.);
        let sprite = crate::MonochromeSprite {
            order: 0,
            animation: crate::scene::SpriteAnimationId::NONE,
            tile: crate::AtlasTile {
                texture_id: crate::AtlasTextureId {
                    index: 0,
                    kind: crate::AtlasTextureKind::Monochrome,
                },
                tile_id: crate::TileId(0),
                padding: 0,
                bounds: Bounds {
                    origin: point(crate::DevicePixels(0), crate::DevicePixels(0)),
                    size: size(crate::DevicePixels(8), crate::DevicePixels(8)),
                },
            },
            bounds: square(0., 8.),
            content_mask: ContentMask { bounds: clip },
            color: Hsla::default(),
            transformation: crate::TransformationMatrix::unit(),
        };
        let slide = crate::TimedTransformation::new(std::time::Duration::from_secs(1))
            .to(crate::Transformation::translate(point(px(30.), px(0.))));
        let animation = crate::SpriteAnimation::new(slide, point(px(4.), px(4.)), 1.);
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_animated_sprite(sprite, animation);
        scene.pop_group();
        scene.finish();
        assert_eq!(scene.groups[0].bounds, clip);
    }

    #[test]
    fn a_grouped_native_view_stays_behind_a_view_painted_after_the_group() {
        let view = |label: u64, hitbox: HitboxId| {
            PaintNativeView::new(
                NativeViewId::for_test(label),
                hitbox,
                square(0., 10.),
                ContentMask {
                    bounds: square(0., 10.),
                },
                Hsla::default(),
            )
        };
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_primitive(view(1, HitboxId::placeholder()));
        scene.pop_group();
        scene.insert_primitive(view(2, HitboxId::placeholder().next()));
        scene.finish();
        let stacked = scene
            .attached_native_views()
            .map(|native_view| native_view.id)
            .collect::<Vec<_>>();
        assert_eq!(
            stacked,
            [NativeViewId::for_test(1), NativeViewId::for_test(2)]
        );
    }

    #[test]
    fn implicit_native_ids_count_what_an_open_group_holds() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        assert_eq!(scene.visual_effect_count(), 0);
        scene.insert_visual_effect(effect(0.));
        assert_eq!(scene.visual_effect_count(), 1);
        scene.insert_liquid_glass(glass(20.));
        assert_eq!(scene.liquid_glass_count(), 1);
        scene.pop_group();
        scene.finish();
    }

    struct Faded {
        opacity: f32,
    }

    impl Render for Faded {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let fill = |left: f32, color: Hsla| {
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(0.))
                    .w(px(30.))
                    .h(px(20.))
                    .bg(color)
            };
            div().size_full().child(
                div()
                    .opacity(self.opacity)
                    .opacity_group()
                    .size(px(60.))
                    .child(fill(0., crate::red()))
                    .child(fill(15., crate::blue())),
            )
        }
    }

    fn painted(cx: &mut TestAppContext, opacity: f32, composites: bool) -> (usize, Vec<f32>) {
        let window = cx.add_window(|_, _| Faded { opacity });
        cx.test_window(window.into())
            .set_composites_opacity_groups(composites);
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
        window
            .update(cx, |_, window, _| {
                let scene = &window.rendered_frame.scene;
                let mut alphas = scene
                    .quads
                    .iter()
                    .map(|quad| quad.background.solid.a)
                    .collect::<Vec<_>>();
                for group in &scene.groups {
                    alphas.extend(
                        group
                            .content
                            .borrow()
                            .quads
                            .iter()
                            .map(|quad| quad.background.solid.a * group.alpha),
                    );
                }
                (scene.groups.len(), alphas)
            })
            .unwrap()
    }

    #[crate::test]
    fn an_opacity_group_composites_once_only_while_it_fades(cx: &mut TestAppContext) {
        assert_eq!(painted(cx, 0.5, true), (1, vec![0.5, 0.5]));
        assert_eq!(painted(cx, 1., true), (0, vec![1., 1.]));
        assert_eq!(painted(cx, 0.5, false), (0, vec![0.5, 0.5]));
    }

    struct ScrollEdges;

    impl Render for ScrollEdges {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            crate::canvas(
                |_, _, _| (),
                |bounds, _, window, _| {
                    window.with_scroll_blur(bounds, px(16.), px(0.), px(4.), |window| {
                        window.paint_quad(crate::fill(bounds, crate::red()));
                    });
                },
            )
            .size(px(60.))
        }
    }

    #[crate::test]
    fn a_window_without_groups_blurs_the_scrolled_edge_after_its_content(cx: &mut TestAppContext) {
        for composites in [true, false] {
            let window = cx.add_window(|_, _| ScrollEdges);
            cx.test_window(window.into())
                .set_composites_opacity_groups(composites);
            window.update(cx, |_, window, _| window.refresh()).unwrap();
            cx.run_until_parked();
            window
                .update(cx, |_, window, _| {
                    let scale = window.scale_factor();
                    let scene = &window.rendered_frame.scene;
                    let blurs = scene
                        .quads
                        .iter()
                        .map(|quad| quad.background.frame_blur_radius())
                        .collect::<Vec<_>>();
                    if composites {
                        assert_eq!((scene.groups.len(), blurs), (1, vec![]));
                        return;
                    }
                    assert_eq!(
                        (scene.groups.len(), blurs),
                        (0, vec![None, Some(4. * scale)])
                    );
                    let reach = crate::Background::frame_blur_reach(4. * scale);
                    assert_eq!(scene.quads[1].bounds.size.height.0, 16. * scale + reach);
                    assert!(scene.quads[0].order <= scene.quads[1].order);
                })
                .unwrap();
        }
    }

    fn faded_material(scene: &mut Scene, alpha: f32, material: VisualEffectRegion) {
        scene.insert_primitive(opaque(0., 40.));
        scene.push_group(alpha);
        scene.insert_visual_effect(material);
        scene.insert_primitive(opaque(2., 4.));
        scene.pop_group();
    }

    #[test]
    fn a_faded_material_and_its_content_composite_as_one_group() {
        let mut scene = Scene::default();
        faded_material(&mut scene, 0.3, effect(0.));
        scene.finish();
        let composited = scene.composited_groups();
        assert_eq!(composited.len(), 1);
        let group = &composited[0];
        assert_eq!(
            (group.index, group.key, group.effects.clone()),
            (0, 9, vec![9])
        );
        assert_eq!(group.alpha, 0.3);
        assert_eq!(group.bounds, square(0., 10.));
        let placed = &scene.visual_effect_regions[0];
        assert!((placed.alpha - 0.3).abs() < 1e-6);
        assert_eq!(group.alpha_within(placed), 1.);
    }

    #[test]
    fn only_a_fading_group_of_materials_that_nothing_covers_composites() {
        let composited = |build: &dyn Fn(&mut Scene)| {
            let mut scene = Scene::default();
            build(&mut scene);
            scene.finish();
            scene.composited_groups().len()
        };
        assert_eq!(
            composited(&|scene| faded_material(scene, 0.3, effect(0.))),
            1
        );
        assert_eq!(
            composited(&|scene| faded_material(scene, 1., effect(0.))),
            0
        );
        assert_eq!(
            composited(&|scene| faded_material(scene, 0., effect(0.))),
            0
        );
        assert_eq!(composited(&|scene| overlapping_group(scene, 0.5)), 0);
        let within = VisualEffectRegion {
            blending: crate::VisualEffectBlending::WithinWindow,
            ..effect(0.)
        };
        assert_eq!(
            composited(&|scene| faded_material(scene, 0.3, within.clone())),
            0
        );
        assert_eq!(
            composited(&|scene| {
                faded_material(scene, 0.3, effect(0.));
                scene.insert_primitive(opaque(8., 4.));
            }),
            0
        );
        assert_eq!(
            composited(&|scene| {
                faded_material(scene, 0.3, effect(0.));
                scene.insert_primitive(opaque(20., 4.));
            }),
            1
        );
        assert_eq!(
            composited(&|scene| {
                scene.push_group(0.3);
                scene.insert_visual_effect(effect(0.));
                scene.insert_liquid_glass(glass(2.));
                scene.pop_group();
            }),
            0
        );
        let translucent = VisualEffectRegion {
            alpha: 0.5,
            ..effect(0.)
        };
        assert_eq!(
            composited(&|scene| faded_material(scene, 0.3, translucent.clone())),
            0
        );
        assert_eq!(
            composited(&|scene| {
                scene.push_group(0.3);
                scene.insert_visual_effect(effect(0.));
                scene.insert_visual_effect(VisualEffectRegion {
                    id: 10,
                    ..effect(4.)
                });
                scene.pop_group();
            }),
            0
        );
        assert_eq!(
            composited(&|scene| {
                scene.push_group(0.3);
                scene.insert_visual_effect(effect(0.));
                scene.pop_group();
                scene.push_group(0.3);
                scene.insert_visual_effect(VisualEffectRegion {
                    bounds: square(30., 5.),
                    content_mask: square(30., 5.),
                    ..effect(0.)
                });
                scene.pop_group();
            }),
            0
        );
    }

    #[test]
    fn a_fading_group_painted_over_by_a_later_group_stays_in_the_window_layer() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_visual_effect(effect(0.));
        scene.insert_primitive(opaque(2., 4.));
        scene.pop_group();
        scene.push_group(0.75);
        scene.insert_primitive(opaque(5., 4.));
        scene.pop_group();
        scene.finish();
        let keys = scene
            .composited_groups()
            .iter()
            .map(|group| group.key)
            .collect::<Vec<_>>();
        assert!(
            !keys.contains(&9),
            "the earlier group is covered by the later one, so it cannot be lifted above the window layer: {keys:?}"
        );
    }

    #[test]
    fn a_material_whose_id_shows_elsewhere_in_the_scene_does_not_composite() {
        let mut scene = Scene::default();
        scene.insert_visual_effect(VisualEffectRegion {
            bounds: square(30., 5.),
            content_mask: square(30., 5.),
            ..effect(0.)
        });
        faded_material(&mut scene, 0.3, effect(0.));
        scene.finish();
        assert!(scene.composited_groups().is_empty());
    }

    struct FadingGlass(bool);

    impl Render for FadingGlass {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let button = || {
                div()
                    .size(px(12.))
                    .opacity(if self.0 { 0.5 } else { 1. })
                    .glass_surface(crate::GlassSurfaceStyle::default())
            };
            div().size_full().opacity_group().opacity(0.5).child(
                div()
                    .size_full()
                    .opacity_group()
                    .opacity(if self.0 { 0.25 } else { 1. })
                    .child(button())
                    .child(button()),
            )
        }
    }

    #[crate::test]
    fn sibling_glass_surfaces_fade_with_each_enclosing_opacity_group(cx: &mut TestAppContext) {
        for (nested, expected) in [(false, 0.5), (true, 0.0625)] {
            let window = cx.add_window(|_, _| FadingGlass(nested));
            let platform = cx.test_window(window.into());
            platform.set_composites_opacity_groups(true);
            platform.set_composites_liquid_glass(true);
            window
                .update(cx, |_, window, _| {
                    window
                        .set_background_appearance(crate::WindowBackgroundAppearance::LiquidGlass);
                    window.refresh();
                })
                .unwrap();
            cx.run_until_parked();
            window
                .update(cx, |_, window, _| {
                    let layers = window.rendered_frame.scene.composited_groups();
                    assert_eq!(layers.len(), 2);
                    assert!(
                        layers
                            .iter()
                            .all(|layer| layer.glass.is_some() && layer.alpha == expected)
                    );
                })
                .unwrap();
        }
    }

    #[test]
    fn a_fading_surface_keeps_earlier_paint_below_and_later_paint_above() {
        let mut scene = Scene::default();
        scene.push_group(0.5);
        scene.insert_primitive(opaque(0., 40.));
        scene.push_group(0.25);
        scene.insert_primitive(opaque(1., 30.));
        scene.push_glass_surface(
            NativeGlassSurface {
                id: 7,
                bounds: square(0., 40.),
                content_mask: square(0., 40.),
                corner_radius: ScaledPixels(4.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            },
            0.5,
        );
        scene.pop_group();
        scene.insert_primitive(opaque(2., 10.));
        scene.pop_group();
        scene.insert_primitive(opaque(3., 10.));
        scene.pop_group();
        scene.insert_primitive(opaque(4., 10.));
        scene.finish();
        let layers = scene.composited_groups();
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].alpha, 0.0625);
        let base = scene.groups[0].content.borrow();
        assert_eq!(scene.groups[0].alpha, 0.5);
        assert_eq!(base.quads[0].bounds, square(0., 40.));
        assert_eq!(base.groups[0].alpha, 0.25);
        assert_eq!(
            base.groups[0].content.borrow().quads[0].bounds,
            square(1., 30.)
        );
        let upper = scene.groups[layers[1].index].content.borrow();
        assert_eq!(upper.quads[0].bounds, square(4., 10.));
        assert_eq!(upper.groups[0].alpha, 0.5);
        let outer = upper.groups[0].content.borrow();
        assert_eq!(outer.quads[0].bounds, square(3., 10.));
        assert_eq!(outer.groups[0].alpha, 0.25);
        assert_eq!(
            outer.groups[0].content.borrow().quads[0].bounds,
            square(2., 10.)
        );
    }

    #[test]
    fn a_glass_surface_lifts_its_content_into_its_own_glass_layer_at_its_bounds() {
        let surface = NativeGlassSurface {
            id: 11,
            bounds: square(0., 60.),
            content_mask: square(0., 60.),
            corner_radius: ScaledPixels(12.),
            style: LiquidGlassStyle::Regular,
            tint: None,
        };
        let tile = LiquidGlassRegion {
            alpha: 0.4,
            ..glass(20.)
        };
        let mut scene = Scene::default();
        scene.insert_primitive(opaque(0., 80.));
        scene.push_glass_surface(surface, 0.5);
        scene.insert_liquid_glass(tile.clone());
        scene.insert_primitive(opaque(10., 5.));
        scene.pop_group();
        scene.finish();
        let lifted = scene.composited_groups();
        assert_eq!(lifted.len(), 1);
        assert_eq!(
            (lifted[0].key, lifted[0].bounds, lifted[0].alpha),
            (11, square(0., 60.), 0.5),
            "the surface fades as one native layer at its own bounds"
        );
        assert_eq!(lifted[0].glass, Some(surface));
        assert_eq!(
            lifted[0]
                .glass_children
                .iter()
                .map(|child| (child.id, child.bounds, child.alpha))
                .collect::<Vec<_>>(),
            vec![(tile.id, tile.bounds, 0.4)],
            "glass painted on the surface rides on it, unfaded, since the surface fades it"
        );
        assert_eq!(
            scene.quads.len(),
            1,
            "the surface's content stays out of L0"
        );
        assert!(scene.liquid_glass_regions.is_empty());
        assert!(
            scene.native_views.is_empty(),
            "no glass sits under the Metal layer"
        );
    }

    #[test]
    fn glass_lifts_only_later_overlapping_paint_even_in_a_shared_layer() {
        let mut scene = Scene::default();
        scene.push_layer(square(0., 100.));
        scene.insert_primitive(opaque(10., 20.));
        scene.push_glass_surface(
            NativeGlassSurface {
                id: 7,
                bounds: square(10., 50.),
                content_mask: square(10., 50.),
                corner_radius: ScaledPixels(4.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            },
            1.,
        );
        scene.pop_group();
        scene.insert_primitive(opaque(20., 5.));
        scene.insert_primitive(opaque(55., 10.));
        scene.insert_primitive(opaque(80., 10.));
        scene.pop_layer();
        scene.finish();
        let layers = scene.composited_groups();
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].glass.unwrap().id, 7);
        assert!(layers[1].glass.is_none());
        assert_eq!(layers[1].bounds, square(20., 40.));
        let upper = scene.groups[layers[1].index].content.borrow();
        assert_eq!(upper.quads[1].content_mask.bounds, square(55., 5.));
        assert_eq!(scene.quads[1].content_mask.bounds, square(60., 5.));
        assert_eq!(
            upper
                .quads
                .iter()
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>(),
            [square(20., 5.), square(55., 10.)]
        );
        assert_eq!(
            scene
                .quads
                .iter()
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>(),
            [square(10., 20.), square(55., 10.), square(80., 10.)]
        );
    }

    #[test]
    fn a_large_overlay_is_split_across_stacked_glass_in_draw_order() {
        let mut scene = Scene::default();
        for (id, x) in [(1, 10.), (2, 30.)] {
            scene.push_glass_surface(
                NativeGlassSurface {
                    id,
                    bounds: square(x, 40.),
                    content_mask: square(x, 40.),
                    corner_radius: ScaledPixels(4.),
                    style: LiquidGlassStyle::Regular,
                    tint: None,
                },
                1.,
            );
            scene.pop_group();
        }
        scene.push_group(0.5);
        scene.insert_primitive(opaque(0., 500.));
        scene.pop_group();
        scene.finish();
        let layers = scene.composited_groups();
        assert_eq!(layers.len(), 4);
        assert_eq!(layers[0].glass.unwrap().id, 1);
        assert_eq!(layers[1].bounds, square(10., 20.));
        assert_eq!(layers[2].glass.unwrap().id, 2);
        assert_eq!(layers[3].bounds, square(30., 40.));
        for layer in [&layers[1], &layers[3]] {
            let upper = scene.groups[layer.index].content.borrow();
            assert_eq!(upper.groups[0].bounds, layer.bounds);
            assert_eq!(upper.groups[0].alpha, 0.5);
        }
    }

    #[test]
    fn glass_surface_clips_to_its_content_mask() {
        let mut scene = Scene::default();
        scene.push_glass_surface(
            NativeGlassSurface {
                id: 19,
                bounds: square(10., 80.),
                content_mask: square(30., 40.),
                corner_radius: ScaledPixels(12.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            },
            1.,
        );
        scene.pop_group();
        scene.finish();
        let layers = scene.composited_groups();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].bounds, square(30., 40.));
    }

    #[test]
    fn fading_glass_occluders_keep_the_surface_until_the_overlay_is_opaque() {
        for kind in ["glass", "triangle", "effect", "view"] {
            for alpha in [0., 0.01, 0.5, 0.99, 1.] {
                let mut scene = Scene::default();
                scene.push_glass_surface(
                    NativeGlassSurface {
                        id: 41,
                        bounds: square(0., 10.),
                        content_mask: square(0., 10.),
                        corner_radius: ScaledPixels(0.),
                        style: LiquidGlassStyle::Regular,
                        tint: None,
                    },
                    1.,
                );
                scene.insert_primitive(opaque(0., 10.));
                scene.pop_group();
                scene.push_group(alpha);
                match kind {
                    "glass" => scene.insert_liquid_glass(glass(0.)),
                    "triangle" => scene.insert_liquid_glass(LiquidGlassRegion {
                        triangle: Some([[0., 0.], [1., 0.], [0.5, 1.]]),
                        ..glass_in(-20., -10., 50., 50.)
                    }),
                    "effect" => scene.insert_visual_effect(effect(0.)),
                    _ => scene.insert_primitive(PaintNativeView::new(
                        NativeViewId::for_test(7),
                        HitboxId::placeholder(),
                        square(0., 10.),
                        ContentMask {
                            bounds: square(0., 10.),
                        },
                        crate::Hsla::default(),
                    )),
                }
                scene.insert_primitive(opaque(2., 4.));
                scene.pop_group();
                scene.finish();
                let layers = scene.composited_groups();
                let lower = layers.iter().find(|layer| layer.key == 41);
                assert_eq!(lower.is_some(), alpha < 1., "{kind}, alpha={alpha}");
                if alpha > 0. && alpha < 1. {
                    assert_eq!(layers[0].key, 41);
                    assert_eq!(layers[0].holes.len(), 1);
                    assert_eq!(layers[0].holes[0].alpha, alpha);
                    assert_eq!(layers[1].key, !41u64);
                }
            }
        }
    }

    #[test]
    fn native_glass_surface_covered_by_higher_order_native_overlays_is_occluded() {
        for kind in ["liquid_glass", "visual_effect", "native_view"] {
            let mut scene = Scene::default();
            scene.push_glass_surface(
                NativeGlassSurface {
                    id: 41,
                    bounds: square(40., 40.),
                    content_mask: square(40., 40.),
                    corner_radius: ScaledPixels(8.),
                    style: LiquidGlassStyle::Regular,
                    tint: None,
                },
                1.,
            );
            scene.insert_primitive(opaque(40., 40.));
            scene.pop_group();
            let cover = square(20., 80.);
            match kind {
                "liquid_glass" => scene.insert_liquid_glass(LiquidGlassRegion {
                    id: 99,
                    order: 0,
                    bounds: cover,
                    content_mask: cover,
                    corner_radius: ScaledPixels(8.),
                    tint: None,
                    style: LiquidGlassStyle::Regular,
                    group_id: None,
                    alpha: 1.,
                    triangle: None,
                }),
                "visual_effect" => scene.insert_visual_effect(VisualEffectRegion {
                    id: 99,
                    order: 0,
                    bounds: cover,
                    content_mask: cover,
                    corner_radii: Corners::all(ScaledPixels(8.)),
                    continuous: true,
                    material: crate::VisualEffectMaterial::Popover,
                    blending: crate::VisualEffectBlending::WithinWindow,
                    state: crate::VisualEffectState::Active,
                    emphasized: false,
                    appearance: crate::BackdropAppearance::Dark,
                    layers: None,
                    alpha: 1.,
                    triangle: None,
                }),
                _ => scene.insert_primitive(PaintNativeView::new(
                    NativeViewId::for_test(7),
                    HitboxId::placeholder(),
                    cover,
                    ContentMask { bounds: cover },
                    crate::Hsla::default(),
                )),
            }
            scene.insert_primitive(opaque(30., 60.));
            scene.finish();
            assert!(
                scene.composited_groups().is_empty(),
                "{kind} covering the full surface must occlude it and skip upper lifting"
            );
        }
    }

    #[test]
    fn native_glass_surface_partially_covered_records_holes_and_ignores_lower_overlays() {
        let mut scene = Scene::default();
        let rect = |x: f32, y: f32, w: f32, h: f32| Bounds {
            origin: crate::point(ScaledPixels(x), ScaledPixels(y)),
            size: crate::size(ScaledPixels(w), ScaledPixels(h)),
        };
        let lower = rect(0., 0., 120., 120.);
        scene.insert_liquid_glass(LiquidGlassRegion {
            id: 1,
            order: 0,
            bounds: lower,
            content_mask: lower,
            corner_radius: ScaledPixels(4.),
            tint: None,
            style: LiquidGlassStyle::Regular,
            group_id: None,
            alpha: 1.,
            triangle: None,
        });
        let surface_bounds = rect(20., 20., 80., 80.);
        scene.push_glass_surface(
            NativeGlassSurface {
                id: 42,
                bounds: surface_bounds,
                content_mask: surface_bounds,
                corner_radius: ScaledPixels(10.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            },
            1.,
        );
        scene.insert_primitive(crate::Quad {
            bounds: surface_bounds,
            content_mask: ContentMask {
                bounds: surface_bounds,
            },
            background: crate::red().into(),
            ..Default::default()
        });
        scene.pop_group();
        let partial = rect(20., 20., 30., 80.);
        scene.insert_liquid_glass(LiquidGlassRegion {
            id: 2,
            order: 0,
            bounds: partial,
            content_mask: partial,
            corner_radius: ScaledPixels(12.),
            tint: None,
            style: LiquidGlassStyle::Regular,
            group_id: None,
            alpha: 1.,
            triangle: None,
        });
        scene.finish();
        let layers = scene.composited_groups();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].key, 42);
        assert_eq!(layers[0].holes.len(), 1);
        assert_eq!(layers[0].holes[0].bounds, partial);
        assert_eq!(layers[0].holes[0].clip, partial);
        assert_eq!(
            layers[0].holes[0].corner_radii,
            Corners::all(ScaledPixels(12.))
        );
        assert_eq!(layers[0].holes[0].triangle, None);
    }

    #[test]
    fn triangle_and_rounded_native_view_occluders_preserve_shape() {
        let rect = |x: f32, y: f32, w: f32, h: f32| Bounds {
            origin: crate::point(ScaledPixels(x), ScaledPixels(y)),
            size: crate::size(ScaledPixels(w), ScaledPixels(h)),
        };
        let mut tri_scene = Scene::default();
        let corner_surface = rect(0., 80., 12., 12.);
        tri_scene.push_glass_surface(
            NativeGlassSurface {
                id: 60,
                bounds: corner_surface,
                content_mask: corner_surface,
                corner_radius: ScaledPixels(4.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            },
            1.,
        );
        tri_scene.insert_primitive(crate::Quad {
            bounds: corner_surface,
            content_mask: ContentMask {
                bounds: corner_surface,
            },
            background: crate::red().into(),
            ..Default::default()
        });
        tri_scene.pop_group();
        let tri_bounds = rect(0., 0., 100., 100.);
        let triangle = [[0., 0.], [1., 0.], [0.5, 1.]];
        tri_scene.insert_liquid_glass(LiquidGlassRegion {
            id: 61,
            order: 0,
            bounds: tri_bounds,
            content_mask: tri_bounds,
            corner_radius: ScaledPixels(0.),
            tint: None,
            style: LiquidGlassStyle::Regular,
            group_id: None,
            alpha: 1.,
            triangle: Some(triangle),
        });
        tri_scene.finish();
        let tri_layers = tri_scene.composited_groups();
        assert_eq!(tri_layers.len(), 1);
        assert_eq!(tri_layers[0].holes.len(), 1);
        assert_eq!(tri_layers[0].holes[0].triangle, Some(triangle));

        let mut nv_scene = Scene::default();
        let nv_corner = rect(0., 0., 8., 8.);
        nv_scene.push_glass_surface(
            NativeGlassSurface {
                id: 70,
                bounds: nv_corner,
                content_mask: nv_corner,
                corner_radius: ScaledPixels(2.),
                style: LiquidGlassStyle::Regular,
                tint: None,
            },
            1.,
        );
        nv_scene.insert_primitive(crate::Quad {
            bounds: nv_corner,
            content_mask: ContentMask { bounds: nv_corner },
            background: crate::red().into(),
            ..Default::default()
        });
        nv_scene.pop_group();
        let mut nv = PaintNativeView::new(
            NativeViewId::for_test(9),
            HitboxId::placeholder(),
            rect(0., 0., 100., 100.),
            ContentMask {
                bounds: rect(0., 0., 100., 100.),
            },
            crate::Hsla::default(),
        );
        nv.hole_corner_radii = Corners::all(ScaledPixels(40.));
        nv_scene.insert_primitive(nv);
        nv_scene.finish();
        let nv_layers = nv_scene.composited_groups();
        assert_eq!(nv_layers.len(), 1);
        assert_eq!(nv_layers[0].holes.len(), 1);
        assert_eq!(
            nv_layers[0].holes[0].corner_radii,
            Corners::all(ScaledPixels(40.))
        );
    }
}
