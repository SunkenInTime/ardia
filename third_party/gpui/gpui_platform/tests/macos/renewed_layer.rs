use super::*;
use std::time::Instant;

const DRAWABLES: usize = 3;
const HEALTHY_FRAMES: usize = 240;
const STALLED: std::time::Duration = std::time::Duration::from_secs(2);
const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(30);

fn layer_of(view: *mut AnyObject) -> *mut AnyObject {
    unsafe { msg_send![view, layer] }
}

fn looks(layer: *mut AnyObject) -> String {
    unsafe {
        let size: Size2 = msg_send![layer, drawableSize];
        let scale: f64 = msg_send![layer, contentsScale];
        let format: usize = msg_send![layer, pixelFormat];
        let opaque: Bool = msg_send![layer, isOpaque];
        let count: usize = msg_send![layer, maximumDrawableCount];
        let mask: u32 = msg_send![layer, autoresizingMask];
        format!("{size:?} {scale} {format} {opaque:?} {count} {mask}")
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Size2 {
    width: f64,
    height: f64,
}

unsafe impl objc2::Encode for Size2 {
    const ENCODING: objc2::Encoding =
        objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

fn screen_is_locked() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> *mut AnyObject;
    }
    unsafe {
        let Some(session) = Retained::from_raw(CGSessionCopyCurrentDictionary()) else {
            return true;
        };
        let locked: *mut AnyObject =
            msg_send![&*session, objectForKey: &*ns_string(c"CGSSessionScreenIsLocked")];
        !locked.is_null() && msg_send![locked, boolValue]
    }
}

fn page_beneath(view: *mut AnyObject) -> Retained<AnyObject> {
    unsafe {
        let page: Retained<AnyObject> = msg_send![class!(NSView), new];
        let _: () = msg_send![&*page, setWantsLayer: Bool::YES];
        let _: () = msg_send![view, addSubview: &*page];
        page
    }
}

pub fn a_link_whose_drawables_never_come_back_draws_again() {
    let platform = MacPlatform::new_attached();
    let host = display_link_host();
    let _: () = unsafe { msg_send![&*host, orderFrontRegardless] };
    let (window, view) = open_hosted(&platform, 152, &host, None);
    let window: Rc<dyn PlatformWindow> = window.into();
    set_host_visible(&host, true);
    let state = window.debug_state();
    if state["frame_source"]["kind"] != "CAMetalDisplayLink"
        || state["present_mode"]["direct_present"] != true
    {
        return;
    }
    let pages = [page_beneath(view), page_beneath(view)];
    let link_frames = Rc::new(Cell::new(0usize));
    window.on_request_frame(Box::new({
        let (weak, wake) = (Rc::downgrade(&window), window.frame_waker().unwrap());
        let link_frames = link_frames.clone();
        move |options| {
            weak.upgrade().unwrap().draw(&first_frame_scene());
            if options.target_presented_at.is_some() {
                link_frames.set(link_frames.get() + 1);
            }
            wake();
        }
    }));
    let keeps_drawing = || {
        let started = Instant::now();
        let mut from = link_frames.get();
        let mut last = (from, started);
        while link_frames.get() < from + HEALTHY_FRAMES {
            if started.elapsed() >= HANG_GUARD {
                return false;
            }
            run_main_queue(0.02);
            if link_frames.get() != last.0 {
                last = (link_frames.get(), Instant::now());
            } else if last.1.elapsed() >= STALLED {
                window.recover_frame_source();
                from = link_frames.get();
                last = (from, Instant::now());
            }
        }
        true
    };
    window.schedule_frame();
    let link_delivers = !screen_is_locked();
    if link_delivers {
        assert!(keeps_drawing(), "a healthy link: {}", window.debug_state());
    }

    let (layer, looked) = (layer_of(view), looks(layer_of(view)));
    let mut recoveries = 0;
    if link_delivers {
        gpui_macos::keep_link_drawables(&*window, DRAWABLES).expect("keep the drawables");
        let started = Instant::now();
        let mut stalled_at = started;
        while gpui_macos::kept_link_drawables(&*window).unwrap() < DRAWABLES {
            assert!(started.elapsed() < HANG_GUARD, "{}", window.debug_state());
            run_main_queue(0.02);
            if stalled_at.elapsed() >= STALLED {
                window.recover_frame_source();
                recoveries += 1;
                stalled_at = Instant::now();
            }
        }
        run_main_queue(0.1);
        let silent_at = link_frames.get();
        run_main_queue(0.4);
        let state = window.debug_state();
        assert_eq!(
            link_frames.get(),
            silent_at,
            "the link goes silent: {state}"
        );
        assert_eq!(state["frame_source"]["attached"], true, "{state}");
        assert_eq!(state["frame_source"]["paused"], false, "{state}");
    }

    assert!(recoveries <= 2, "{recoveries} recoveries before the check");
    for _ in recoveries..2 {
        assert!(window.recover_frame_source());
        run_main_queue(0.2);
    }
    let hold = gpui_macos::hold_drawable_fetches(&*window).expect("hold the fetch");
    assert!(window.recover_frame_source());
    run_main_queue(0.1);
    assert_eq!(
        layer_of(view),
        layer,
        "the old picture stays until the new layer has one"
    );
    for visible in [false, false, true, true, true, false, true] {
        set_host_visible(&host, visible);
        assert_eq!(window.recover_frame_source(), visible);
        assert_eq!(layer_of(view), layer, "recovery while visible={visible}");
        for page in &pages {
            let child = layer_of(Retained::as_ptr(page).cast_mut());
            let parent: *mut AnyObject = unsafe { msg_send![child, superlayer] };
            assert_eq!(parent, layer, "pages stay with the last picture");
        }
    }
    assert!(run_main_queue_until(|| {
        window.debug_state()["renderer"]["drawable_acquisition_pending"] == true
    }));
    assert_eq!(layer_of(view), layer, "still waiting after restoration");
    let gpu = gpui_macos::stall_gpu_queue(&*window).expect("hold the GPU");
    drop(hold);
    assert!(
        run_main_queue_until(|| window.debug_state()["renderer"]["deferred_presents_pending"] == 1),
        "the first frame waits for the GPU: {}",
        window.debug_state()
    );
    assert_eq!(layer_of(view), layer, "a frame the GPU still holds");
    gpu.release();
    assert!(
        run_main_queue_until(|| layer_of(view) != layer),
        "the first frame brings the new layer: {}",
        window.debug_state()
    );
    run_main_queue(0.1);
    let state = window.debug_state();
    assert_eq!(
        state["frame_source"]["attached"], true,
        "a window that wants more frames gets its link without input: {state}"
    );
    let revived_from = link_frames.get();
    assert!(
        !link_delivers || keeps_drawing(),
        "the link draws again after three recoveries, not only {} frames in 30 s: {}",
        link_frames.get() - revived_from,
        window.debug_state()
    );
    assert_eq!(looks(layer_of(view)), looked);
    let positions = pages.each_ref().map(|page| unsafe {
        let page = layer_of(Retained::as_ptr(page).cast_mut());
        let above: *mut AnyObject = msg_send![page, superlayer];
        assert_eq!(above, layer_of(view), "a page moves into the new layer");
        let all: *mut AnyObject = msg_send![above, sublayers];
        let position: usize = msg_send![all, indexOfObjectIdenticalTo: page];
        position
    });
    assert!(
        positions.is_sorted(),
        "pages keep their order: {positions:?}"
    );
    gpui_macos::wait_for_last_frame(&*window).expect("the last frame renders");
    println!("attached_macos: a new layer, link delivers here: {link_delivers}");
    set_host_visible(&host, false);
    let _: () = unsafe { msg_send![&*host, orderOut: ptr::null_mut::<AnyObject>()] };
}
