use std::ops::Range;

use anyhow::{Context as _, Result};
use gpui::{AtlasTextureId, PrimitiveBatch, Quad, Scene};
use smallvec::SmallVec;
use windows::Win32::Graphics::{
    Direct3D11::{
        D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        ID3D11ShaderResourceView, ID3D11Texture2D,
    },
    Dxgi::Common::DXGI_SAMPLE_DESC,
};
use windows_core::Interface;

use crate::fast::frame::Target;

const FRAMES_KEPT_UNUSED: u32 = 8;

#[derive(Default)]
pub(crate) struct FrameBlur {
    copy: Option<StripCopy>,
    unused_frames: u32,
}

struct StripCopy {
    texture: ID3D11Texture2D,
    view: Option<ID3D11ShaderResourceView>,
    desc: D3D11_TEXTURE2D_DESC,
}

fn strip(quad: &Quad, frame_height: u32) -> Option<Range<u32>> {
    let limit = frame_height as f32;
    let top = quad.bounds.top().0.floor().clamp(0., limit) as u32;
    let bottom = quad.bounds.bottom().0.ceil().clamp(0., limit) as u32;
    (bottom > top).then_some(top..bottom)
}

impl FrameBlur {
    pub(crate) fn begin_frame(&mut self) {
        self.unused_frames = self.unused_frames.saturating_add(1);
        if self.unused_frames > FRAMES_KEPT_UNUSED {
            self.copy = None;
        }
    }

    pub(crate) fn copy(
        &mut self,
        target: &Target<'_>,
        quad: &Quad,
    ) -> Result<Option<&Option<ID3D11ShaderResourceView>>> {
        let mut bound = [None];
        unsafe {
            target
                .device_context
                .OMGetRenderTargets(Some(&mut bound), None)
        };
        let [bound] = bound;
        let bound = bound.context("a frame blur needs a render target")?;
        let frame: ID3D11Texture2D = unsafe { bound.GetResource() }?.cast()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { frame.GetDesc(&mut desc) };
        let Some(strip) = strip(quad, desc.Height) else {
            return Ok(None);
        };
        self.unused_frames = 0;
        let kept = self.copy.take().filter(|kept| {
            kept.desc.Width == desc.Width
                && kept.desc.Height >= strip.len() as u32
                && kept.desc.Format == desc.Format
        });
        let copy = match kept {
            Some(kept) => kept,
            None => StripCopy::new(target, &desc, strip.len() as u32)?,
        };
        let source = D3D11_BOX {
            left: 0,
            top: strip.start,
            front: 0,
            right: desc.Width,
            bottom: strip.end,
            back: 1,
        };
        unsafe {
            target.device_context.CopySubresourceRegion(
                &copy.texture,
                0,
                0,
                0,
                0,
                &frame,
                0,
                Some(&source),
            )
        };
        Ok(Some(&self.copy.insert(copy).view))
    }
}

impl StripCopy {
    fn new(target: &Target<'_>, frame: &D3D11_TEXTURE2D_DESC, height: u32) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: frame.Width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: frame.Format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let (mut texture, mut view) = (None, None);
        unsafe {
            target
                .device
                .CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.context("frame blur copy")?;
            target
                .device
                .CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Self {
                texture,
                view,
                desc,
            })
        }
    }
}

pub(crate) fn is_blur(quad: &Quad) -> bool {
    quad.background.frame_blur_radius().is_some()
}

pub(crate) fn contains(scene: &Scene) -> bool {
    scene.quads.iter().any(is_blur)
        || scene
            .layers
            .frames
            .iter()
            .filter(|frame| frame.tile_size == 0)
            .filter_map(|frame| frame.content.scene())
            .any(contains)
}

pub(crate) fn group_contains(scene: &Scene, texture: AtlasTextureId) -> bool {
    crate::fast::rounded_clip::group(scene, texture)
        .and_then(|group| group.content.scene())
        .is_some_and(contains)
}

pub(crate) fn first_order(scene: &Scene) -> Option<u32> {
    let quads = scene.quads.iter().filter(|quad| is_blur(quad));
    let groups = scene
        .polychrome_sprites
        .iter()
        .filter(|sprite| group_contains(scene, sprite.tile.texture_id));
    quads
        .map(|quad| quad.order)
        .chain(groups.map(|sprite| sprite.order))
        .min()
}

pub(crate) fn opaque_runs(scene: &Scene, blurs: bool) -> SmallVec<[Range<u32>; 3]> {
    let mut runs = SmallVec::new();
    if !blurs {
        runs.push(0..scene.quads.len() as u32);
        return runs;
    }
    let (mut start, mut cursor) = (0, 0);
    let mut cut = |at: u32| runs.push(std::mem::replace(&mut start, at)..at);
    for batch in scene.batches() {
        match batch {
            PrimitiveBatch::Quads(range) => {
                for index in range.clone().filter(|index| is_blur(&scene.quads[*index])) {
                    cut(index as u32);
                }
                cursor = range.end as u32;
            }
            PrimitiveBatch::PolychromeSprites { texture_id, .. }
                if group_contains(scene, texture_id) =>
            {
                cut(cursor)
            }
            _ => {}
        }
    }
    cut(scene.quads.len() as u32);
    runs
}
