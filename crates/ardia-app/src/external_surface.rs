use ardia_engine_ipc::{SurfaceFrame, SurfaceHandle};
use gpui::{
    DevicePixels, DmaBufPlane, ExternalSurface, ExternalSurfaceFrame, ExternalSurfaceHandle, size,
};

pub fn external_frame(
    frame: &SurfaceFrame,
    dma_buf_fd: Option<i32>,
) -> Option<ExternalSurfaceFrame> {
    let handle = match frame.handle {
        SurfaceHandle::MacOsCaContext { context_id, .. } => {
            ExternalSurfaceHandle::CaContext(context_id)
        }
        SurfaceHandle::WindowsDxgiHandle { shared_handle, .. } => {
            ExternalSurfaceHandle::SharedComposition(shared_handle)
        }
        SurfaceHandle::LinuxDmaBuf {
            fourcc,
            modifier,
            stride,
            offset,
            ..
        } => ExternalSurfaceHandle::DmaBuf(DmaBufPlane {
            fd: dma_buf_fd?,
            fourcc,
            modifier,
            stride,
            offset,
        }),
    };
    let (width, height) = frame.handle.size();
    let surface = ExternalSurface {
        handle,
        size: size(
            DevicePixels(i32::try_from(width).ok()?),
            DevicePixels(i32::try_from(height).ok()?),
        ),
        scale: frame.handle.scale(),
    };
    surface.is_valid().then_some(ExternalSurfaceFrame {
        generation: frame.epoch.get(),
        sequence: frame.frame_seq,
        surface,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_engine_ipc::EngineEpoch;

    fn frame(handle: SurfaceHandle) -> SurfaceFrame {
        SurfaceFrame {
            epoch: EngineEpoch(3),
            tab: 1,
            frame_seq: 9,
            handle,
        }
    }

    #[test]
    fn a_frame_keeps_its_epoch_order_size_and_scale() {
        let context = |width, scale: f32| {
            frame(SurfaceHandle::MacOsCaContext {
                context_id: 7,
                width,
                height: 600,
                scale_bits: scale.to_bits(),
            })
        };
        let shown = external_frame(&context(800, 1.5), None);
        assert_eq!(
            shown,
            Some(ExternalSurfaceFrame {
                generation: 3,
                sequence: 9,
                surface: ExternalSurface {
                    handle: ExternalSurfaceHandle::CaContext(7),
                    size: size(DevicePixels(800), DevicePixels(600)),
                    scale: 1.5,
                },
            })
        );
        for (width, scale) in [(u32::MAX, 1.5), (0, 1.5), (800, 0.), (800, f32::NAN)] {
            assert_eq!(external_frame(&context(width, scale), None), None);
        }
    }

    #[test]
    fn a_dma_buf_needs_the_descriptor_that_came_with_it() {
        let buffer = frame(SurfaceHandle::LinuxDmaBuf {
            fourcc: 1,
            modifier: 2,
            width: 8,
            height: 8,
            stride: 32,
            offset: 0,
            scale_bits: 1f32.to_bits(),
        });
        assert_eq!(external_frame(&buffer, None), None);
        assert_eq!(
            external_frame(&buffer, Some(5)).map(|frame| frame.surface.handle),
            Some(ExternalSurfaceHandle::DmaBuf(DmaBufPlane {
                fd: 5,
                fourcc: 1,
                modifier: 2,
                stride: 32,
                offset: 0,
            }))
        );
    }
}
