use std::cell::{Cell, RefCell};

use gpui::Quad;

use crate::fast::frame::FrameTarget;

pub(crate) const SHADER: &str = r#"
@fragment
fn fs_frame_blur(input: QuadVarying) -> @location(0) vec4<f32> {
    let quad = load_quad(input.quad_id);
    let strength = quad.background.gradient_angle_or_pattern_height;
    let at_top = strength > 0.0;
    let position = input.position.xy;
    let start = quad.bounds.origin;
    let end = start + quad.bounds.size;
    let reach = ceil(abs(strength) * 1.2) + 1.0;
    let past = select(position.y - start.y, end.y - position.y, at_top) - reach;
    let radius = abs(strength) * smoothstep(0.0, 0.88, past / (quad.bounds.size.y - reach));
    let copied_from = vec2<f32>(0.0, max(floor(start.y), 0.0));
    let center = textureLoad(t_sprite, vec2<i32>(position - copied_from), 0);
    if (radius < 0.25 || center.a < 1.0) {
        discard;
    }
    let low = max(start, copied_from) + 0.5;
    let high = min(end, globals.viewport_size) - 0.5;
    let extent = vec2<f32>(textureDimensions(t_sprite, 0));
    var color = center * 0.12;
    var offset = vec2<f32>(radius, 0.0);
    for (var index = 0; index < 6; index++) {
        let outer = vec2<f32>(0.8660254 * offset.x - 0.5 * offset.y, 0.5 * offset.x + 0.8660254 * offset.y);
        let near = clamp(position + offset * 0.55, low, high) - copied_from;
        let far = clamp(position + outer * 1.2, low, high) - copied_from;
        color += textureSampleLevel(t_sprite, s_sprite, near / extent, 0.0) * 0.10;
        color += textureSampleLevel(t_sprite, s_sprite, far / extent, 0.0) * (0.28 / 6.0);
        offset = vec2<f32>(0.5 * offset.x - 0.8660254 * offset.y, 0.8660254 * offset.x + 0.5 * offset.y);
    }
    let shown = blend_color(vec4<f32>(color.rgb, quad.background.solid.a), 1.0);
    return fast_clip_color(shown, position, globals.premultiplied_alpha != 0u);
}
"#;

#[derive(Default)]
pub(crate) struct FrameBlur {
    copy: RefCell<Option<wgpu::TextureView>>,
    used: Cell<bool>,
}

pub(crate) struct Strip {
    top: u32,
    height: u32,
}

impl Strip {
    pub(crate) fn of(quad: &Quad, frame: &wgpu::Texture) -> Option<Self> {
        if quad.background.frame_blur_radius().is_none()
            || !frame.usage().contains(wgpu::TextureUsages::COPY_SRC)
        {
            return None;
        }
        let limit = frame.height() as f32;
        let top = quad.bounds.top().0.floor().clamp(0., limit);
        let bottom = quad.bounds.bottom().0.ceil().clamp(0., limit);
        (bottom > top).then_some(Self {
            top: top as u32,
            height: (bottom - top) as u32,
        })
    }
}

impl FrameBlur {
    pub(crate) fn begin_frame(&mut self) {
        if !self.used.replace(false) {
            *self.copy.get_mut() = None;
        }
    }

    pub(crate) fn copy(
        &self,
        target: &FrameTarget,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        strip: &Strip,
    ) -> wgpu::TextureView {
        self.used.set(true);
        let mut kept = self.copy.borrow_mut();
        let view = match kept.take().filter(|view| {
            let texture = view.texture();
            texture.width() == frame.width()
                && texture.height() >= strip.height
                && texture.format() == frame.format()
        }) {
            Some(view) => view,
            None => target
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("frame_blur_copy"),
                    size: wgpu::Extent3d {
                        width: frame.width(),
                        height: strip.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: frame.format(),
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default()),
        };
        let mut source = frame.as_image_copy();
        source.origin.y = strip.top;
        encoder.copy_texture_to_texture(
            source,
            view.texture().as_image_copy(),
            wgpu::Extent3d {
                width: frame.width(),
                height: strip.height,
                depth_or_array_layers: 1,
            },
        );
        *kept = Some(view.clone());
        view
    }
}
