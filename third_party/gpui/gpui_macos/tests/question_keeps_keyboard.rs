#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use gpui::{
        Bounds, EmptyView, Platform, TitlebarOptions, WindowHandle, WindowId, WindowKind,
        WindowParams, point, px, size,
    };
    use gpui_macos::MacPlatform;
    use objc2::{
        ClassType as _, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::Retained,
        runtime::{AnyClass, AnyObject, ClassBuilder, Sel},
        sel,
    };
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSEventMask, NSView,
        NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint, NSRect, NSSize};
    use raw_window_handle::RawWindowHandle;
    use std::{
        cell::Cell,
        rc::Rc,
        sync::{
            Mutex, OnceLock,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    if std::env::var_os("CI").is_none() && std::env::var_os("ARDIA_TEST_DESKTOP").is_none() {
        println!("skipped: takes the keyboard; set ARDIA_TEST_DESKTOP=1 on a Mac nobody is using");
        return;
    }

    static ASKED: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    static IN_FRONT: AtomicBool = AtomicBool::new(false);
    static WINDOW_CLASS: OnceLock<&'static AnyClass> = OnceLock::new();

    define_class!(
        #[unsafe(super(NSApplication))]
        #[thread_kind = MainThreadOnly]
        struct App;

        impl App {
            #[unsafe(method(isActive))]
            fn is_active(&self) -> bool {
                IN_FRONT.load(Ordering::Relaxed)
            }
        }
    );

    define_class!(
        #[unsafe(super(NSWindow))]
        #[thread_kind = MainThreadOnly]
        struct Question;

        impl Question {
            #[unsafe(method(makeKeyAndOrderFront:))]
            fn make_key_and_order_front(&self, sender: Option<&AnyObject>) {
                ASKED.lock().unwrap().push("question");
                let _: () = unsafe { msg_send![super(self), makeKeyAndOrderFront: sender] };
            }
        }
    );

    extern "C" fn counted(this: &AnyObject, _: Sel, sender: *mut AnyObject) {
        ASKED.lock().unwrap().push("window");
        let above = *WINDOW_CLASS.get().unwrap();
        let _: () = unsafe { msg_send![super(this, above), makeKeyAndOrderFront: sender] };
    }

    let main_thread = MainThreadMarker::new().unwrap();
    let app: Retained<App> = unsafe { msg_send![App::class(), sharedApplication] };
    let macos_put_it_in_front = || -> bool { unsafe { msg_send![super(&*app), isActive] } };
    let platform = MacPlatform::new(false);
    let window = platform
        .open_window(
            WindowHandle::<EmptyView>::new(WindowId::from(1u64)).into(),
            WindowParams {
                bounds: Bounds::new(point(px(80.), px(80.)), size(px(640.), px(480.))),
                titlebar: Some(TitlebarOptions {
                    appears_transparent: true,
                    ..Default::default()
                }),
                kind: WindowKind::Normal,
                is_movable: true,
                app_owns_titlebar_drag: false,
                restore_position: false,
                is_resizable: true,
                is_minimizable: true,
                focus: false,
                show: false,
                icon: None,
                display_id: None,
                app_id: None,
                window_min_size: None,
                tabbing_identifier: None,
                use_display_p3: false,
                deep_color: false,
                host_window: None,
            },
        )
        .unwrap();
    let RawWindowHandle::AppKit(handle) = window.window_handle().unwrap().as_raw() else {
        panic!("expected an AppKit window");
    };
    let native = unsafe { handle.ns_view.cast::<NSView>().as_ref() }
        .window()
        .unwrap();
    WINDOW_CLASS.set(native.class()).unwrap();
    let mut class = ClassBuilder::new(c"CountedWindow", native.class()).unwrap();
    unsafe {
        class.add_method(
            sel!(makeKeyAndOrderFront:),
            counted as extern "C" fn(_, _, _),
        );
        AnyObject::set_class(&native, class.register());
    }
    let question: Retained<Question> = unsafe {
        msg_send![
            super(Question::alloc(main_thread).set_ivars(())),
            initWithContentRect: NSRect::new(NSPoint::new(0., 0.), NSSize::new(260., 218.)),
            styleMask: NSWindowStyleMask::Titled,
            backing: NSBackingStoreType::Buffered,
            defer: false
        ]
    };
    unsafe { question.setReleasedWhenClosed(false) };
    let pump = |seconds| {
        let end = NSDate::dateWithTimeIntervalSinceNow(seconds);
        while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            Some(&end),
            unsafe { NSDefaultRunLoopMode },
            true,
        ) {
            app.sendEvent(&event);
        }
    };
    let asked_when_activated = || {
        ASKED.lock().unwrap().clear();
        window.activate();
        let activated = Rc::new(Cell::new(false));
        platform
            .foreground_executor()
            .spawn({
                let activated = activated.clone();
                async move { activated.set(true) }
            })
            .detach();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !activated.get() {
            assert!(Instant::now() < deadline, "the activation never ran");
            pump(0.05);
        }
        pump(0.3);
        std::mem::take(&mut *ASKED.lock().unwrap())
    };
    assert_eq!(asked_when_activated(), ["window"], "nothing asks");
    let session = app.beginModalSessionForWindow(&question);
    assert!(app.modalWindow().is_some(), "the question blocks the app");
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    pump(1.);
    let mut confirmed = 0;
    for in_front in [false, true, false, true] {
        IN_FRONT.store(in_front, Ordering::Relaxed);
        let asked = asked_when_activated();
        if macos_put_it_in_front() {
            let holder = app.keyWindow().expect("an app in front has a key window");
            assert!(
                std::ptr::eq(&*holder, &**question),
                "macOS says another window has the keyboard"
            );
            assert!(
                !native.isKeyWindow(),
                "macOS says the window behind the question has the keyboard"
            );
            confirmed += 1;
        }
        assert_eq!(
            asked,
            ["window", "question"],
            "the window comes to the front, and the question always asks last"
        );
    }
    unsafe { app.endModalSession(session) };
    question.orderOut(None);
    assert!(
        !asked_when_activated().contains(&"question"),
        "the question is answered"
    );
    if std::env::var_os("ARDIA_REQUIRE_KEYBOARD").is_some() {
        assert_eq!(
            confirmed, 4,
            "macOS has to say who has the keyboard every time"
        );
    }
    match confirmed {
        0 => println!(
            "the question asks for the keyboard last; who has it wasn't checked, because macOS didn't put this app in front"
        ),
        _ => println!("macOS says the question has the keyboard, {confirmed} of 4 times"),
    }
}
