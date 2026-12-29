use gpui_util::ResultExt;
use windows::Win32::{
    Foundation::S_OK,
    Graphics::Direct3D11::{
        D3D11_QUERY_DESC, D3D11_QUERY_EVENT, ID3D11Device, ID3D11DeviceContext, ID3D11Query,
    },
};
use windows::core::{HRESULT, Interface};

#[derive(Default)]
pub(crate) struct PresentedFrame {
    query: Option<ID3D11Query>,
    incomplete: bool,
}

impl PresentedFrame {
    pub(crate) fn device_lost(&mut self) {
        self.query = None;
        self.incomplete = true;
    }

    pub(crate) fn presented(&mut self, device: &ID3D11Device, context: &ID3D11DeviceContext) {
        self.mark(context, || {
            let desc = D3D11_QUERY_DESC {
                Query: D3D11_QUERY_EVENT,
                MiscFlags: 0,
            };
            let mut query = None;
            unsafe { device.CreateQuery(&desc, Some(&mut query)) }.log_err()?;
            query
        });
    }

    fn mark(&mut self, context: &ID3D11DeviceContext, make: impl FnOnce() -> Option<ID3D11Query>) {
        self.query = self.query.take().or_else(make);
        self.incomplete = self.query.is_none();
        if let Some(query) = &self.query {
            unsafe { context.End(query) };
        }
    }

    pub(crate) fn presented_in_part(&mut self) {
        self.incomplete = true;
    }

    pub(crate) fn is_drawn(&self, context: &ID3D11DeviceContext) -> bool {
        if self.incomplete {
            return false;
        }
        let Some(query) = &self.query else {
            return true;
        };
        let status = unsafe {
            (Interface::vtable(context).GetData)(
                context.as_raw(),
                query.as_raw(),
                std::ptr::null_mut(),
                0,
                0,
            )
        };
        says_drawn(status)
    }
}

fn says_drawn(status: HRESULT) -> bool {
    status == S_OK
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows::Win32::{
        Foundation::{S_FALSE, S_OK},
        Graphics::{Direct3D::D3D_DRIVER_TYPE_WARP, Dxgi::DXGI_ERROR_DEVICE_REMOVED},
    };

    use super::{PresentedFrame, says_drawn};
    use crate::fast::layers::tests::create_device;

    #[test]
    fn a_presented_frame_is_reported_drawn_once_the_gpu_is_done() {
        let (device, context) = create_device(D3D_DRIVER_TYPE_WARP).expect("a WARP device");
        let mut frame = PresentedFrame::default();
        assert!(frame.is_drawn(&context), "nothing was presented yet");
        for _ in 0..3 {
            frame.presented(&device, &context);
            assert!(frame.query.is_some(), "the device makes event queries");
            let limit = Instant::now() + Duration::from_secs(5);
            while !frame.is_drawn(&context) {
                assert!(Instant::now() < limit, "the GPU never finished");
                std::thread::yield_now();
            }
            frame.presented_in_part();
            assert!(
                !frame.is_drawn(&context),
                "a frame shown in part waits for the next whole one"
            );
        }
    }

    #[test]
    fn a_frame_nobody_can_ask_about_is_not_reported_drawn() {
        let (device, context) = create_device(D3D_DRIVER_TYPE_WARP).expect("a WARP device");
        let mut frame = PresentedFrame::default();
        frame.mark(&context, || None);
        assert!(!frame.is_drawn(&context), "no query was made");
        frame.presented(&device, &context);
        assert!(!frame.incomplete, "the next frame tries again");
        assert!(says_drawn(S_OK));
        for status in [S_FALSE, DXGI_ERROR_DEVICE_REMOVED] {
            assert!(!says_drawn(status), "{status:?}");
        }
    }
}
