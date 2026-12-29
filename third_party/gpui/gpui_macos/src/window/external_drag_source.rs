use super::{MacWindowState, send_file_drop_event};
use gpui::FileDropEvent;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol},
};
use objc2_app_kit::{NSDragOperation, NSDraggingContext, NSDraggingSource};
use objc2_foundation::NSPoint;
use parking_lot::Mutex;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

thread_local! {
    static SOURCES_IN_FLIGHT: RefCell<Vec<Retained<ExternalDragSource>>> =
        const { RefCell::new(Vec::new()) };
}

pub(super) struct ExternalDragSourceIvars {
    window_state: Weak<Mutex<MacWindowState>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUIExternalDragSource"]
    #[ivars = ExternalDragSourceIvars]
    pub(super) struct ExternalDragSource;

    unsafe impl NSObjectProtocol for ExternalDragSource {}

    unsafe impl NSDraggingSource for ExternalDragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operation_mask(
            &self,
            _session: *mut AnyObject,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            let operation = match context {
                NSDraggingContext::OutsideApplication => NSDragOperation::Copy,
                _ => NSDragOperation::Copy | NSDragOperation::Move,
            };
            log::debug!(
                "external drag source operation mask: context={}, operation={}",
                context.0,
                operation.bits()
            );
            operation
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: *mut AnyObject, _point: NSPoint, operation: NSDragOperation) {
            log::debug!("external drag ended: operation={}", operation.bits());
            if let Some(window_state) = self.ivars().window_state.upgrade() {
                {
                    let mut lock = window_state.lock();
                    lock.synthetic_drag_counter += 1;
                    lock.last_left_mouse_down_event = None;
                }
                let _ = send_file_drop_event(window_state, FileDropEvent::Ended);
            }
            let finished = SOURCES_IN_FLIGHT.with_borrow_mut(|sources| {
                sources
                    .iter()
                    .position(|source| std::ptr::eq(&**source, self))
                    .map(|index| sources.swap_remove(index))
            });
            drop(finished);
        }
    }
);

impl ExternalDragSource {
    pub(super) fn begin(
        window_state: &Rc<Mutex<MacWindowState>>,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ExternalDragSourceIvars {
            window_state: Rc::downgrade(window_state),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        SOURCES_IN_FLIGHT.with_borrow_mut(|sources| sources.push(this.clone()));
        this
    }

    pub(super) fn drags_from(
        source: *const AnyObject,
        window_state: &Rc<Mutex<MacWindowState>>,
    ) -> bool {
        SOURCES_IN_FLIGHT.with_borrow(|sources| {
            sources.iter().any(|candidate| {
                std::ptr::eq(Retained::as_ptr(candidate).cast(), source)
                    && std::ptr::eq(
                        candidate.ivars().window_state.as_ptr(),
                        Rc::as_ptr(window_state),
                    )
            })
        })
    }

    pub(super) fn abandon(&self) {
        SOURCES_IN_FLIGHT.with_borrow_mut(|sources| {
            sources.retain(|source| !std::ptr::eq(&**source, self));
        });
    }
}

#[doc(hidden)]
pub fn external_drag_sources_in_flight() -> Vec<Retained<AnyObject>> {
    SOURCES_IN_FLIGHT.with_borrow(|sources| {
        sources
            .iter()
            .map(|source| Retained::into_super(Retained::into_super(source.clone())))
            .collect()
    })
}
