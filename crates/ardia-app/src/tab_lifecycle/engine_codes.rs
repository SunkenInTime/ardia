use std::collections::HashSet;

use super::{KeptAwake, SleepVeto};

pub(super) const DEVTOOLS_CLIENT_ATTACHED: i32 = 24;

const EARLIER_DISCARD_FAILED: i32 = 2;

const PAGE_REASONS: std::ops::Range<i32> = 100..ardia_engine::KEPT_SLEPT_PAST_SOFT_KEEPS;

const OVERRIDDEN_BY_ASKING: [i32; 14] =
    [6, 7, 13, 14, 23, 25, 100, 101, 102, 103, 106, 107, 108, 109];

pub fn slept_past_soft_keeps(kept_by: &[i32]) -> bool {
    kept_by == [ardia_engine::KEPT_SLEPT_PAST_SOFT_KEEPS]
}

pub fn veto_field(veto: SleepVeto) -> Option<&'static str> {
    Some(match veto {
        SleepVeto::CliSession => "sleep_kept_cli_session",
        SleepVeto::Call => "sleep_kept_call",
        SleepVeto::LiveConnection => "sleep_kept_live_connection",
        SleepVeto::PictureInPicture => "sleep_kept_picture_in_picture",
        SleepVeto::Audible => "sleep_kept_audible",
        SleepVeto::RecentlyAudible => "sleep_kept_recently_audible",
        SleepVeto::FrequentlyUsed => "sleep_kept_frequently_used",
        SleepVeto::ReopenedSoon => "sleep_kept_reopened_soon",
        SleepVeto::TypedInput => "sleep_kept_typed_input",
        SleepVeto::PostedDocument => "sleep_kept_posted_document",
        SleepVeto::BeforeUnload => "sleep_kept_before_unload",
        SleepVeto::Download => "sleep_kept_download",
        SleepVeto::Other => "sleep_kept_other",
        SleepVeto::NotSleepable
        | SleepVeto::Shown
        | SleepVeto::RecentlySeen
        | SleepVeto::KeptRecently
        | SleepVeto::Loading => return None,
    })
}

fn engine_code_veto(code: i32) -> SleepVeto {
    match code {
        -1 => SleepVeto::NotSleepable,
        4 | 22 => SleepVeto::Shown,
        5 => SleepVeto::Audible,
        6 => SleepVeto::RecentlyAudible,
        7 => SleepVeto::RecentlySeen,
        8 => SleepVeto::PictureInPicture,
        15..=19 => SleepVeto::Call,
        26 | 27 => SleepVeto::TypedInput,
        100 => SleepVeto::PostedDocument,
        101 => SleepVeto::BeforeUnload,
        102 => SleepVeto::Download,
        103 => SleepVeto::CliSession,
        104 | 106 => SleepVeto::LiveConnection,
        _ => SleepVeto::Other,
    }
}

pub(super) fn may_hold_unsaved_work(kept_by: &[i32]) -> bool {
    let typed_text_unchecked =
        !kept_by.is_empty() && kept_by.iter().all(|code| PAGE_REASONS.contains(code));
    typed_text_unchecked
        || kept_by.iter().any(|code| {
            matches!(
                engine_code_veto(*code),
                SleepVeto::TypedInput | SleepVeto::PostedDocument | SleepVeto::Download
            )
        })
}

pub(super) fn page_went_unchecked(kept_by: &[i32]) -> bool {
    kept_by.contains(&ardia_engine::KEPT_ALREADY_ASLEEP)
        || kept_by.contains(&EARLIER_DISCARD_FAILED)
}

pub fn engine_veto(kept_by: &[i32]) -> Option<SleepVeto> {
    const ORDER: [SleepVeto; 13] = [
        SleepVeto::PostedDocument,
        SleepVeto::BeforeUnload,
        SleepVeto::TypedInput,
        SleepVeto::Download,
        SleepVeto::CliSession,
        SleepVeto::Call,
        SleepVeto::LiveConnection,
        SleepVeto::PictureInPicture,
        SleepVeto::Audible,
        SleepVeto::RecentlyAudible,
        SleepVeto::RecentlySeen,
        SleepVeto::Shown,
        SleepVeto::NotSleepable,
    ];
    if kept_by.is_empty() {
        return None;
    }
    let vetoes: HashSet<SleepVeto> = kept_by.iter().copied().map(engine_code_veto).collect();
    Some(
        ORDER
            .into_iter()
            .find(|veto| vetoes.contains(veto))
            .unwrap_or(SleepVeto::Other),
    )
}

pub fn kept_awake_reason(kept_by: &[i32]) -> KeptAwake {
    let Some(code) = kept_by
        .iter()
        .find(|code| !OVERRIDDEN_BY_ASKING.contains(code))
    else {
        return KeptAwake::Other;
    };
    match *code {
        -1 => KeptAwake::NoPage,
        5 => KeptAwake::Audio,
        8 => KeptAwake::PictureInPicture,
        15..=19 => KeptAwake::Capturing,
        20 | 21 => KeptAwake::Device,
        DEVTOOLS_CLIENT_ATTACHED => KeptAwake::DevTools,
        26 | 27 => KeptAwake::TypedInput,
        104 => KeptAwake::LiveConnection,
        _ => KeptAwake::Other,
    }
}

pub fn only_automatic_protections(kept_by: &[i32]) -> bool {
    !kept_by.is_empty()
        && kept_by
            .iter()
            .all(|code| OVERRIDDEN_BY_ASKING.contains(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY_CODE: [i32; 42] = [
        -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
        24, 25, 26, 27, 28, 29, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 200,
    ];

    fn check(codes: &[i32]) {
        let lost_for_good = [26, 27, 100, 102].iter().any(|code| codes.contains(code));
        let only_page_reasons = !codes.is_empty() && codes.iter().all(|c| (100..200).contains(c));
        assert_eq!(
            may_hold_unsaved_work(codes),
            lost_for_good || only_page_reasons,
            "{codes:?}"
        );
    }

    #[test]
    fn a_clean_up_keeps_typed_text_form_answers_and_downloads_whatever_else_the_engine_says() {
        let some = [2, 5, 6, 7, 9, 13, 24, 26, 27, 100, 101, 102, 104, 106];
        for set in 0_u32..1 << some.len() {
            let codes = some.iter().enumerate();
            let codes = codes.filter(|(at, _)| set & (1 << at) != 0);
            check(&codes.map(|(_, code)| *code).collect::<Vec<_>>());
        }
        for first in EVERY_CODE {
            for second in EVERY_CODE {
                for third in EVERY_CODE {
                    check(&[first, second, third]);
                }
            }
        }
    }
}
