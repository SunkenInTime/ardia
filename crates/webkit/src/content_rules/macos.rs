pub mod extras;
#[deny(unused_imports)]
mod mac;
mod scripts;
#[cfg(test)]
mod selection;

pub use mac::{
    attach, configure, enter_if_requested, forget_strict_passes, host_trusted, is_filtering,
    loads_waiting, pass_strict, settings_changed, start, state, strict_blocks, unfinished_saves,
    user_filters_text, user_filters_text_if,
};

pub(crate) use mac::on_main_after;
#[cfg(any(test, feature = "test-hooks"))]
pub use mac::use_user_filters;

pub fn when_ready(seconds: f64, then: Box<dyn FnOnce()>) {
    let held = profile::gate::hold(profile::gate::Gate::ContentRules);
    mac::when_ready(
        seconds,
        Box::new(move || {
            drop(held);
            then();
        }),
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_classes_match_their_protocols() {
        use objc2::ClassType as _;
        crate::platform::native_audit::assert_conforms(
            super::scripts::Lookup::class(),
            &[c"WKScriptMessageHandlerWithReply"],
        );
    }
}
