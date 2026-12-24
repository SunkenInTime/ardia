use super::*;
use crate::import::firefox_reads;

pub(in crate::import_run) fn zen_session_failure(
    dir: &Path,
    problem: String,
) -> Option<Result<Vec<ImportedTab>, String>> {
    let nothing_saved = dir.is_dir()
        && (problem == crate::import_readers::zen::NO_SESSION
            || (crate::import_readers::zen::session_files(dir).is_empty()
                && crate::import_readers::firefox::session_problem(dir).is_none()));
    (!nothing_saved).then_some(Err(problem))
}

pub(super) fn read_firefox(
    plan: &ImportPlan,
    profile: &ImportBrowserProfile,
    patience: &Patience<'_>,
) -> ReadProfile {
    use crate::import_readers::{favicons, firefox, firefox_logins, zen};
    let dir = Path::new(&profile.path);
    let mut read = ReadProfile {
        name: profile.name.clone(),
        ..ReadProfile::default()
    };
    if wants(plan, "bookmarks") {
        read.bookmarks = patience.if_there(&patience::BOOKMARKS, dir, firefox_reads, |dir, _| {
            firefox::bookmarks(&dir.join("places.sqlite"))
        });
    }
    if wants(plan, "history") {
        read.history = patience.if_there(&patience::HISTORY, dir, firefox_reads, |dir, _| {
            firefox::history(&dir.join("places.sqlite"))
        });
    }
    let zen_sidebar = definition(&plan.source_id)
        .is_some_and(|d| d.sidebar == ardia_ui::host_data::ImportSidebar::Zen);
    let sidebar = (by_spaces(plan) || (zen_sidebar && wants(plan, "favorites"))).then(|| {
        let (dir, id) = (dir.to_path_buf(), profile.id.clone());
        patience.part(&patience::SIDEBAR, move |_| {
            zen::load(&dir, &id).map_err(|problem| zen_session_failure(&dir, problem))
        })
    });
    let mut session_icons = Vec::new();
    match sidebar {
        Some(None) => {}
        Some(Some(Ok(sidebar))) if !sidebar.spaces.is_empty() => {
            if wants(plan, "favorites") {
                read.favorites = Some(match sidebar.newer_session_failure {
                    Some(problem) if sidebar.essentials.is_empty() => Err(problem),
                    _ => Ok(sidebar.essentials.clone()),
                });
            }
            read.separate_essentials = Some(sidebar.separate_essentials);
            read.every_container = sidebar
                .spaces
                .iter()
                .map(|s| s.container.unwrap_or(0))
                .collect();
            session_icons = sidebar.favicons.clone();
            read.spaces = Some(Ok(if by_spaces(plan) {
                spaces_wanted(plan, sidebar.spaces)
            } else {
                Vec::new()
            }));
        }
        sidebar => {
            if wants(plan, "tabs") {
                read.tabs = patience.if_there(&patience::TABS, dir, firefox_reads, |dir, _| {
                    firefox::load_session(dir).map(|session| session.tabs)
                });
            }
            if let Some(Some(Err(Some(Err(problem))))) = sidebar {
                if wants(plan, "favorites") {
                    read.favorites = Some(Err(problem.clone()));
                }
                let tabs_already_failed = matches!(read.tabs, Some(Err(_)));
                if by_spaces(plan) && !tabs_already_failed {
                    read.spaces = Some(Err(problem));
                }
            }
        }
    }
    if wants(plan, "passwords") {
        read.passwords = patience.if_there(&patience::PASSWORDS, dir, firefox_reads, |dir, _| {
            firefox_logins::logins(dir, "")
        });
    }
    if wants(plan, "cookies") {
        let now = ardia_state::store::now_ms() as f64;
        let found = patience.if_there(&patience::COOKIES, dir, firefox_reads, move |dir, _| {
            firefox::cookies(dir, now)
        });
        if let Some(Ok(outcome)) = &found
            && outcome.skipped > 0
        {
            read.notes.push(format!(
                "{} from containers or private windows weren't imported.",
                plural(outcome.skipped, "cookie")
            ));
        }
        read.cookies = found.map(|found| found.map(|outcome| outcome.items));
    }
    let pages = read_pages(&read);
    if !pages.is_empty() {
        let dir = dir.to_path_buf();
        read.favicons = patience
            .part(&patience::ICONS, move |_| {
                let known = favicons::session_icons(&session_icons, &pages);
                favicons::firefox::merged(&dir, &pages, known)
            })
            .unwrap_or_default();
    }
    ardia_telemetry::counts::count("import_firefox_profiles");
    ardia_telemetry::counts::add("import_firefox_favicons", read.favicons.len() as u64);
    read
}
