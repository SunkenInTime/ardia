//! Transport rounded clip groups through the existing renderer layer graph.
//! No public primitive or ContentMask layout changes. Texture ids in
//! 0xF1000000.. identify clip groups, not atlas sprites or scroll tiles. Such a
//! group's LayerFrame has tile_size=0 and contains its drawable scene plus
//! a geometry LayerFrame (key u32::MAX). Horizontal radii are on the group
//! sprite and vertical radii occupy that frame's background RGBA, in
//! TL/TR/BR/BL order. This frame is metadata and is never composited.
//! Renderers evaluate the independent padding edges in colour fragments;
//! rounded groups do not allocate intermediate render targets.

use std::mem;

use crate::fast::rounded_clip::{ClipOperation, Shape};
use crate::{
    AtlasTextureId, AtlasTextureKind, AtlasTile, ContentMask, LayerContent, LayerFrame, LayerKey,
    PolychromeSprite, Rgba, ScaledPixels, Scene, TileId, bounds_tree::BoundsTree,
    scene::PaintOperation,
};

const CLIP_TEXTURE_BASE: u32 = 0xF100_0000;
const GEOMETRY_KEY: LayerKey = LayerKey(u32::MAX);

/// Materialize private paint scopes as existing, renderer-readable layer
/// objects. Preserve the original operation stream for retained paint ranges.
pub(crate) fn compile(scene: &mut Scene) {
    if scene.fast_rounded_clip.scopes.is_empty() || scene.fast_rounded_clip.compiled {
        return;
    }
    let has_effects = !scene.composites_without_effects()
        || crate::fast::layers::scene::holds_composited_effects(&scene.paint_operations);
    if has_effects && !scene.fast_rounded_clip.has_forced {
        return;
    }
    // The platform reads the original placements for layout, stacking, and
    // input. Only the renderer traverses holes inside clip groups.
    scene.native_views.sort_by_key(|view| view.order);
    scene.keep_first_painted_native_views();
    let kept_native_views: Vec<(crate::NativeViewId, crate::HitboxId)> = scene
        .attached_native_views()
        .map(|view| (view.id, view.hitbox_id))
        .collect();
    let operations = mem::take(&mut scene.paint_operations);
    let fallbacks = mem::take(&mut scene.fallbacks);
    let group_frosts = mem::take(&mut scene.group_frosts);
    let mut clips = mem::take(&mut scene.fast_rounded_clip);
    let trees = &mut clips.trees;
    let native_views = mem::take(&mut scene.native_views);
    let source_animations = scene
        .source_animations
        .take()
        .unwrap_or_else(|| mem::take(&mut scene.animations));
    let popups = mem::take(&mut scene.fast_popups);
    let mut layers = mem::take(&mut scene.layers.frames);
    layers.retain(|layer| layer.tile_size != 0);
    mem::swap(&mut scene.primitive_bounds, &mut trees.root);
    scene.clear_paint();
    scene.layers.frames = layers;
    scene.paint_operations = mem::take(&mut trees.operations);
    let layer_count = scene.layers.frames.len();
    let stack = &mut trees.stack;
    let shapes = &mut trees.shapes;
    let plain_layers = !has_effects && popups.operations.is_empty() && source_animations.is_empty();
    let mut next = 0;
    while let Some(operation) = operations.get(next) {
        let index = next;
        next += 1;
        if plain_layers && matches!(operation, PaintOperation::StartLayer(_)) {
            let target = current(scene, stack);
            if target.fast_top_level()
                && let Some(len) =
                    crate::fast::scene::replay_flat_layer(target, &operations[index..])
            {
                next = index + len;
                continue;
            }
        }
        if !popups.operations.is_empty() {
            scene.fast_popups.forced = Some(popups.operations.band_at(index));
        }
        match operation {
            PaintOperation::FastRoundedClip(ClipOperation::Begin(shape)) => {
                let target = current(scene, stack);
                let skip = (has_effects && !shape.force_with_effects)
                    || target.effects_active()
                    || shapes.iter().any(|(active, skipped)| {
                        !skipped && active.bounds == shape.bounds && active.radii == shape.radii
                    });
                shapes.push((*shape, skip));
                if !skip {
                    let mut content = trees
                        .pool
                        .pop()
                        .unwrap_or_else(|| LayerContent::from(Scene::default()));
                    let child = content.scene_mut().expect("private clip");
                    child
                        .layers
                        .frames
                        .extend_from_slice(&scene.layers.frames[..layer_count]);
                    stack.push(content);
                }
            }
            PaintOperation::FastRoundedClip(ClipOperation::End) => {
                let (shape, redundant) = shapes.pop().expect("balanced rounded clips");
                if redundant {
                    continue;
                }
                let mut content = stack.pop().expect("rounded clip scene");
                let child = content.scene_mut().expect("private clip");
                let glass = mem::take(&mut child.liquid_glass_regions);
                let effects = mem::take(&mut child.visual_effect_regions);
                let holes = mem::take(&mut child.native_holes);
                let lifted_backings = mem::take(&mut child.lifted_glass_backings);
                let lifted = mem::take(&mut child.lifted_glass);
                let adopted = mem::take(&mut child.adopted_native_views);
                let glass_paints = child.liquid_glass_paints;
                let surface_paints = child.glass_surface_paints;
                let has_drawable = !child.is_empty() || !child.groups.is_empty();
                let has_hoisted = !glass.is_empty()
                    || !effects.is_empty()
                    || !holes.is_empty()
                    || !lifted_backings.is_empty()
                    || !lifted.is_empty()
                    || !adopted.is_empty();
                if !has_drawable && !has_hoisted {
                    continue;
                }
                let parent = current(scene, stack);
                parent.glass_surface_paints += surface_paints;
                if !has_drawable {
                    let mut inserted_glass = 0;
                    for mut region in glass {
                        region.content_mask = region.content_mask.intersect(&shape.bounds);
                        if !region.visible_bounds().is_empty() {
                            parent.insert_liquid_glass(region);
                            inserted_glass += 1;
                        }
                    }
                    parent.liquid_glass_paints += glass_paints.saturating_sub(inserted_glass);
                    for mut region in effects {
                        region.content_mask = region.content_mask.intersect(&shape.bounds);
                        if !region.visible_bounds().is_empty() {
                            parent.insert_visual_effect(region);
                        }
                    }
                    parent.lifted_glass_backings.extend(lifted_backings);
                    parent.lifted_glass.extend(lifted);
                    continue;
                }
                let metadata = trees
                    .geometry
                    .get_or_insert_with(|| LayerContent::from(Scene::default()));
                child.layers.frames.push(geometry(shape, metadata.clone()));
                child.finish();
                let key = LayerKey(0x0100_0000 + parent.layers.frames.len() as u32);
                parent.layers.frames.push(LayerFrame {
                    key,
                    generation: 0,
                    background: Rgba::default(),
                    tile_size: 0,
                    content,
                    dirty_tiles: Vec::new(),
                });
                parent.insert_primitive(PolychromeSprite {
                    order: 0,
                    pad: 0,
                    grayscale: false.into(),
                    opacity: 1.,
                    bounds: shape.bounds,
                    content_mask: ContentMask {
                        bounds: shape.bounds,
                    },
                    corner_radii: shape.radii.map(|radius| radius.width),
                    tile: AtlasTile {
                        texture_id: AtlasTextureId {
                            index: CLIP_TEXTURE_BASE + key.0 - 0x0100_0000,
                            kind: AtlasTextureKind::Polychrome,
                        },
                        tile_id: TileId(0),
                        padding: 0,
                        bounds: Default::default(),
                    },
                });
                if parent.layer_stack.is_empty() {
                    parent.liquid_glass_paints += glass_paints;
                    let order = parent
                        .polychrome_sprites
                        .last()
                        .map_or(0, |sprite| sprite.order);
                    for mut region in glass {
                        region.order = order;
                        region.content_mask = region.content_mask.intersect(&shape.bounds);
                        if !region.visible_bounds().is_empty() {
                            parent.liquid_glass_regions.push(region);
                        }
                    }
                    for mut region in effects {
                        region.order = order;
                        region.content_mask = region.content_mask.intersect(&shape.bounds);
                        if !region.visible_bounds().is_empty() {
                            parent.visual_effect_regions.push(region);
                        }
                    }
                    for mut view in adopted {
                        view.order = order;
                        view.content_mask.bounds =
                            view.content_mask.bounds.intersect(&shape.bounds);
                        if !view.content_mask.bounds.is_empty() {
                            parent.adopted_native_views.push(view);
                        }
                    }
                    for (_, hole) in holes {
                        let clipped = hole.intersect(&shape.bounds);
                        if !clipped.is_empty() {
                            parent.native_holes.push((order, clipped));
                        }
                    }
                } else {
                    let mut inserted_glass = 0;
                    for mut region in glass {
                        region.content_mask = region.content_mask.intersect(&shape.bounds);
                        if !region.visible_bounds().is_empty() {
                            parent.insert_liquid_glass(region);
                            inserted_glass += 1;
                        }
                    }
                    parent.liquid_glass_paints += glass_paints.saturating_sub(inserted_glass);
                    for mut region in effects {
                        region.content_mask = region.content_mask.intersect(&shape.bounds);
                        if !region.visible_bounds().is_empty() {
                            parent.insert_visual_effect(region);
                        }
                    }
                    if !adopted.is_empty() || !holes.is_empty() {
                        let fallback_order = parent.primitive_bounds.insert(shape.bounds);
                        for mut view in adopted {
                            view.order = fallback_order;
                            view.content_mask.bounds =
                                view.content_mask.bounds.intersect(&shape.bounds);
                            if !view.content_mask.bounds.is_empty() {
                                parent.adopted_native_views.push(view);
                            }
                        }
                        for (_, hole) in holes {
                            let clipped = hole.intersect(&shape.bounds);
                            if !clipped.is_empty() {
                                parent.native_holes.push((fallback_order, clipped));
                            }
                        }
                    }
                }
                parent.lifted_glass_backings.extend(lifted_backings);
                parent.lifted_glass.extend(lifted);
            }
            PaintOperation::Primitive(crate::Primitive::NativeView(view)) => {
                // AppKit hosts one occurrence of each view. Keep its first paint
                // across sibling clip groups as well as within any one scene.
                if kept_native_views
                    .iter()
                    .any(|&(id, hitbox_id)| id == view.id && hitbox_id == view.hitbox_id)
                {
                    current(scene, stack).insert_primitive(*view);
                }
            }
            PaintOperation::Primitive(crate::Primitive::MonochromeSprite(sprite))
                if source_animations.get(sprite.animation.0 as usize).is_some() =>
            {
                let animation = source_animations[sprite.animation.0 as usize];
                current(scene, stack).insert_animated_sprite_unaffected(*sprite, animation);
            }
            PaintOperation::Primitive(crate::Primitive::Group(_)) => {}
            PaintOperation::Primitive(primitive) => {
                current(scene, stack).insert_primitive(primitive.clone())
            }
            PaintOperation::StartLayer(bounds) => current(scene, stack).push_layer(*bounds),
            PaintOperation::EndLayer => current(scene, stack).pop_layer(),
            PaintOperation::LiquidGlass(region) => current(scene, stack).insert_liquid_glass_or(
                *region,
                crate::scene::recorded_at(&fallbacks, index),
                crate::scene::recorded_at(&group_frosts, index),
            ),
            PaintOperation::VisualEffect(region) => current(scene, stack).insert_visual_effect_or(
                region.clone(),
                crate::scene::recorded_at(&fallbacks, index),
            ),
            PaintOperation::StartGroup(style) => current(scene, stack).push_styled_group(*style),
            PaintOperation::EndGroup => current(scene, stack).pop_group(),
        }
    }
    assert!(
        shapes.is_empty() && stack.is_empty(),
        "balanced rounded clips"
    );
    trees.operations = mem::replace(&mut scene.paint_operations, operations);
    trees.operations.clear();
    trees.pool.clear();
    mem::swap(&mut scene.primitive_bounds, &mut trees.root);
    scene.fallbacks = fallbacks;
    scene.group_frosts = group_frosts;
    if !source_animations.is_empty() {
        scene.source_animations = Some(source_animations);
    }
    scene.fast_popups = popups;
    scene.fast_rounded_clip = clips;
    let mut restored = native_views;
    for view in &scene.native_views {
        if view.id == crate::NativeViewId::LIQUID_GLASS
            && !restored.iter().any(|p| {
                p.id == view.id && p.hitbox_id == view.hitbox_id && p.bounds == view.bounds
            })
        {
            restored.push(*view);
        }
    }
    if restored.len() != scene.native_views.len() {
        let mut direct = mem::replace(&mut scene.native_views, restored);
        direct.sort_by_key(|view| view.order);
        let indices = direct
            .iter()
            .map(|view| {
                scene
                    .native_views
                    .iter()
                    .position(|placement| {
                        placement.id == view.id
                            && placement.hitbox_id == view.hitbox_id
                            && (view.id != crate::NativeViewId::LIQUID_GLASS
                                || placement.bounds == view.bounds)
                    })
                    .expect("every directly drawn native view has a placement")
            })
            .collect();
        scene.fast_rounded_clip.native_batches = Some(Box::new(NativeBatches { direct, indices }));
    }
    scene.fast_rounded_clip.compiled = true;
}

