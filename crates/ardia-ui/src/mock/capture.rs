use ardia_state::WindowId;

use super::{HostCall, MockUiHost};
use crate::host_data::HostTopics;
use crate::window::capture::{CaptureCommand, CapturePreview, CaptureRect, CaptureTo};

impl MockUiHost {
    pub(super) fn close_capture(&self, call: HostCall) {
        {
            let mut recorded = self.recorded.lock();
            recorded.capture_shown = None;
            recorded.calls.push(call);
        }
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
    }

    pub(super) fn take_capture_area(
        &self,
        window: WindowId,
        frame: u64,
        area: CaptureRect,
        to: CaptureTo,
    ) {
        self.close_capture(match to {
            CaptureTo::Clipboard => HostCall::CaptureArea {
                window,
                frame,
                area,
            },
            CaptureTo::File => HostCall::SaveCaptureArea {
                window,
                frame,
                area,
            },
        });
    }

    pub(super) fn run_capture_command(&self, command: CaptureCommand) {
        match command {
            CaptureCommand::End(window) => {
                self.close_capture(HostCall::EndCapture(window));
            }
            CaptureCommand::Scrolled { window, .. } => {
                if let Some(shown) = self.recorded.lock().capture_shown.as_mut() {
                    shown.current = false;
                }
                self.record(HostCall::CaptureScrolled(window));
            }
            CaptureCommand::Refresh(window) => {
                self.record(HostCall::RefreshCapture(window));
            }
            CaptureCommand::Hold { window, held } => {
                self.record(HostCall::HoldCapture(window, held));
            }
            CaptureCommand::Lookup { window, ask, point } => {
                self.record(HostCall::CaptureLookup { window, ask, point });
            }
            CaptureCommand::Preview { window, page } => {
                if let Some(shown) = self.recorded.lock().capture_shown.as_mut() {
                    shown.preview = Some(CapturePreview::Taking);
                }
                self.record(HostCall::PreviewCapture(window, page));
            }
            CaptureCommand::Retake(window) => {
                if let Some(shown) = self.recorded.lock().capture_shown.as_mut() {
                    shown.preview = None;
                    shown.current = false;
                }
                self.record(HostCall::RetakeCapture(window));
            }
            CaptureCommand::Deliver { window, to } => {
                self.close_capture(HostCall::DeliverCapture(window, to));
            }
        }
    }
}
