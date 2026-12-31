use super::liquid_glass::with_disabled_actions;
use gpui::{LayerMotion, STEPPED_ANIMATION_CLOCK};
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::NSView;
use objc2_foundation::{NSArray, ns_string};
use objc2_quartz_core::{
    CACurrentMediaTime, CAFrameRateRange, CAKeyframeAnimation, CALayer, CAMediaTiming,
};
use std::time::Instant;

#[cfg(test)]
mod tests;

pub(super) fn plays_in_real_time() -> bool {
    STEPPED_ANIMATION_CLOCK.get().is_none()
}

pub(super) fn drive(container: &NSView, motion: &LayerMotion) {
    let layer: Option<Retained<CALayer>> = unsafe { msg_send![container, layer] };
    let Some(layer) = layer.filter(|_| motion.rest().is_finite()) else {
        return;
    };
    let path = ns_string!("sublayerTransform.translation.x");
    let number = |offset: f32| -> Retained<AnyObject> {
        unsafe { msg_send![class!(NSNumber), numberWithDouble: f64::from(offset)] }
    };
    with_disabled_actions(|| {
        layer.removeAnimationForKey(path);
        let stepped = STEPPED_ANIMATION_CLOCK.get();
        let held = stepped.map_or(motion.rest(), |(base, ahead)| motion.offset(base + ahead));
        let rest = number(held);
        let _: () = unsafe { msg_send![&*layer, setValue: &*rest, forKeyPath: path] };
        let playing = motion.animation(Instant::now());
        let Some(settle) = playing.filter(|_| stepped.is_none()) else {
            return;
        };
        let values: Vec<_> = settle.keyframes.iter().map(|at| number(*at)).collect();
        let animation = CAKeyframeAnimation::animationWithKeyPath(Some(path));
        unsafe { animation.setValues(Some(&NSArray::from_retained_slice(&values))) };
        let begun = CACurrentMediaTime() - settle.begin_time.elapsed().as_secs_f64();
        animation.setBeginTime(layer.convertTime_fromLayer(begun, None));
        animation.setDuration(settle.duration.as_secs_f64());
        animation.setPreferredFrameRateRange(CAFrameRateRange::new(80., 120., 120.));
        layer.addAnimation_forKey(&animation, Some(path));
    });
}
