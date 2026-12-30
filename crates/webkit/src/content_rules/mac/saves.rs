use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use content_rules::compile_guard::{self, CompileMarker};
use content_rules::saves::{Ended, Saves, Saving, Write};
use content_rules::turns::{Turn, Turns};
use content_rules::user_filters::{self, RejectedUserFilters, UserFilters};
use content_rules::{Settings, filter_files, write_settings};
use state::settled::Settled;

use super::{MainThreadMarker, apply_all, on_main, reselect, with};

const MARKER: &str = "the mark of an unfinished compile";

#[derive(Default)]
pub(super) struct InOrder {
    edits: Turns,
    user: Turns,
    rejected: Turns,
    settings: Turns,
    marker: Turns,
    saves: Arc<Saves>,
}

fn save_in_order(
    file: &'static str,
    turns: impl FnOnce(&mut InOrder) -> &mut Turns,
    write: impl Fn(&Path) -> io::Result<()> + Send + 'static,
    run: impl FnOnce(Saving, &'static str, Turn, Write) + Send + 'static,
    then: impl FnOnce() + Send + 'static,
) {
    let (turn, saving, base) = with(|b| {
        (
            turns(&mut b.turns).take(),
            b.turns.saves.begin(),
            b.base.clone(),
        )
    });
    let carried = crate::counted::carried();
    std::thread::spawn(move || {
        let _counting = carried.enter();
        match base {
            Some(base) => {
                let write = move || {
                    write(&base).inspect_err(|problem| {
                        log::warn!("[blocker] {file} wasn't saved: {problem}");
                    })
                };
                run(saving, file, turn, Box::new(write));
            }
            None => drop(saving),
        }
        then();
    });
}

pub(super) fn save_settings(settings: Settings) {
    save_in_order(
        "the blocker's settings",
        |turns| &mut turns.settings,
        move |base| write_settings(base, &settings),
        Saving::run,
        || {},
    );
}

pub(super) fn save_rejected(rejected: RejectedUserFilters) {
    save_in_order(
        "the list of refused filters",
        |turns| &mut turns.rejected,
        move |base| filter_files::write_rejected(base, &rejected),
        Saving::run,
        || {},
    );
}

pub(super) fn remove_marker() {
    save_in_order(
        MARKER,
        |turns| &mut turns.marker,
        move |base| compile_guard::write(base, None),
        Saving::run,
        || {},
    );
}

pub(super) fn save_marker(marker: CompileMarker, then: impl FnOnce() + Send + 'static) {
    save_in_order(
        MARKER,
        |turns| &mut turns.marker,
        move |base| compile_guard::write(base, Some(&marker)),
        Saving::run_once,
        then,
    );
}

pub fn unfinished_saves() -> impl FnOnce(Instant) -> Settled + Send + 'static {
    let saves = with(|b| b.turns.saves.clone());
    move |deadline| {
        let again = |job| {
            std::thread::Builder::new()
                .name("ardia-content-rules-saves".into())
                .spawn(job)
                .map(drop)
        };
        match saves.settle_by(deadline, again) {
            Ended::Saved => Settled::DONE,
            Ended::Refused => Settled::FAILED,
            Ended::StillSaving => Settled::RUNNING,
        }
    }
}

pub fn user_filters_text(text: String) {
    user_filters_text_if(text, || true);
}

pub fn user_filters_text_if(text: String, current: impl FnOnce() -> bool + Send + 'static) {
    if MainThreadMarker::new().is_none() {
        on_main(move || user_filters_text_if(text, current));
        return;
    }
    let edit = with(|b| b.turns.edits.take());
    let carried = crate::counted::carried();
    std::thread::spawn(move || {
        let _counting = carried.enter();
        let empty = text.trim().is_empty();
        let parsed = if empty {
            UserFilters::default()
        } else {
            user_filters::parse(&text)
        };
        on_main(move || {
            if current() && edit.run(|| {}) {
                apply_edit(parsed);
            }
        });
    });
}

#[cfg(any(test, feature = "test-hooks"))]
pub fn use_user_filters(parsed: UserFilters) {
    if with(|b| b.turns.edits.take()).run(|| {}) {
        apply_edit(parsed);
    }
}

fn apply_edit(parsed: UserFilters) {
    if with(|b| parsed.digest == b.user.digest) {
        return;
    }
    with(|b| {
        b.user_edited = true;
        b.user = parsed.clone();
        if !parsed.network.is_empty() {
            b.failed_key = None;
        }
    });
    save_in_order(
        "somebody's own filters",
        |turns| &mut turns.user,
        move |base| filter_files::write(base, &parsed),
        Saving::run,
        || {},
    );
    if with(|b| b.began) {
        reselect();
        apply_all();
    }
}
