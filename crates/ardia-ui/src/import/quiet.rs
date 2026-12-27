use gpui::{ParentElement, Styled, div};

use super::ImportWindowView;
use crate::platform::{Platform, PlatformProfile};
use crate::platform_copy::import_part_not_answered;
use crate::primitives::controls::{Notice, NoticeTone};
use crate::scale::px;
use ardia_theme::tokens::space;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuietPart {
    pub title: &'static str,
    pub key: bool,
}

pub fn quiet_note(browser: &str, quiet: QuietPart, platform: Platform) -> String {
    crate::i18n::tf(
        import_part_not_answered(platform, quiet.key),
        &[("name", browser), ("part", crate::i18n::t(quiet.title))],
    )
}

pub(super) fn notice(
    view: &ImportWindowView,
    browser: &str,
    p: &crate::look::Palette,
) -> Option<gpui::Div> {
    let quiet = view.progress()?.quiet?;
    let note = quiet_note(browser, quiet, PlatformProfile::current().platform);
    Some(
        div()
            .mb(px(space::L))
            .child(Notice::new("import-quiet", NoticeTone::Info, note, p)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_names_the_part_and_the_likely_reason_on_each_platform() {
        let note = |title, key, platform| quiet_note("Chrome", QuietPart { title, key }, platform);
        for platform in [Platform::Mac, Platform::Windows, Platform::Linux] {
            let note = note("History", false, platform);
            assert!(note.starts_with("Chrome hasn't answered yet."), "{note}");
            assert!(note.contains("waiting for: History."), "{note}");
            assert!(!note.contains('{'), "{note}");
        }
        assert!(note("History", false, Platform::Mac).contains("asking for permission"));
        assert!(note("History", false, Platform::Linux).contains("disconnected drive"));
        assert!(note("Encryption key", true, Platform::Linux).contains("keyring"));
    }

    #[test]
    fn the_notice_is_translated_whole() {
        for platform in [Platform::Mac, Platform::Windows, Platform::Linux] {
            for key in [false, true] {
                let [_, chinese] = crate::i18n::both(import_part_not_answered(platform, key));
                assert!(chinese.contains("{part}"), "{platform:?} {key}");
            }
        }
        for part in ["Encryption key", "Site icons", "Sidebar", "Profiles"] {
            assert_ne!(crate::i18n::both(part)[1], "", "{part}");
        }
    }
}
