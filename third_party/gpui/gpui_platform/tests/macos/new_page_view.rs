use super::*;

const FULL_SIZE: u32 = (1 << 1) | (1 << 4);

fn widget_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        ClassBuilder::new(c"RenderWidgetHostViewCocoa", class!(NSView))
            .expect("no Chromium in this process")
            .register()
    })
}

fn rect(width: f64, height: f64) -> Rect {
    Rect {
        x: 0.,
        y: 0.,
        width,
        height,
    }
}

pub fn a_page_view_made_between_resizes_is_fitted_when_asked() {
    let platform = MacPlatform::new_attached();
    let host = plain_host_window();
    let (_window, _) = open_hosted(&platform, 9925, &host, None);
    let container = AnyClass::get(c"GPUINativeViewContainer").expect("GPUI's container class");
    let windowed = rect(1184.2, 740.2);
    unsafe {
        let page: Retained<AnyObject> =
            msg_send![msg_send![class!(NSView), alloc], initWithFrame: windowed];
        let widget: Retained<AnyObject> = msg_send![widget_class(), new];
        let root: Retained<AnyObject> = msg_send![class!(CALayer), layer];
        let shown: Retained<AnyObject> = msg_send![class!(CALayer), layer];
        let _: () = msg_send![&*shown, setGeometryFlipped: Bool::YES];
        let _: () = msg_send![&*shown, setAnchorPoint: Point { x: 0., y: 0. }];
        let _: () = msg_send![&*shown, setAutoresizingMask: FULL_SIZE];
        let _: () = msg_send![&*root, addSublayer: &*shown];
        let _: () = msg_send![&*widget, setLayer: &*root];
        let _: () = msg_send![&*widget, setWantsLayer: Bool::YES];
        let _: () = msg_send![&*widget, setFrame: windowed];
        let _: () = msg_send![&*page, addSubview: &*widget];
        let drawn_in = || -> Rect { msg_send![&*shown, frame] };
        assert_eq!(
            drawn_in(),
            rect(1185., 741.),
            "Core Animation rounds a new page's layer up"
        );

        let nothing: *mut AnyObject = ptr::null_mut();
        let _: () = msg_send![container, gpui_v1_fitPage: nothing];
        let _: () = msg_send![container, gpui_v1_fitPage: &*page];
        assert_eq!(drawn_in(), windowed, "the page fits before any resize");

        for cycle in 1..=3 {
            for size in [rect(1496., 967.), windowed] {
                let _: () = msg_send![&*widget, setFrame: size];
                let _: () = msg_send![&*root, layoutIfNeeded];
                assert_eq!(drawn_in(), size, "full screen {cycle}");
            }
        }
    }
}
