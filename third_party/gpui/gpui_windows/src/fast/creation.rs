use std::{
    any::{Any, TypeId},
    cell::Cell,
    ffi::c_void,
};

use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::GWLP_USERDATA};

use crate::get_window_long;

thread_local! {
    static CREATING: Cell<Option<(TypeId, *mut c_void)>> = const { Cell::new(None) };
}

pub(crate) struct Creating(Option<(TypeId, *mut c_void)>);

impl Creating {
    pub(crate) unsafe fn from<C: Any>(context: *mut C) -> Self {
        Self(CREATING.replace(Some((TypeId::of::<C>(), context.cast()))))
    }
}

impl Drop for Creating {
    fn drop(&mut self) {
        CREATING.set(self.0.take());
    }
}

pub(crate) unsafe fn take_context<'a, C: Any>(hwnd: HWND) -> Option<&'a mut C> {
    if unsafe { get_window_long(hwnd, GWLP_USERDATA) } != 0 {
        return None;
    }
    let (_, context) = CREATING
        .get()
        .filter(|(kind, _)| *kind == TypeId::of::<C>())?;
    CREATING.set(None);
    Some(unsafe { &mut *context.cast::<C>() })
}

#[cfg(test)]
mod tests {
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::WindowsAndMessaging::{
            CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
            RegisterClassW, SendMessageW, WM_NCCREATE, WNDCLASSW,
        },
    };
    use windows::core::w;

    use super::{Creating, take_context};
    use crate::set_window_long;

    struct Context(Vec<HWND>);

    unsafe extern "system" fn procedure(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCREATE {
            let Some(context) = (unsafe { take_context::<Context>(hwnd) }) else {
                return LRESULT(0);
            };
            context.0.push(hwnd);
            unsafe { set_window_long(hwnd, GWLP_USERDATA, 1) };
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn create_with<C: 'static, R>(context: &mut C, create: impl FnOnce() -> R) -> R {
        let _creating = unsafe { Creating::from(context) };
        create()
    }

    fn create() -> windows::core::Result<HWND> {
        unsafe {
            CreateWindowExW(
                Default::default(),
                w!("gpui_fast_creation"),
                None,
                Default::default(),
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
    }

    #[test]
    fn only_the_window_being_made_gets_the_context() {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: w!("gpui_fast_creation"),
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
        let forged = CREATESTRUCTW {
            lpCreateParams: 0x10 as *mut _,
            ..Default::default()
        };
        let send = |hwnd| unsafe {
            SendMessageW(
                hwnd,
                WM_NCCREATE,
                None,
                Some(LPARAM(&raw const forged as isize)),
            )
        };

        let mut context = Context(Vec::new());
        let window = create_with(&mut context, create).unwrap();
        assert_eq!(context.0, [window]);

        assert_eq!(send(window), LRESULT(0));
        let mut other = Context(Vec::new());
        let second = create_with(&mut other, || {
            assert_eq!(send(window), LRESULT(0));
            create()
        })
        .unwrap();
        assert_eq!(context.0, [window]);
        assert_eq!(other.0, [second]);

        let kept = create_with(&mut 7u32, || {
            assert!(create().is_err());
            unsafe { take_context::<u32>(HWND::default()) }.copied()
        });
        assert_eq!(kept, Some(7));
        assert!(create().is_err());

        unsafe {
            DestroyWindow(window).unwrap();
            DestroyWindow(second).unwrap();
        }
    }

    #[test]
    fn a_window_made_inside_another_creation_gives_the_outer_context_back() {
        let taken = create_with(&mut 1u32, || {
            let inner = create_with(&mut 2u32, || {
                unsafe { take_context::<u32>(HWND::default()) }.copied()
            });
            let outer = unsafe { take_context::<u32>(HWND::default()) }.copied();
            let again = unsafe { take_context::<u32>(HWND::default()) }.copied();
            (inner, outer, again)
        });
        assert_eq!(taken, (Some(2), Some(1), None));
    }
}
