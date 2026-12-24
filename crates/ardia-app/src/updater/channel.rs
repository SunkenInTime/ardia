use std::sync::Arc;

use ardia_ui::host::UpdateChannel;
use parking_lot::Mutex;

#[derive(Clone, Default)]
pub(super) struct SharedChannel(Arc<Mutex<Option<UpdateChannel>>>);

impl SharedChannel {
    pub(super) fn set(&self, channel: UpdateChannel) {
        *self.0.lock() = Some(channel);
    }

    pub(super) fn get(&self) -> Option<UpdateChannel> {
        *self.0.lock()
    }
}

pub(crate) fn channel_for_reports() -> impl Fn() -> Option<&'static str> + Send + 'static {
    let channel = super::CHANNEL.with(Clone::clone);
    move || channel.get().map(channel_name)
}

pub(super) fn saved_channel() -> UpdateChannel {
    chosen_channel(
        super::platform::default_string(super::CHANNEL_DEFAULTS_KEY).as_deref(),
        super::platform::build_channel,
    )
}

pub fn display_version(version: &str) -> String {
    let Some(at) = version.rfind("-nightly.") else {
        return version.to_owned();
    };
    let number = &version[at + "-nightly.".len()..];
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return version.to_owned();
    }
    format!("{} Nightly {number}", &version[..at])
}

pub fn channel_of_version(version: &str) -> UpdateChannel {
    match version.rsplit_once("-nightly.") {
        Some((_, number)) if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => {
            UpdateChannel::Nightly
        }
        _ => UpdateChannel::Stable,
    }
}

pub fn chosen_channel(saved: Option<&str>, build: impl FnOnce() -> UpdateChannel) -> UpdateChannel {
    saved.and_then(channel_named).unwrap_or_else(build)
}

pub fn remember_build_channel(
    build: UpdateChannel,
    saved: impl Fn(&str) -> Option<String>,
    save: impl Fn(&str, &str),
) {
    if saved(super::CHANNEL_DEFAULTS_KEY).is_none() {
        save(super::CHANNEL_DEFAULTS_KEY, channel_name(build));
    }
}

pub fn channel_named(name: &str) -> Option<UpdateChannel> {
    match name {
        "stable" => Some(UpdateChannel::Stable),
        "nightly" => Some(UpdateChannel::Nightly),
        _ => None,
    }
}

pub fn channel_name(channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Stable => "stable",
        UpdateChannel::Nightly => "nightly",
    }
}

pub fn feed_configured(feed: &str, key: &str) -> bool {
    is_safe_feed(feed) && !key.trim().is_empty()
}

pub fn is_safe_feed(feed: &str) -> bool {
    url::Url::parse(feed.trim()).is_ok_and(|feed| match feed.scheme() {
        "https" => feed.host().is_some(),
        "http" => feed.host().is_some_and(|host| match host {
            url::Host::Domain(name) => name == "localhost",
            url::Host::Ipv4(address) => address.is_loopback(),
            url::Host::Ipv6(address) => address.is_loopback(),
        }),
        _ => false,
    })
}

pub fn accepted_test_feed(feed: &str, test_copy: bool) -> Option<String> {
    let feed = feed.trim();
    (test_copy && is_safe_feed(feed)).then(|| feed.to_owned())
}

pub fn is_test_copy(scratch: bool, debug: bool, bundle_id: Option<&str>) -> bool {
    scratch || debug || bundle_id.is_some_and(|id| id != crate::cli::RELEASE_BUNDLE_ID)
}

static TEST_COPY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn note_test_copy(scratch: bool) {
    let bundle_id = crate::cli::main_bundle_id();
    let is_test = is_test_copy(scratch, cfg!(debug_assertions), bundle_id.as_deref());
    TEST_COPY.store(is_test, std::sync::atomic::Ordering::Release);
}

pub(super) fn runs_as_test_copy() -> bool {
    TEST_COPY.load(std::sync::atomic::Ordering::Acquire)
}

pub fn allowed_channels(channel: UpdateChannel) -> &'static [&'static str] {
    match channel {
        UpdateChannel::Nightly => &["nightly"],
        UpdateChannel::Stable => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_and_this_computer_can_serve_a_feed() {
        for (feed, safe) in [
            ("https://ardia.dev/appcast.xml", true),
            (" https://ardia.dev/appcast.xml ", true),
            ("http://127.0.0.1:4390/appcast.xml", true),
            ("http://localhost/appcast.xml", true),
            ("http://[::1]:4390/", true),
            ("http://ardia.dev/appcast.xml", false),
            ("http://127.0.0.1@ardia.dev/appcast.xml", false),
            ("http://localhost.ardia.dev/appcast.xml", false),
            ("http://192.168.0.2/appcast.xml", false),
            ("file:///appcast.xml", false),
            ("ardia.dev/appcast.xml", false),
            ("", false),
        ] {
            assert_eq!(is_safe_feed(feed), safe, "{feed:?}");
        }
    }

    #[test]
    fn an_accepted_test_feed_is_handed_on_without_the_spaces_around_it() {
        let feed = "http://127.0.0.1:4390/";
        for given in [feed, " http://127.0.0.1:4390/", "http://127.0.0.1:4390/ \n"] {
            assert_eq!(accepted_test_feed(given, true).as_deref(), Some(feed));
            assert_eq!(accepted_test_feed(given, false), None);
        }
        assert_eq!(accepted_test_feed(" http://ardia.dev/ ", true), None);
        assert_eq!(accepted_test_feed(" ", true), None);
    }

    #[test]
    fn an_installed_release_is_never_a_test_copy() {
        let release = Some(crate::cli::RELEASE_BUNDLE_ID);
        let carry_over = Some("com.ardia.browser.carryover");
        for (scratch, debug, bundle_id, test_copy) in [
            (false, false, release, false),
            (false, false, None, false),
            (true, false, release, true),
            (true, false, None, true),
            (false, true, release, true),
            (false, false, carry_over, true),
        ] {
            assert_eq!(
                is_test_copy(scratch, debug, bundle_id),
                test_copy,
                "{scratch} {debug} {bundle_id:?}"
            );
        }
    }

    #[test]
    fn reports_wait_for_the_saved_channel_and_follow_switches_across_threads() {
        let report = channel_for_reports();
        assert_eq!(report(), None);
        super::super::CHANNEL.with(|current| {
            current.set(chosen_channel(Some("nightly"), || UpdateChannel::Stable));
            std::thread::scope(|scope| {
                assert_eq!(scope.spawn(&report).join().unwrap(), Some("nightly"));
                current.set(UpdateChannel::Stable);
                assert_eq!(scope.spawn(&report).join().unwrap(), Some("stable"));
            });
        });
    }
}
