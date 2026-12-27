use super::{Backup, DAILY_BACKUP, LoadOptions, MIGRATION_BACKUP, SessionSource, backups, load};
use crate::BrowserState;
use crate::model::Millis;
use crate::persistence::DataDir;

pub(super) const LISTS_OF_CLOSED_PAGES: [&str; 5] = [
    "closedTabs",
    "closedWindows",
    "closedGroups",
    "deletedGroups",
    "cleanedTabs",
];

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
