use gpui::Context;

use crate::host_data::{ImportProgress, StageState};
use crate::i18n::{t, tf};
use crate::import::{CANCELLED, SAFARI, SAFARI_EXPORT, shortfall};
use crate::onboarding::OnboardingWindowView;

use super::{Candidate, GROUPS, SourceTile};

#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub title: String,
    pub text: String,
    pub partly: bool,
}

pub fn import_id(progress: &ImportProgress) -> &str {
    match progress.source_id.as_str() {
        SAFARI_EXPORT => SAFARI,
        id => id,
    }
}

fn safari_asks_to_try_again(progress: &ImportProgress) -> bool {
    import_id(progress) == SAFARI
        && progress.error.as_ref().is_some_and(|e| e != CANCELLED)
        && !progress.stages.iter().any(|s| s.state == StageState::Done)
}

impl SourceTile {
    pub(crate) fn came_from(&self, progress: &ImportProgress) -> bool {
        let id = import_id(progress);
        let named = |c: &Candidate| c.import_id.unwrap_or(c.source.key()) == id;
        self.id() == id
            || !self.found
                && GROUPS
                    .iter()
                    .any(|group| group[0].source == self.source && group.iter().any(named))
    }
}

pub fn imported(progress: &ImportProgress) -> Option<Imported> {
    if !progress.finished {
        return None;
    }
    let partly = shortfall(progress).is_some();
    let (title, text) = if partly {
        (
            "Import from {name} incomplete",
            "Some of your data didn't come over. You can import again at any time.",
        )
    } else {
        ("Imported from {name}", "You can import again at any time.")
    };
    Some(Imported {
        title: tf(title, &[("name", &progress.source)]),
        text: t(text).to_owned(),
        partly,
    })
}

pub(super) fn card_words(busy: bool, name: &str, imported: Option<&Imported>) -> [String; 3] {
    if let Some(card) = imported {
        return [
            card.title.clone(),
            card.text.clone(),
            t("Import Again").to_owned(),
        ];
    }
    let (title, text) = if busy {
        (
            format!("Importing from {name}…"),
            "It runs in its own window. Carry on here.",
        )
    } else {
        (
            format!("Bring your stuff from {name}"),
            "Bookmarks, history, passwords and tabs.",
        )
    };
    [title, text.to_owned(), format!("Import from {name}")]
}

impl OnboardingWindowView {
    pub(crate) fn started_import(&self) -> Option<ImportProgress> {
        self.importing?;
        self.host
            .import_progress()
            .filter(|p| self.import_after.is_none_or(|after| p.run > after))
            .filter(|p| !safari_asks_to_try_again(p))
    }

    pub(crate) fn import_from(&self, tile: &SourceTile) -> Option<ImportProgress> {
        self.started_import()
            .filter(|p| tile.came_from(p))
            .or_else(|| {
                let results = self.import_results.values();
                results
                    .filter(|p| tile.came_from(p))
                    .max_by_key(|p| p.run)
                    .cloned()
            })
    }

    pub(in crate::onboarding) fn keep_import_result(&mut self) {
        if let Some(progress) = self.started_import().filter(|p| p.finished) {
            self.import_results
                .insert(import_id(&progress).to_owned(), progress);
        }
    }

    pub(in crate::onboarding) fn on_import_window(&mut self, cx: &mut Context<Self>) {
        let open = cx
            .try_global::<crate::import::ImportWindowOpen>()
            .is_some_and(|o| o.0);
        if open || self.importing.is_none() {
            return;
        }
        self.keep_import_result();
        self.importing = None;
        cx.notify();
    }
}