fn current<'a>(root: &'a mut Scene, stack: &'a mut [LayerContent]) -> &'a mut Scene {
    match stack.last_mut() {
        Some(content) => content.scene_mut().expect("private clip"),
        None => root,
    }
}

#[derive(Default)]
pub(crate) struct ClipTrees {
    root: BoundsTree<ScaledPixels>,
    pub(super) operations: Vec<PaintOperation>,
    pool: Vec<LayerContent>,
    stack: Vec<LayerContent>,
    shapes: Vec<(Shape, bool)>,
    geometry: Option<LayerContent>,
}

impl ClipTrees {
    pub(crate) fn recycle(&mut self, frames: &mut Vec<LayerFrame>) {
        for mut frame in frames.drain(..).rev() {
            if frame.tile_size == 0
                && frame.key != GEOMETRY_KEY
                && let Some(child) = frame.content.scene_mut()
            {
                self.recycle(&mut child.layers.frames);
                child.clear();
                self.pool.push(frame.content);
            }
        }
    }
}

/// A clip's child scene draws its own native view holes. The root retains
/// all placements in upstream draw order for platform layout and input, and
/// emits GPU batches for just the views directly painted into that scene.
pub(crate) struct NativeBatches {
    direct: Vec<crate::PaintNativeView>,
    indices: Vec<usize>,
}

