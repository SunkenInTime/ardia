use super::{
    liquid_glass::{new_layer, with_disabled_actions},
    native_views::{K_CALAYER_FULL_SIZE, install_full_size_sublayer_fit},
};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{ExternalSurface, ExternalSurfaceHandle, PlatformExternalSurface};
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool},
};
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::{cell::RefCell, ffi::c_void, ptr::NonNull};

struct RemoteLayer {
    context_id: u32,
    layer: Retained<AnyObject>,
}

pub(super) struct CaContextHost {
    view: Retained<NSView>,
    page: Retained<AnyObject>,
    layer_host_class: &'static AnyClass,
    remote: RefCell<Option<RemoteLayer>>,
}

impl CaContextHost {
    pub(super) fn new() -> Result<Self> {
        let layer_host_class = AnyClass::get(c"CALayerHost").context(
            gpui::UnsupportedExternalSurface("this macOS has no CALayerHost"),
        )?;
        unsafe {
            let root = new_layer();
            let page = new_layer();
            let _: () = msg_send![&*page, setGeometryFlipped: Bool::YES];
            let _: () = msg_send![&*page, setAnchorPoint: NSPoint::new(0., 0.)];
            let _: () = msg_send![&*page, setAutoresizingMask: K_CALAYER_FULL_SIZE];
            let _: () = msg_send![&*root, addSublayer: &*page];
            install_full_size_sublayer_fit(&root);
            let view: Retained<NSView> = msg_send![class!(NSView), new];
            let _: () = msg_send![&*view, setLayer: &*root];
            view.setWantsLayer(true);
            Ok(Self {
                view,
                page,
                layer_host_class,
                remote: RefCell::new(None),
            })
        }
    }
}

unsafe impl PlatformExternalSurface for CaContextHost {
    fn native_view(&self) -> NonNull<c_void> {
        NonNull::from(&*self.view).cast()
    }

    unsafe fn show(&self, surface: &ExternalSurface) -> Result<()> {
        let ExternalSurfaceHandle::CaContext(context_id) = surface.handle else {
            bail!(gpui::UnsupportedExternalSurface(
                "macOS requires a CAContext"
            ));
        };
        ensure!(context_id != 0, "a CAContext id is never zero");
        let logical = surface.logical_size();
        let bounds = NSRect::new(
            NSPoint::new(0., 0.),
            NSSize::new(
                logical.width.as_f32().into(),
                logical.height.as_f32().into(),
            ),
        );
        let mut remote = self.remote.borrow_mut();
        with_disabled_actions(|| unsafe {
            let replaced = remote.take_if(|remote| remote.context_id != context_id);
            let remote = remote.get_or_insert_with(|| {
                let layer: Retained<AnyObject> = msg_send![self.layer_host_class, new];
                let _: () = msg_send![&*layer, setContextId: context_id];
                let _: () = msg_send![&*layer, setAnchorPoint: NSPoint::new(0., 0.)];
                let _: () = msg_send![&*self.page, addSublayer: &*layer];
                RemoteLayer { context_id, layer }
            });
            let _: () = msg_send![&*remote.layer, setBounds: bounds];
            let _: () = msg_send![&*remote.layer, setContentsScale: f64::from(surface.scale)];
            if let Some(replaced) = replaced {
                let _: () = msg_send![&*replaced.layer, removeFromSuperlayer];
            }
        });
        Ok(())
    }

    fn clear(&self) {
        if let Some(remote) = self.remote.take() {
            with_disabled_actions(|| unsafe {
                let _: () = msg_send![&*remote.layer, removeFromSuperlayer];
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{DevicePixels, ExternalSurfaceFrame, ExternalSurfaceSlot, size};
    use std::rc::Rc;

    fn frame(generation: u64, sequence: u64, context_id: u32, width: i32) -> ExternalSurfaceFrame {
        ExternalSurfaceFrame {
            generation,
            sequence,
            surface: ExternalSurface {
                handle: ExternalSurfaceHandle::CaContext(context_id),
                size: size(DevicePixels(width), DevicePixels(600)),
                scale: 2.,
            },
        }
    }

    fn hosted(host: &CaContextHost) -> Vec<(u32, NSSize, f64, *const AnyObject)> {
        unsafe {
            let layers: Option<Retained<AnyObject>> = msg_send![&*host.page, sublayers];
            let Some(layers) = layers else {
                return Vec::new();
            };
            let count: usize = msg_send![&*layers, count];
            (0..count)
                .map(|index| {
                    let layer: Retained<AnyObject> = msg_send![&*layers, objectAtIndex: index];
                    let frame: NSRect = msg_send![&*layer, frame];
                    assert_eq!(frame.origin, NSPoint::new(0., 0.));
                    (
                        msg_send![&*layer, contextId],
                        frame.size,
                        msg_send![&*layer, contentsScale],
                        Retained::as_ptr(&layer),
                    )
                })
                .collect()
        }
    }

    #[test]
    fn a_remote_layer_attaches_resizes_swaps_and_detaches_with_its_engine() {
        let host = Rc::new(CaContextHost::new().unwrap());
        let mut slot = ExternalSurfaceSlot::new(host.clone());
        let mut present = |frame: ExternalSurfaceFrame| unsafe { slot.present(&frame) };

        assert!(present(frame(1, 1, 42, 800)).unwrap());
        let attached = hosted(&host);
        assert_eq!(attached.len(), 1);
        assert_eq!(
            (attached[0].0, attached[0].1, attached[0].2),
            (42, NSSize::new(400., 300.), 2.)
        );

        assert!(present(frame(1, 2, 42, 1000)).unwrap());
        let resized = hosted(&host);
        assert_eq!(resized.len(), 1);
        assert_eq!(resized[0].1, NSSize::new(500., 300.));
        assert_eq!(resized[0].3, attached[0].3, "a resize keeps the same layer");

        assert!(present(frame(1, 3, 41, 1000)).unwrap());
        let replaced: Vec<u32> = hosted(&host).iter().map(|layer| layer.0).collect();
        assert_eq!(replaced, [41], "a new context takes the old one's place");

        assert!(present(frame(2, 1, 43, 1000)).unwrap());
        assert!(!present(frame(1, 4, 41, 1000)).unwrap());
        let swapped: Vec<u32> = hosted(&host).iter().map(|layer| layer.0).collect();
        assert_eq!(swapped, [43], "a dead engine's surface never comes back");

        assert!(present(frame(2, 2, 0, 1000)).is_err());
        assert_eq!(hosted(&host).len(), 1, "a refused surface changes nothing");
        slot.close();
        assert!(hosted(&host).is_empty());
        assert!(!unsafe { slot.present(&frame(2, 3, 43, 1000)) }.unwrap());
        assert!(hosted(&host).is_empty());
    }

    #[test]
    fn the_page_layer_follows_the_view_and_puts_the_surface_at_its_top_left() {
        let host = CaContextHost::new().unwrap();
        host.view
            .setFrame(NSRect::new(NSPoint::new(0., 0.), NSSize::new(640., 480.)));
        unsafe {
            let root: Retained<AnyObject> = msg_send![&*host.view, layer];
            let _: () = msg_send![&*root, layoutSublayers];
            let page: NSRect = msg_send![&*host.page, frame];
            assert_eq!(page.size, NSSize::new(640., 480.));
            let flipped: Bool = msg_send![&*host.page, isGeometryFlipped];
            assert!(flipped.as_bool());
        }
    }
}
