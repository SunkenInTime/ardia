use super::*;

pub(super) fn copy_words(
    view: &mut SettingsWindowView,
    from_sheet: bool,
    cx: &mut Context<SettingsWindowView>,
) {
    let generation = view.sync.sheet_generation;
    view.sync.failure = None;
    ask(
        view,
        SyncAction::CopyRecoveryPhrase,
        cx,
        move |view, answer, _| {
            let copied = matches!(answer, SyncAnswer::Flag(true));
            if !from_sheet {
                view.sync.failure = (!copied).then(|| {
                    "The recovery code wasn’t copied. Try Copy Recovery Code again.".to_owned()
                });
            } else if view.sync.sheet_generation == generation
                && let Some(SyncSheet::Connect { feedback, .. }) = view.sync.sheet.as_mut()
            {
                *feedback = (!copied).then_some(RecoveryFeedback::WordsNotCopied);
            }
        },
    );
}

pub(super) fn not_copied(p: &Palette) -> Notice {
    Notice::new(
        "sync-connect-not-copied",
        NoticeTone::Info,
        "The words weren’t copied. Try Copy Words again.",
        p,
    )
}
