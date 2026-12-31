use super::*;
use gpui::{SlidingLayer, px};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::time::Duration;

const SETTLE: Duration = Duration::from_secs(2);

fn container() -> (Retained<NSView>, Retained<CALayer>) {
    let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(300., 200.));
    let view: Retained<NSView> =
        unsafe { msg_send![msg_send![class!(NSView), alloc], initWithFrame: frame] };
    view.setWantsLayer(true);
    let layer: Option<Retained<CALayer>> = unsafe { msg_send![&*view, layer] };
    (view, layer.expect("layer backed"))
}

fn held(layer: &CALayer) -> f64 {
    let path = ns_string!("sublayerTransform.translation.x");
    let value: Retained<AnyObject> = unsafe { msg_send![layer, valueForKeyPath: path] };
    unsafe { msg_send![&*value, doubleValue] }
}

#[test]
fn a_touch_takes_the_animation_off_the_layer_and_holds_where_it_was() {
    let (view, layer) = container();
    let path = ns_string!("sublayerTransform.translation.x");
    let started = Instant::now();
    let mut slide = SlidingLayer {
        key: 1,
        motion: LayerMotion::Idle(300.),
    };
    slide.settle(px(-300.), SETTLE, started, |elapsed| {
        px(300. - 300. * elapsed.as_secs_f32())
    });
    drive(&view, &slide.motion);
    assert_eq!(held(&layer), -300., "the target waits under the animation");
    let animation = unsafe { layer.animationForKey(path) }.expect("attached");
    assert_eq!(animation.duration(), SETTLE.as_secs_f64());
    assert!(animation.isRemovedOnCompletion());
    let begun = CACurrentMediaTime() - started.elapsed().as_secs_f64();
    assert!((animation.beginTime() - begun).abs() < 0.05);

    slide.track(px(12.), started + SETTLE / 2);
    drive(&view, &slide.motion);
    assert!(unsafe { layer.animationForKey(path) }.is_none());
    assert!((held(&layer) - 12.).abs() < 0.1);
}

#[test]
fn a_settle_that_already_ended_only_holds_its_target() {
    let (view, layer) = container();
    let mut slide = SlidingLayer {
        key: 1,
        motion: LayerMotion::Idle(300.),
    };
    let ended = Instant::now().checked_sub(SETTLE).expect("uptime");
    slide.settle(px(40.), SETTLE, ended, |_| px(0.));
    drive(&view, &slide.motion);
    assert!(layer.animationKeys().is_none_or(|keys| keys.is_empty()));
    assert_eq!(held(&layer), 40.);
}

#[test]
fn a_stepped_clock_holds_the_layer_where_that_clock_is() {
    let (view, layer) = container();
    let started = Instant::now();
    let mut slide = SlidingLayer {
        key: 1,
        motion: LayerMotion::Idle(300.),
    };
    slide.settle(px(0.), SETTLE, started, |elapsed| {
        px(300. - 150. * elapsed.as_secs_f32())
    });
    drive(&view, &slide.motion);
    assert!(layer.animationKeys().is_some_and(|keys| !keys.is_empty()));
    assert!(plays_in_real_time());

    STEPPED_ANIMATION_CLOCK.set(Some((started, Duration::from_millis(800))));
    let real_time = plays_in_real_time();
    drive(&view, &slide.motion);
    STEPPED_ANIMATION_CLOCK.set(None);
    assert!(!real_time, "new slides are drawn inline");
    assert!(layer.animationKeys().is_none_or(|keys| keys.is_empty()));
    assert!((held(&layer) - 180.).abs() < 0.5, "at {}", held(&layer));
}
