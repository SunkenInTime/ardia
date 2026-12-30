use super::{
    Backup, DAILY_BACKUP, LoadOptions, MIGRATION_BACKUP, SessionData, SessionSource, backups, load,
};
use crate::BrowserState;
use crate::closed::ClosedWindow;
use crate::model::Millis;
use crate::persistence::DataDir;
use crate::settings::SettingsMeta;
use serde::Deserialize;
use serde_json::{Map, Value};

const LISTS_OF_CLOSED_PAGES: [&str; 5] = [
    "closedTabs",
    "closedWindows",
    "closedGroups",
    "deletedGroups",
    "cleanedTabs",
];

pub(super) fn leave_out_closed_pages(doc: &mut Map<String, Value>) {
    let windows = doc.shift_remove("closedWindows");
    doc.retain(|key, _| !LISTS_OF_CLOSED_PAGES.contains(&key.as_str()));
    let Some(Value::Array(windows)) = windows else {
        return;
    };
    let is_readable =
        |row: &Value| ClosedWindow::row_is_valid(row) && ClosedWindow::deserialize(row).is_ok();
    if let Some(last) = windows.into_iter().rfind(is_readable) {
        doc.insert("closedWindows".to_owned(), vec![last].into());
    }
}

#[derive(Default)]
pub(super) struct ControlChoices {
    cli: ControlChoice,
    apple_events: ControlChoice,
}

impl ControlChoices {
    pub(super) fn keep_denials(&mut self, data: &mut SessionData) {
        let meta = &mut data.settings_meta;
        self.cli
            .keep_denial("cliControl", &mut data.settings.cli_control, meta);
        self.apple_events.keep_denial(
            "allowJavaScriptFromAppleEvents",
            &mut data.settings.allow_javascript_from_apple_events,
            meta,
        );
    }
}

#[derive(Default)]
enum ControlChoice {
    #[default]
    Unknown,
    Allowed,
    Denied {
        at: Option<f64>,
        revision: u64,
    },
}

impl ControlChoice {
    fn keep_denial(&mut self, key: &str, enabled: &mut bool, meta: &mut SettingsMeta) {
        match self {
            Self::Unknown if meta.chosen_here(key) => {
                *self = if *enabled {
                    Self::Allowed
                } else {
                    Self::Denied {
                        at: meta.chosen_at.get(key).copied(),
                        revision: meta.choice_revision(key),
                    }
                };
            }
            Self::Denied { at, revision } => {
                *enabled = false;
                meta.restore_explicit_choice(key, *at, *revision);
            }
            _ => {}
        }
    }
}

pub(crate) fn opened_copy_is_from(
    dir: &DataDir,
    options: LoadOptions,
    now: Millis,
) -> Option<Millis> {
    let loaded = load(dir, options, now, |data| BrowserState::hydrate(data, now));
    let SessionSource::Backup { name, .. } = loaded.report.source else {
        return None;
    };
    let copies = backups(dir, &[DAILY_BACKUP, MIGRATION_BACKUP], now);
    let opened = copies.iter().find(|copy| copy.name == name)?;
    if opened.at <= now {
        return Some(opened.at);
    }
    let series = |copy: &Backup| copy.name.starts_with(DAILY_BACKUP);
    let written_before =
        |copy: &&Backup| series(copy) == series(opened) && copy.seq < opened.seq && copy.at <= now;
    let earlier = copies.iter().filter(written_before);
    earlier.map(|copy| copy.at).max()
}
