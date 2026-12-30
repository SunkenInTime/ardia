use crate::import_readers::dia_tabs::DiaTabsResult;
use crate::import_readers::{ImportedTab, SpaceSuggestion};
use crate::import_run::read::patience::{
    BOOKMARKS, COOKIES, HISTORY, PROFILES, Part, Patience, TABS, data,
};
use crate::import_run::read::{HeldKey, opened};
use crate::import_run::{
    DIA_NOT_BROUGHT, ReadProfile, SAFARI_EXPORT, SIDEBAR_UNREAD, plural, read, wants,
};
use std::path::{Path, PathBuf};
use ui::host_data::{ImportBrowserProfile, ImportPlan};

const DIA_SIDEBAR: Part = data("Sidebar", &[]);
const EXPORT_FILE: Part = data(
    "Safari export",
    &["bookmarks", "history", "passwords", "cards"],
);

pub fn dia_tabs_from_dia() -> Option<Result<DiaTabsResult, String>> {
    use crate::import_readers::dia_tabs;
    crate::app_icons::browser_app_path("dia")?;
    Some(dia_tabs::read_from_dia().map_err(|problem| {
        let reason = match &problem {
            dia_tabs::DiaError::Locked(_) => "macOS didn't allow Ardia to ask Dia for them. Allow it in System Settings › Privacy & Security › Automation, then import again.".to_owned(),
            dia_tabs::DiaError::NotRunning(_) => "Dia didn't open.".to_owned(),
            _ => "Dia didn't answer.".to_owned(),
        };
        format!("{DIA_NOT_BROUGHT} {reason}")
    }))
}

fn dia_spaces_wanted(plan: &ImportPlan, all: Vec<SpaceSuggestion>) -> Vec<SpaceSuggestion> {
    all.into_iter()
        .map(|mut space| {
            if !wants(plan, "pinnedTabs") {
                space.pinned.clear();
            }
            if !wants(plan, "tabs") {
                space.tabs.clear();
                space.open_groups.clear();
            }
            if !wants(plan, "favorites") {
                space.favorites.clear();
            }
            space
        })
        .filter(|s| {
            !(s.pinned.is_empty()
                && s.tabs.is_empty()
                && s.open_groups.is_empty()
                && s.favorites.is_empty())
        })
        .collect()
}

pub(crate) fn read_dia_sidebar(
    plan: &ImportPlan,
    profile: &ImportBrowserProfile,
    key: &HeldKey,
    asks: bool,
    app_kinds: &[&str],
    read: &mut ReadProfile,
    patience: &Patience<'_>,
) {
    let (path, id, key) = (
        PathBuf::from(&profile.path),
        profile.id.clone(),
        key.clone(),
    );
    let sidebar = patience.part(&DIA_SIDEBAR, move |_| {
        let key = opened(&key).ok_or_else(|| "Unlock Dia to read its sidebar".to_owned())?;
        crate::import_readers::dia_sidebar::load(&path, &id, key.root_bytes())
    });
    match sidebar {
        Some(Ok(found)) if !found.spaces.is_empty() => {
            read.dia.file = true;
            read.dia_spaces = Some((
                dia_spaces_wanted(plan, found.spaces),
                found.primary_space_id,
            ));
        }
        found => {
            let empty = matches!(found, Some(Ok(_)));
            read.dia.unreadable = true;
            let (from_app, lost): (Vec<&str>, Vec<&str>) = read::sidebar_kinds(plan, asks)
                .into_iter()
                .partition(|kind| app_kinds.contains(kind));
            if !from_app.is_empty() {
                read.notes.push(SIDEBAR_UNREAD.to_owned());
            }
            read.refused.extend(
                lost.into_iter()
                    .filter(|kind| !empty || *kind == "favorites"),
            );
        }
    }
}

