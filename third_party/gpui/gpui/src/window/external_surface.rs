use crate::{App, DevicePixels, NativeView, Pixels, Size, Window};
use anyhow::{Result, ensure};
use std::{cell::RefCell, ffi::c_void, ptr::NonNull, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalSurfaceHandle {
    CaContext(u32),
    SharedComposition(u64),
    DmaBuf(DmaBufPlane),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBufPlane {
    pub fd: i32,
    pub fourcc: u32,
    pub modifier: u64,
    pub stride: u32,
    pub offset: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExternalSurface {
    pub handle: ExternalSurfaceHandle,
    pub size: Size<DevicePixels>,
    pub scale: f32,
}

impl ExternalSurface {
    pub fn is_valid(&self) -> bool {
        let logical = self.logical_size();
        self.scale > 0.
            && [logical.width, logical.height]
                .iter()
                .all(|side| side.0.is_finite() && side.0 > 0.)
    }

    pub fn logical_size(&self) -> Size<Pixels> {
        self.size.to_pixels(self.scale)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExternalSurfaceFrame {
    pub generation: u64,
    pub sequence: u64,
    pub surface: ExternalSurface,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct UnsupportedExternalSurface(pub &'static str);

#[derive(Default)]
pub struct ExternalSurfaceBackoff(u8);

impl ExternalSurfaceBackoff {
    pub fn next_delay(&mut self) -> std::time::Duration {
        let delay = std::time::Duration::from_millis(16 << self.0);
        self.0 = (self.0 + 1).min(6);
        delay
    }
}

pub unsafe trait PlatformExternalSurface {
    fn native_view(&self) -> NonNull<c_void>;

    unsafe fn show(&self, surface: &ExternalSurface) -> Result<()>;

    fn clear(&self);
}

pub struct ExternalSurfaceSlot {
    host: Rc<dyn PlatformExternalSurface>,
    generation: u64,
    newest: u64,
    sequence: Option<u64>,
    shown: Option<ExternalSurface>,
    closed: bool,
}

impl ExternalSurfaceSlot {
    pub fn new(host: Rc<dyn PlatformExternalSurface>) -> Self {
        Self {
            host,
            generation: 0,
            newest: 0,
            sequence: None,
            shown: None,
            closed: false,
        }
    }

    pub unsafe fn present(&mut self, frame: &ExternalSurfaceFrame) -> Result<bool> {
        if self.closed || frame.generation == 0 || frame.generation < self.generation {
            return Ok(false);
        }
        self.advance(frame.generation);
        if frame.sequence < self.newest || self.sequence == Some(frame.sequence) {
            return Ok(false);
        }
        self.newest = frame.sequence;
        ensure!(
            frame.surface.is_valid(),
            "an external surface needs a size and a scale: {:?}",
            frame.surface
        );
        unsafe { self.host.show(&frame.surface) }?;
        self.sequence = Some(frame.sequence);
        self.shown = Some(frame.surface);
        Ok(true)
    }

    pub fn advance(&mut self, generation: u64) {
        if generation > self.generation {
            self.generation = generation;
            self.newest = 0;
            self.sequence = None;
            self.detach();
        }
    }

    pub fn close(&mut self) {
        self.closed = true;
        self.detach();
    }

    fn detach(&mut self) {
        if self.shown.take().is_some() {
            self.host.clear();
        }
    }
}

impl Drop for ExternalSurfaceSlot {
    fn drop(&mut self) {
        self.detach();
    }
}

pub struct ExternalSurfaceView {
    view: NativeView,
    slot: RefCell<ExternalSurfaceSlot>,
}

impl ExternalSurfaceView {
    pub fn new(window: &mut Window, cx: &mut App) -> Result<Self> {
        let host = window.platform_window.new_external_surface()?;
        Self::hosted_by(host, window, cx)
    }

    fn hosted_by(
        host: Rc<dyn PlatformExternalSurface>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self> {
        Ok(Self {
            view: NativeView::hosting(host.clone(), window, cx)?,
            slot: RefCell::new(ExternalSurfaceSlot::new(host)),
        })
    }

    pub fn native_view(&self) -> &NativeView {
        &self.view
    }

    pub unsafe fn present(&self, frame: &ExternalSurfaceFrame) -> Result<bool> {
        unsafe { self.slot.borrow_mut().present(frame) }
    }

    pub fn advance(&self, generation: u64) {
        self.slot.borrow_mut().advance(generation);
    }

    pub fn close(&self) {
        self.slot.borrow_mut().close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{self as gpui, Empty, TestAppContext, size};
    use std::cell::Cell;

    const REFUSED_SEQUENCE: u64 = 2;
    const LAST_SEQUENCE: u64 = 3;

    #[derive(Default)]
    struct RecordingHost {
        shown: Cell<Option<ExternalSurface>>,
        clears: Cell<usize>,
        fail_once: Cell<bool>,
    }

    unsafe impl PlatformExternalSurface for RecordingHost {
        fn native_view(&self) -> NonNull<c_void> {
            NonNull::dangling()
        }

        unsafe fn show(&self, surface: &ExternalSurface) -> Result<()> {
            ensure!(
                !self.fail_once.take() && surface.size.width.0 != REFUSED_SEQUENCE as i32,
                "refused by the host"
            );
            self.shown.set(Some(*surface));
            Ok(())
        }

        fn clear(&self) {
            assert!(
                self.shown.take().is_some(),
                "only a shown surface is cleared"
            );
            self.clears.set(self.clears.get() + 1);
        }
    }

    fn frame(generation: u64, sequence: u64) -> ExternalSurfaceFrame {
        ExternalSurfaceFrame {
            generation,
            sequence,
            surface: ExternalSurface {
                handle: ExternalSurfaceHandle::CaContext((generation * 10 + sequence) as u32),
                size: size(DevicePixels(sequence as i32), DevicePixels(600)),
                scale: 2.,
            },
        }
    }

    fn present(slot: &mut ExternalSurfaceSlot, frame: &ExternalSurfaceFrame) -> Result<bool> {
        unsafe { slot.present(frame) }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        Present { generation: u64, sequence: u64 },
        Advance { generation: u64 },
        Close,
    }

    fn expected_after(history: &[Step]) -> Option<ExternalSurface> {
        if history.contains(&Step::Close) {
            return None;
        }
        let newest = history
            .iter()
            .map(|step| match step {
                Step::Present { generation, .. } | Step::Advance { generation } => *generation,
                Step::Close => 0,
            })
            .max()
            .filter(|newest| *newest > 0)?;
        history
            .iter()
            .filter_map(|step| match step {
                Step::Present {
                    generation,
                    sequence,
                } if *generation == newest => Some(*sequence),
                _ => None,
            })
            .scan(0, |highest, sequence| {
                let accepted = sequence > *highest;
                *highest = sequence.max(*highest);
                Some((accepted && sequence != REFUSED_SEQUENCE).then_some(sequence))
            })
            .flatten()
            .last()
            .map(|sequence| frame(newest, sequence).surface)
    }

    #[test]
    fn every_four_step_sequence_shows_only_the_newest_surface_of_the_newest_generation() {
        let mut steps = vec![Step::Close];
        steps.extend((1..3).map(|generation| Step::Advance { generation }));
        for generation in 0..3 {
            steps.extend((1..=LAST_SEQUENCE).map(|sequence| Step::Present {
                generation,
                sequence,
            }));
        }
        let count = steps.len();
        for run in 0..count.pow(4) {
            let host = Rc::new(RecordingHost::default());
            let mut slot = ExternalSurfaceSlot::new(host.clone());
            let mut history = Vec::new();
            for place in 0..4 {
                let step = steps[run / count.pow(place) % count];
                history.push(step);
                match step {
                    Step::Present {
                        generation,
                        sequence,
                    } => {
                        let offered = frame(generation, sequence);
                        let before = host.shown.get();
                        let accepted = present(&mut slot, &offered).unwrap_or(false);
                        assert_eq!(
                            accepted,
                            host.shown.get() == Some(offered.surface)
                                && before != Some(offered.surface),
                            "{history:?}"
                        );
                    }
                    Step::Advance { generation } => {
                        slot.advance(generation);
                    }
                    Step::Close => slot.close(),
                }
                assert_eq!(host.shown.get(), expected_after(&history), "{history:?}");
                assert_eq!(slot.shown, host.shown.get(), "{history:?}");
            }
            drop(slot);
            assert_eq!(host.shown.get(), None, "{history:?}");
        }
    }

    #[test]
    fn a_surface_without_a_size_or_a_scale_never_reaches_the_host() {
        let host = Rc::new(RecordingHost::default());
        let mut slot = ExternalSurfaceSlot::new(host.clone());
        assert!(present(&mut slot, &frame(1, 1)).unwrap());
        let shown = host.shown.get();
        for (sequence, width, height, scale) in [
            (4, 0, 600, 2.),
            (5, -1, 600, 2.),
            (6, 800, 600, 0.),
            (7, -800, -600, -2.),
            (8, 800, 600, f32::NAN),
            (9, 800, 600, f32::INFINITY),
            (10, 800, 600, f32::MIN_POSITIVE),
        ] {
            let mut broken = frame(1, sequence);
            broken.surface.size = size(DevicePixels(width), DevicePixels(height));
            broken.surface.scale = scale;
            assert!(present(&mut slot, &broken).is_err());
            assert_eq!(host.shown.get(), shown);
        }
    }

    #[test]
    fn an_idle_frame_survives_transient_presentation_failure() {
        let host = Rc::new(RecordingHost::default());
        let mut slot = ExternalSurfaceSlot::new(host.clone());
        let first = frame(1, 1);
        let latest = frame(1, 3);
        assert!(present(&mut slot, &first).unwrap());
        host.fail_once.set(true);
        assert!(present(&mut slot, &latest).is_err());
        assert_eq!(host.shown.get(), Some(first.surface));
        assert!(present(&mut slot, &latest).unwrap());
        assert_eq!(host.shown.get(), Some(latest.surface));
        assert!(!present(&mut slot, &latest).unwrap());
    }

    #[gpui::test]
    fn a_view_attaches_its_host_and_releases_both_when_dropped(cx: &mut TestAppContext) {
        let host = Rc::new(RecordingHost::default());
        let window = cx.add_window(|_, _| Empty);
        let platform_window = cx.test_window(window.into());
        let view = window
            .update(cx, |_, window, cx| {
                assert!(
                    ExternalSurfaceView::new(window, cx)
                        .is_err_and(|e| e.is::<UnsupportedExternalSurface>()),
                    "a platform without external surfaces says so"
                );
                ExternalSurfaceView::hosted_by(host.clone(), window, cx).unwrap()
            })
            .unwrap();
        assert_eq!(platform_window.attached_native_view_count(), 1);
        assert!(unsafe { view.present(&frame(1, 1)) }.unwrap());
        view.advance(2);
        assert_eq!(host.shown.get(), None);
        assert!(unsafe { view.present(&frame(2, 1)) }.unwrap());

        let kept = view.native_view().clone();
        drop(view);
        assert_eq!((host.shown.get(), host.clears.get()), (None, 2));
        assert_eq!(platform_window.attached_native_view_count(), 1);
        assert_eq!(
            Rc::strong_count(&host),
            2,
            "an attached view keeps its host"
        );
        drop(kept);
        assert_eq!(platform_window.attached_native_view_count(), 0);
        assert_eq!(Rc::strong_count(&host), 1);
    }
}