pub(crate) fn native_batches(scene: &Scene) -> (&[crate::PaintNativeView], Option<&[usize]>) {
    match scene.fast_rounded_clip.native_batches.as_deref() {
        Some(batches) => (&batches.direct, Some(&batches.indices)),
        None => (&scene.native_views, None),
    }
}

fn geometry(shape: Shape, content: LayerContent) -> LayerFrame {
    let r = shape.radii;
    LayerFrame {
        key: GEOMETRY_KEY,
        generation: 0,
        // Private analytic geometry: horizontal radii are on the group sprite;
        // this non-composited frame carries the corresponding vertical radii.
        background: Rgba {
            r: r.top_left.height.0,
            g: r.top_right.height.0,
            b: r.bottom_right.height.0,
            a: r.bottom_left.height.0,
        },
        tile_size: 0,
        content,
        dirty_tiles: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bounds, Corners, Quad, fast::rounded_clip::record, point, size};

    fn draw_clip(scene: &mut Scene, x: f32) {
        let bounds = Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(0.)),
            size: size(ScaledPixels(64.), ScaledPixels(64.)),
        };
        let radius = size(ScaledPixels(4.), ScaledPixels(4.));
        let shape = Shape {
            bounds,
            radii: Corners {
                top_left: radius,
                top_right: radius,
                bottom_left: radius,
                bottom_right: radius,
            },
            force_with_effects: false,
        };
        record(scene, ClipOperation::Begin(shape));
        scene.insert_primitive(Quad {
            bounds,
            content_mask: ContentMask { bounds },
            ..Default::default()
        });
        record(scene, ClipOperation::End);
        scene.finish();
    }

    #[test]
    fn effect_free_rounded_clip_preserves_platform_state_until_frame_clear() {
        let mut scene = Scene::default();
        let traffic_lights = Some((point(crate::px(12.), crate::px(18.)), 0.625));
        let radii = Corners::all(ScaledPixels(9.));
        scene.traffic_lights = traffic_lights;
        scene.client_corner_radii = radii;

        draw_clip(&mut scene, 0.);
        assert!(scene.fast_rounded_clip.compiled);
        assert_eq!(scene.traffic_lights, traffic_lights);
        assert_eq!(scene.client_corner_radii, radii);

        let flat = scene.flatten_groups();
        assert_eq!(flat.traffic_lights, traffic_lights);
        assert_eq!(flat.client_corner_radii, radii);

        scene.clear();
        assert_eq!(scene.traffic_lights, None);
        assert_eq!(scene.client_corner_radii, Corners::default());
    }

    #[test]
    fn clip_storage_reuses_private_scenes_and_preserves_shared_scenes() {
        let mut scene = Scene::default();
        draw_clip(&mut scene, 0.);
        let operations = scene.paint_operations.as_ptr();
        let quads = scene.layers.frames[0]
            .content
            .scene()
            .unwrap()
            .quads
            .as_ptr();
        scene.clear();
        draw_clip(&mut scene, 1.);
        assert_eq!(operations, scene.paint_operations.as_ptr());
        let shared = scene.layers.frames[0].content.clone();
        assert_eq!(quads, shared.scene().unwrap().quads.as_ptr());
        scene.clear();
        draw_clip(&mut scene, 2.);
        assert_eq!(shared.scene().unwrap().quads[0].bounds.origin.x.0, 1.);
        assert_eq!(
            scene.layers.frames[0].content.scene().unwrap().quads[0]
                .bounds
                .origin
                .x
                .0,
            2.
        );
    }

    #[test]
    fn forced_rounded_clip_preserves_grouped_native_views() {
        let mut scene = Scene::default();
        let bounds = Bounds {
            origin: point(ScaledPixels(0.), ScaledPixels(0.)),
            size: size(ScaledPixels(80.), ScaledPixels(80.)),
        };
        let radius = size(ScaledPixels(10.), ScaledPixels(10.));
        let shape = Shape {
            bounds,
            radii: Corners {
                top_left: radius,
                top_right: radius,
                bottom_left: radius,
                bottom_right: radius,
            },
            force_with_effects: true,
        };
        record(&mut scene, ClipOperation::Begin(shape));
        scene.insert_primitive(Quad {
            bounds,
            content_mask: ContentMask { bounds },
            ..Default::default()
        });
        record(&mut scene, ClipOperation::End);
        scene.push_group(0.5);
        scene.insert_primitive(crate::PaintNativeView::new(
            crate::NativeViewId::for_test(42),
            crate::HitboxId::placeholder(),
            bounds,
            ContentMask { bounds },
            crate::Hsla::default(),
        ));
        scene.pop_group();
        scene.finish();
        assert!(scene.fast_rounded_clip.compiled);
        let attached: Vec<_> = scene.attached_native_views().collect();
        assert_eq!(attached.len(), 1);
        assert_eq!(attached[0].id, crate::NativeViewId::for_test(42));
    }

    #[test]
    fn balanced_rounded_clip_inside_paint_layer_materializes_and_keeps_layers_balanced() {
        let mut scene = Scene::default();
        let outer = Bounds {
            origin: point(ScaledPixels(0.), ScaledPixels(0.)),
            size: size(ScaledPixels(100.), ScaledPixels(100.)),
        };
        let inner = Bounds {
            origin: point(ScaledPixels(8.), ScaledPixels(8.)),
            size: size(ScaledPixels(64.), ScaledPixels(64.)),
        };
        let radius = size(ScaledPixels(8.), ScaledPixels(8.));
        let shape = Shape {
            bounds: inner,
            radii: Corners {
                top_left: radius,
                top_right: radius,
                bottom_left: radius,
                bottom_right: radius,
            },
            force_with_effects: true,
        };
        scene.push_layer(outer);
        record(&mut scene, ClipOperation::Begin(shape));
        scene.push_layer(inner);
        scene.insert_primitive(Quad {
            bounds: inner,
            content_mask: ContentMask { bounds: inner },
            ..Default::default()
        });
        scene.pop_layer();
        record(&mut scene, ClipOperation::End);
        scene.pop_layer();
        scene.finish();
        assert!(scene.fast_rounded_clip.compiled);
        assert!(scene.layer_stack.is_empty());
        assert!(
            scene
                .polychrome_sprites
                .iter()
                .any(|sprite| sprite.tile.texture_id.index >= CLIP_TEXTURE_BASE)
        );
    }

    #[test]
    fn forced_rounded_clip_with_glass_inside_paint_layer_orders_after_earlier_root_draw() {
        let build = |with_layer: bool| {
            let mut scene = Scene::default();
            let bounds = Bounds {
                origin: point(ScaledPixels(0.), ScaledPixels(0.)),
                size: size(ScaledPixels(80.), ScaledPixels(80.)),
            };
            let radius = size(ScaledPixels(10.), ScaledPixels(10.));
            let shape = Shape {
                bounds,
                radii: Corners {
                    top_left: radius,
                    top_right: radius,
                    bottom_left: radius,
                    bottom_right: radius,
                },
                force_with_effects: true,
            };
            scene.insert_primitive(Quad {
                bounds,
                content_mask: ContentMask { bounds },
                ..Default::default()
            });
            if with_layer {
                scene.push_layer(bounds);
            }
            record(&mut scene, ClipOperation::Begin(shape));
            scene.insert_primitive(Quad {
                bounds,
                content_mask: ContentMask { bounds },
                ..Default::default()
            });
            scene.insert_liquid_glass(crate::LiquidGlassRegion {
                id: 77,
                bounds,
                content_mask: bounds,
                corner_radius: ScaledPixels(10.),
                style: crate::LiquidGlassStyle::Regular,
                tint: None,
                alpha: 1.,
                group_id: None,
                order: 0,
                triangle: None,
            });
            record(&mut scene, ClipOperation::End);
            if with_layer {
                scene.pop_layer();
            }
            scene.insert_primitive(Quad {
                bounds,
                content_mask: ContentMask { bounds },
                ..Default::default()
            });
            scene.finish();
            assert!(scene.fast_rounded_clip.compiled);
            let early = scene.quads[0].order;
            let late = scene.quads[1].order;
            let clip = scene
                .polychrome_sprites
                .iter()
                .find(|sprite| sprite.tile.texture_id.index >= CLIP_TEXTURE_BASE)
                .expect("clip sprite")
                .order;
            let glass = scene
                .liquid_glass_regions
                .iter()
                .find(|region| region.id == 77)
                .expect("glass region")
                .order;
            (early, clip, glass, late)
        };
        for with_layer in [false, true] {
            let (early, clip, glass, late) = build(with_layer);
            assert!(
                early < clip && early < glass && glass < late,
                "with_layer={with_layer}: expected early({early}) < clip({clip}), glass({glass}) < late({late})"
            );
        }
    }

    #[test]
    fn layered_forced_clip_with_grouped_glass_and_visual_effect_finishes_without_panic() {
        let bounds = Bounds {
            origin: point(ScaledPixels(0.), ScaledPixels(0.)),
            size: size(ScaledPixels(80.), ScaledPixels(80.)),
        };
        let radius = size(ScaledPixels(10.), ScaledPixels(10.));
        let shape = Shape {
            bounds,
            radii: Corners {
                top_left: radius,
                top_right: radius,
                bottom_left: radius,
                bottom_right: radius,
            },
            force_with_effects: true,
        };

        let mut glass_scene = Scene::default();
        glass_scene.push_layer(bounds);
        record(&mut glass_scene, ClipOperation::Begin(shape));
        glass_scene.push_group(0.5);
        glass_scene.insert_primitive(Quad {
            bounds,
            content_mask: ContentMask { bounds },
            ..Default::default()
        });
        glass_scene.insert_liquid_glass(crate::LiquidGlassRegion {
            id: 91,
            bounds,
            content_mask: bounds,
            corner_radius: ScaledPixels(10.),
            style: crate::LiquidGlassStyle::Regular,
            tint: None,
            alpha: 1.,
            group_id: None,
            order: 0,
            triangle: None,
        });
        glass_scene.pop_group();
        record(&mut glass_scene, ClipOperation::End);
        glass_scene.pop_layer();
        glass_scene.finish();
        assert!(glass_scene.fast_rounded_clip.compiled);
        assert!(
            glass_scene
                .liquid_glass_regions
                .iter()
                .any(|region| region.id == 91)
        );

        let mut effect_scene = Scene::default();
        effect_scene.push_layer(bounds);
        record(&mut effect_scene, ClipOperation::Begin(shape));
        effect_scene.push_group(0.5);
        effect_scene.insert_primitive(Quad {
            bounds,
            content_mask: ContentMask { bounds },
            ..Default::default()
        });
        effect_scene.insert_visual_effect(crate::VisualEffectRegion {
            id: 92,
            order: 0,
            bounds,
            content_mask: bounds,
            corner_radii: Corners::all(ScaledPixels(10.)),
            continuous: true,
            material: crate::VisualEffectMaterial::HudWindow,
            blending: crate::VisualEffectBlending::BehindWindow,
            state: crate::VisualEffectState::Active,
            emphasized: false,
            appearance: crate::BackdropAppearance::System,
            layers: None,
            alpha: 1.,
            triangle: None,
        });
        effect_scene.pop_group();
        record(&mut effect_scene, ClipOperation::End);
        effect_scene.pop_layer();
        effect_scene.finish();
        assert!(effect_scene.fast_rounded_clip.compiled);
        assert!(
            effect_scene
                .visual_effect_regions
                .iter()
                .any(|region| region.id == 92)
        );
    }
}
