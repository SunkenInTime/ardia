#[test]
fn native_classes_match_their_protocols() {
    use objc2::ClassType as _;
    crate::platform::native_audit::assert_conforms(
        super::PageDelegate::class(),
        &[c"WKNavigationDelegate", c"WKUIDelegate", c"_WKFindDelegate"],
    );
    crate::platform::native_audit::assert_conforms(
        super::Bridge::class(),
        &[c"WKScriptMessageHandler"],
    );
    crate::platform::native_audit::assert_signatures(
        super::PageDelegate::class(),
        &[
            ("_webView:didCountMatches:forString:", "v@:@Q@"),
            (
                "_webView:didFindMatches:forString:withMatchIndex:",
                "v@:@Q@q",
            ),
            ("_webView:didFailToFindString:", "v@:@@"),
            (
                "observeValueForKeyPath:ofObject:change:context:",
                "v@:@@@^v",
            ),
            (
                "_webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:completionHandler:",
                "v@:@@@@@?",
            ),
            (
                "webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:",
                "v@:@@@@?",
            ),
            ("_webViewFullscreenMayReturnToInline:", "v@:@"),
            (
                "_webView:queryPermission:forOrigin:completionHandler:",
                "v@:@@@@?",
            ),
        ],
    );
    crate::platform::native_audit::assert_signatures(
        super::ArdiaWKWebView::class(),
        &[
            ("hitTest:", "@@:{CGPoint=dd}"),
            ("viewDidHide", "v@:"),
            ("viewDidUnhide", "v@:"),
            ("viewDidMoveToWindow", "v@:"),
        ],
    );
}

fn drawn_pixels(width: isize, height: isize) -> objc2::rc::Retained<objc2_core_graphics::CGImage> {
    use objc2::AllocAnyThread as _;
    let bitmap = unsafe {
        objc2_app_kit::NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            objc2_app_kit::NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width,
            height,
            8,
            4,
            true,
            false,
            objc2_app_kit::NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .expect("a bitmap was made");
    bitmap.CGImage().expect("the bitmap has pixels")
}

#[test]
fn a_tab_snapshot_encodes_to_jpeg_on_a_worker_thread() {
    let pixels = drawn_pixels(4, 3);
    let caller = std::thread::current().id();
    let (encoded_on, jpeg) = std::thread::spawn(move || {
        (
            std::thread::current().id(),
            super::commands::jpeg_of_for_test(pixels),
        )
    })
    .join()
    .expect("the worker finished");
    assert_ne!(encoded_on, caller);
    let jpeg = jpeg.expect("the snapshot encoded");
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
}

#[test]
fn an_empty_snapshot_hands_no_pixels_to_the_worker() {
    let empty = objc2_app_kit::NSImage::new();
    assert!(super::commands::snapshot_pixels_for_test(&empty).is_none());
}

#[test]
fn a_drawn_snapshot_hands_its_pixels_to_the_worker() {
    let pixels = drawn_pixels(2, 2);
    let image = objc2_app_kit::NSImage::initWithCGImage_size(
        <objc2_app_kit::NSImage as objc2::AllocAnyThread>::alloc(),
        &pixels,
        objc2_foundation::NSSize::new(2.0, 2.0),
    );
    let handed =
        super::commands::snapshot_pixels_for_test(&image).expect("pixels were handed over");
    assert_eq!(objc2_core_graphics::CGImage::width(Some(&handed)), 2);
}

mod closed_views_outlive_fullscreen_controllers {
    use std::cell::RefCell;
    use std::rc::Rc;

    use objc2::rc::{Retained, Weak, autoreleasepool};
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{AnyThread, define_class, msg_send};

    use super::super::fullscreen::{outlive_controller, own_controller};

    type Closed = Rc<RefCell<Vec<Weak<AnyObject>>>>;

    struct Dying {
        needs: Closed,
        met_a_dead_view: Rc<RefCell<bool>>,
    }

    impl Drop for Dying {
        fn drop(&mut self) {
            let dead = self.needs.borrow().iter().any(|view| view.load().is_none());
            *self.met_a_dead_view.borrow_mut() |= dead;
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = AnyThread]
        #[name = "ArdiaTestFullscreenController"]
        #[ivars = Dying]
        struct Controller;
    );

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        Show(usize),
        Close(usize),
        LetGo(usize),
    }

    const STEPS: [Step; 6] = [
        Step::Show(0),
        Step::Show(1),
        Step::Close(0),
        Step::Close(1),
        Step::LetGo(0),
        Step::LetGo(1),
    ];

    fn walk(order: &[Step]) {
        let met_a_dead_view = Rc::new(RefCell::new(false));
        let mut views: [Option<Retained<AnyObject>>; 2] =
            [(); 2].map(|()| Some(Retained::into_super(NSObject::new())));
        let watched = [0, 1].map(|at: usize| Weak::from_retained(views[at].as_ref().unwrap()));
        let needs: [Closed; 2] = Default::default();
        let mut shown = [false; 2];
        let mut controllers = [0, 1].map(|at: usize| {
            let this = Controller::alloc().set_ivars(Dying {
                needs: needs[at].clone(),
                met_a_dead_view: met_a_dead_view.clone(),
            });
            let this: Retained<Controller> = unsafe { msg_send![super(this), init] };
            Some(this)
        });
        for step in order {
            match *step {
                Step::Show(at) => {
                    if let (Some(view), Some(controller)) = (&views[at], &controllers[at]) {
                        own_controller(controller, view);
                        shown[at] = true;
                    }
                }
                Step::Close(at) => {
                    let view = views[at].take().expect("a view closes once");
                    for controller in controllers.iter().flatten() {
                        outlive_controller(controller, &view);
                    }
                    needs[at].borrow_mut().push(Weak::from_retained(&view));
                }
                Step::LetGo(at) => drop(controllers[at].take()),
            }
            for at in [0, 1] {
                let other = 1 - at;
                let closed = views[at].is_none();
                let own_lives = controllers[at].is_some();
                let alive = watched[at].load().is_some();
                assert!(
                    alive || (closed && !own_lives),
                    "{at} went early: {order:?}"
                );
                if closed && !own_lives && (controllers[other].is_none() || shown[other]) {
                    let claimed_later = order.iter().position(|step| *step == Step::Show(other))
                        > order.iter().position(|step| *step == Step::Close(at));
                    let waits = claimed_later && controllers[other].is_some();
                    assert!(!alive || waits, "{at} is kept for nothing: {order:?}");
                }
            }
        }
        assert!(!*met_a_dead_view.borrow(), "{order:?}");
        assert!(
            watched.iter().all(|view| view.load().is_none()),
            "{order:?}"
        );
    }

    fn every_order(done: &mut Vec<Step>, walked: &mut usize) {
        if done.len() == STEPS.len() {
            autoreleasepool(|_| walk(done));
            *walked += 1;
            return;
        }
        for step in STEPS {
            if !done.contains(&step) {
                done.push(step);
                every_order(done, walked);
                done.pop();
            }
        }
    }

    #[test]
    fn in_every_order_of_showing_closing_and_letting_go() {
        let mut walked = 0;
        every_order(&mut Vec::new(), &mut walked);
        assert_eq!(walked, 720);
    }
}
