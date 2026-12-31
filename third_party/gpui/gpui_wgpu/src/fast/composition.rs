//! Renderers for the extra surfaces of a window that uses window composition
//! (zed-industries/zed#62379).
//!
//! A platform that stacks GPUI overlays as surfaces of their own (Wayland
//! subsurfaces) draws each with a renderer of its own, created here from the
//! window's renderer so the two share a device and a sprite atlas.

use crate::wgpu_renderer::create_surface;
use crate::{WgpuRenderer, WgpuSurfaceConfig};
use raw_window_handle::HasWindowHandle;
use std::rc::Rc;

impl WgpuRenderer {
    /// Creates a renderer for another surface of the same window. It shares
    /// this renderer's device and sprite atlas, so atlas tiles rasterized for
    /// the window are valid on every surface.
    pub fn new_sharing_atlas<W>(
        &self,
        window: &W,
        config: WgpuSurfaceConfig,
    ) -> anyhow::Result<Self>
    where
        W: HasWindowHandle,
    {
        let gpu_context = self
            .context
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("renderer has no shared GPU context"))?;
        let window_handle = window
            .window_handle()
            .map_err(|e| anyhow::anyhow!("Failed to get window handle: {e}"))?;
        let is_x11 = crate::fast::present_mode::is_x11(window_handle.as_raw());
        let context_ref = gpu_context.borrow();
        let context = context_ref
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("GPU context is not initialized"))?;
        let surface = create_surface(&context.instance, window_handle.as_raw())?;
        context.check_compatible_with_surface(&surface)?;
        let mut renderer = Self::new_internal(
            Some(Rc::clone(gpu_context)),
            context,
            surface,
            config,
            false,
            self.compositor_gpu,
            self.atlas.clone(),
            is_x11,
        )?;
        renderer.set_subpixel_layout(self.is_bgr);
        Ok(renderer)
    }

    /// Moves this renderer onto another surface of the same GPU context,
    /// keeping its pipelines and sprite atlas, which are much slower to create
    /// than a surface.
    pub fn replace_surface_sharing_context<W>(
        &mut self,
        window: &W,
        config: WgpuSurfaceConfig,
    ) -> anyhow::Result<()>
    where
        W: HasWindowHandle,
    {
        let gpu_context = Rc::clone(
            self.context
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("renderer has no shared GPU context"))?,
        );
        let context_ref = gpu_context.borrow();
        let context = context_ref
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("GPU context is not initialized"))?;
        self.replace_surface(window, config, &context.instance)
    }
}

pub(crate) fn clamp_present_mode(
    renderer: &mut WgpuRenderer,
    surface: &wgpu::Surface<'static>,
    is_x11: bool,
) {
    let preferred = renderer.preferred_present_mode;
    let (supported, adapter_info) = {
        let Some(context) = renderer.context.as_ref() else {
            return;
        };
        let Ok(context_ref) = context.try_borrow() else {
            return;
        };
        let Some(context) = context_ref.as_ref() else {
            return;
        };
        (
            surface.get_capabilities(&context.adapter).present_modes,
            context.adapter.get_info(),
        )
    };
    renderer.surface_config.present_mode =
        crate::fast::present_mode::select(preferred, &supported, &adapter_info, is_x11);
}
