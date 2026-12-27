use objc2::msg_send;
use objc2::runtime::AnyObject;

use crate::main_thread::mac::app_active;

pub(super) fn bring(window: &AnyObject) {
    bring_with(window, app_active(), |window| {
        ardia_engine::macos::platform::bring_little_window_here(ardia_engine::NativeWindowHandle(
            std::ptr::from_ref(window).cast_mut().cast(),
        ));
    });
}

fn bring_with(window: &AnyObject, active: bool, show_here: impl FnOnce(&AnyObject)) {
    let in_sight: bool = unsafe { msg_send![window, isOnActiveSpace] };
    if in_sight {
        return;
    }
    show_here(window);
    if active {
        ardia_engine::macos::platform::give_keyboard(ardia_engine::NativeWindowHandle(
            std::ptr::from_ref(window).cast_mut().cast(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use objc2::rc::Retained;
    use objc2::runtime::NSObject;
    use objc2::{AnyThread, DefinedClass, define_class};

    use super::*;

    #[derive(Default)]
    struct Calls {
        in_sight: bool,
        steps: RefCell<Vec<&'static str>>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "ArdiaLittleWindowSpaceProbe"]
        #[ivars = Calls]
        struct Probe;

        impl Probe {
            #[unsafe(method(isOnActiveSpace))]
            fn on_active_space(&self) -> bool {
                self.ivars().in_sight
            }

            #[unsafe(method(makeKeyWindow))]
            fn make_key(&self) {
                self.ivars().steps.borrow_mut().push("keyboard");
            }
        }
    );

    #[test]
    fn a_window_out_of_sight_comes_here_and_keeps_the_keyboard_ardia_has() {
        for (in_sight, active, expected) in [
            (true, false, &[][..]),
            (true, true, &[]),
            (false, false, &["here"]),
            (false, true, &["here", "keyboard"]),
        ] {
            let this = Probe::alloc().set_ivars(Calls {
                in_sight,
                ..Calls::default()
            });
            let window: Retained<Probe> = unsafe { msg_send![super(this), init] };
            bring_with(&window, active, |_| {
                window.ivars().steps.borrow_mut().push("here");
            });
            assert_eq!(
                *window.ivars().steps.borrow(),
                expected,
                "in sight {in_sight}, active {active}"
            );
        }
    }
}