fn first_and_count(problems: &[String]) -> Option<String> {
    let (first, rest) = problems.split_first()?;
    let more = match rest.len() {
        0 => String::new(),
        1 => " (and 1 more problem)".to_owned(),
        more => format!(" (and {more} more problems)"),
    };
    Some(format!("{first}{more}"))
}

fn export_unread(problems: &[String]) -> Option<String> {
    let problems = first_and_count(problems)?;
    Some(format!(
        "Some of the Safari export wasn't imported. {problems}."
    ))
}

fn is_there(file: &Path, _: &str) -> bool {
    !crate::import_readers::confirmed_absent(file)
}

pub(crate) fn read_safari(
    plan: &ImportPlan,
    home: Option<&Path>,
    patience: &Patience<'_>,
) -> Result<ReadProfile, String> {
    use crate::import_readers::{safari, safari_cookies};
    if plan.source_id == SAFARI_EXPORT {
        let file = PathBuf::from(plan.file.as_deref().unwrap_or_default());
        let Some(data) = patience.part(&EXPORT_FILE, move |_| safari::load_export(&file)) else {
            return Ok(ReadProfile::default());
        };
        let mut data = data?;
        let history = data.history();
        let mut unread = data.bookmarks_problems;
        if !wants(plan, "bookmarks") {
            unread.clear();
        }
        if !data.is_export {
            unread.append(&mut data.warnings);
            return Err(first_and_count(&unread).unwrap_or(safari::NOT_AN_EXPORT.into()));
        }
        let bookmarks = if !wants(plan, "bookmarks") {
            None
        } else if data.bookmarks.is_none() && !unread.is_empty() {
            Some(Err(unread.remove(0)))
        } else {
            data.bookmarks.map(Ok)
        };
        unread.append(&mut data.warnings);
        let mut notes: Vec<_> = export_unread(&unread).into_iter().collect();
        let passwords = wants(plan, "passwords").then_some(Ok(data.credentials));
        if passwords.is_some() && data.skipped_logins > 0 {
            notes.push(format!(
                "Ardia skipped {} missing a website or password.",
                plural(data.skipped_logins, "login")
            ));
        }
        return Ok(ReadProfile {
            notes,
            bookmarks,
            history: wants(plan, "history").then_some(Ok(history)),
            passwords,
            cards: wants(plan, "cards").then_some(Ok(data.cards)),
            ..ReadProfile::default()
        });
    }
    let home = home.ok_or("there's no home folder to look in")?;
    let looked_in = home.to_path_buf();
    if patience.part(&PROFILES, move |_| safari::has_access(&looked_in)) == Some(false) {
        return Err(safari::FULL_DISK_ACCESS_NEEDED.into());
    }
    let folder = safari::directory(home);
    let mut read = ReadProfile::default();
    if wants(plan, "bookmarks") {
        let file = folder.join("Bookmarks.plist");
        read.bookmarks = patience.if_there(&BOOKMARKS, &file, is_there, |file, _| {
            safari::bookmarks(file)
        });
    }
    if wants(plan, "tabs") {
        let file = folder.join("LastSession.plist");
        let tabs = patience.part(&TABS, move |_| safari::tabs(&file));
        read.tabs = tabs.map(|tabs| {
            Ok(tabs
                .into_iter()
                .map(|tab| ImportedTab {
                    url: tab.url,
                    title: tab.title,
                    ..ImportedTab::default()
                })
                .collect())
        });
    }
    if wants(plan, "history") {
        let file = folder.join("History.db");
        read.history =
            patience.if_there(&HISTORY, &file, is_there, |file, _| safari::history(file));
    }
    if wants(plan, "cookies") {
        let now = state::store::now_ms() as f64;
        read.cookies = patience.if_there(
            &COOKIES,
            home,
            |home, _| safari_cookies::file(home).is_some(),
            move |home, _| safari_cookies::load(home, now),
        );
    }
    Ok(read)
}

#[cfg(test)]
#[path = "../tests/macos.rs"]
mod tests;
