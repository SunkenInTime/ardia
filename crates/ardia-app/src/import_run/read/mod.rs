use super::*;
use chromium::{read_autofill, read_chromium, read_secrets};
use patience::{NO_ANSWER, Patience};

pub(crate) mod chromium;
pub(super) mod firefox;
pub(crate) mod patience;

pub(crate) type HeldKey = Option<Arc<Result<crate::import_readers::chromium_secrets::Key, String>>>;

pub(crate) fn opened(key: &HeldKey) -> Option<&crate::import_readers::chromium_secrets::Key> {
    key.as_deref().and_then(|key| key.as_ref().ok())
}

fn from_app(plan: &ImportPlan, asks: bool) -> Vec<&'static str> {
    if !asks {
        return Vec::new();
    }
    APP_TAB_KINDS
        .iter()
        .copied()
        .filter(|k| wants(plan, k))
        .collect()
}

fn dia_source(plan: &ImportPlan, asks: bool) -> bool {
    plan.source_id == "dia" && (asks || plan.profiles.iter().any(|p| p.dia_sidebar))
}

pub(crate) fn sidebar_kinds(plan: &ImportPlan, asks: bool) -> Vec<&'static str> {
    if !dia_source(plan, asks) {
        return Vec::new();
    }
    DIA_SIDEBAR_KINDS
        .iter()
        .copied()
        .filter(|k| wants(plan, k))
        .collect()
}

fn reads_sidebar_file(plan: &ImportPlan, profile: &ImportBrowserProfile, asks: bool) -> bool {
    profile.dia_sidebar && !plan.without_key && !sidebar_kinds(plan, asks).is_empty()
}

pub(super) fn picked_spaces(plan: &ImportPlan) -> Option<HashSet<&str>> {
    (plan.spaces_chosen || !plan.spaces.is_empty())
        .then(|| plan.spaces.iter().map(String::as_str).collect())
}

fn spaces_wanted(plan: &ImportPlan, all: Vec<SpaceSuggestion>) -> Vec<SpaceSuggestion> {
    let picked = picked_spaces(plan);
    all.into_iter()
        .filter(|space| {
            picked
                .as_ref()
                .is_none_or(|ids| ids.contains(space.id.as_str()))
        })
        .map(|mut space| {
            if !wants(plan, "pinnedTabs") {
                space.pinned.clear();
            }
            if !wants(plan, "tabs") {
                space.tabs.clear();
            }
            space
        })
        .collect()
}

fn only_in_sidebar(plan: &ImportPlan, profile: &ImportBrowserProfile) -> bool {
    family(plan) == Family::Arc && crate::import::only_in_sidebar(profile)
}

fn by_spaces(plan: &ImportPlan) -> bool {
    definition(&plan.source_id)
        .is_some_and(|d| d.sidebar != ardia_ui::host_data::ImportSidebar::None)
        && ["tabs", "pinnedTabs", "spaces"]
            .iter()
            .any(|k| wants(plan, k))
}

pub(super) fn if_present<T>(
    present: impl Fn() -> bool,
    read: impl FnOnce() -> Result<T, String>,
) -> Option<Result<T, String>> {
    if !present() {
        return None;
    }
    let found = read();
    if found.is_err() && !present() {
        return None;
    }
    Some(found)
}

fn read_pages(read: &ReadProfile) -> Vec<String> {
    let ok = |v: &Option<Result<Vec<ImportedTab>, String>>| -> Vec<ImportedTab> {
        v.as_ref()
            .and_then(|r| r.as_ref().ok())
            .cloned()
            .unwrap_or_default()
    };
    let mut spaces: Vec<SpaceSuggestion> = read
        .spaces
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();
    if let Some((dia, _)) = &read.dia_spaces {
        spaces.extend(dia.iter().cloned());
    }
    crate::import_readers::favicon_pages(
        read.bookmarks.as_ref().and_then(|b| b.as_ref().ok()),
        &ok(&read.favorites),
        &spaces,
        &ok(&read.tabs),
    )
}

pub fn read_plan(
    plan: &ImportPlan,
    home: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<Vec<ReadProfile>, String> {
    read_plan_with(plan, home, cancel, None)
}

pub fn read_plan_with(
    plan: &ImportPlan,
    home: Option<&Path>,
    cancel: &AtomicBool,
    unlocked: UnlockedKey,
) -> Result<Vec<ReadProfile>, String> {
    read_plan_patiently(plan, home, unlocked, &Patience::unheard(cancel))
}

pub(crate) fn read_plan_patiently(
    plan: &ImportPlan,
    home: Option<&Path>,
    unlocked: UnlockedKey,
    patience: &Patience<'_>,
) -> Result<Vec<ReadProfile>, String> {
    let has_app = if plan.source_id == "dia" && !from_app(plan, true).is_empty() {
        patience.part(&patience::PROFILES, |_| {
            crate::app_icons::browser_app_path("dia").is_some()
        })
    } else {
        Some(false)
    };
    let dia_tabs = || {
        let answer = patience.part(&patience::DIA_APP, |_| platform::dia_tabs_from_dia());
        match answer {
            Some(None) if has_app.is_some() => None,
            Some(Some(tabs)) => Some(tabs),
            Some(None) | None => Some(Err(NO_ANSWER.to_owned())),
        }
    };
    let asks = has_app.unwrap_or(true);
    read_parts(plan, home, unlocked, asks, &dia_tabs, patience)
}

pub(super) fn arc_folder_of_plan(plan: &ImportPlan, home: Option<&Path>) -> Option<PathBuf> {
    let from_profile = plan.profiles.iter().find_map(|profile| {
        let user_data = crate::import::user_data_of_profile(Path::new(&profile.path), &profile.id)?;
        crate::import::arc_folder_of(user_data).map(Path::to_path_buf)
    });
    from_profile.or_else(|| crate::import::arc_folder(&crate::import::Places::current(home?)))
}

pub(super) fn read_arc_extras(
    plan: &ImportPlan,
    home: Option<&Path>,
    folder: &Path,
    sidebar: Option<&crate::import_readers::arc_sidebar::ArcSidebar>,
    read: &mut ReadProfile,
    patience: &Patience<'_>,
) {
    use crate::import_readers::{arc_extras, arc_sidebar};
    let names: std::collections::HashMap<String, String> = sidebar
        .map(|s| {
            s.spaces
                .iter()
                .rev()
                .map(|sp| (sp.id.clone(), sp.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    if wants(plan, "linkRules") {
        let names = names.clone();
        read.arc_routing = patience.if_there(
            &patience::LINK_RULES,
            folder,
            |folder, _| {
                !crate::import_readers::confirmed_absent(&folder.join(arc_extras::ROUTING_FILE))
            },
            move |folder, _| {
                let file = folder.join(arc_extras::ROUTING_FILE);
                arc_sidebar::bounded_read(&file, folder, arc_extras::ROUTING_BYTES)
                    .ok_or_else(|| "No readable Arc Air Traffic Control rules".to_owned())
                    .and_then(|data| arc_extras::routing(&data, &names))
            },
        );
    }
    if wants(plan, "archive") {
        let (folder, home) = (folder.to_path_buf(), home.map(Path::to_path_buf));
        read.arc_archive = patience.part(&patience::ARCHIVE, move |_| {
            let file = folder.join(arc_extras::ARCHIVE_FILE);
            let data = arc_sidebar::bounded_read(&file, &folder, arc_extras::ARCHIVE_BYTES);
            if data.is_none() && std::fs::symlink_metadata(&file).is_ok() {
                Err("Arc's archive couldn't be read".to_owned())
            } else {
                arc_extras::archive(
                    data.as_deref(),
                    home.and_then(|home| {
                        arc_extras::threshold(&arc_extras::preferences_file(&home))
                    })
                    .as_deref(),
                    &names,
                )
            }
        });
    }
}

fn read_chromium_favicons(
    plan: &ImportPlan,
    arc_folder: Option<&Path>,
    profile: &ImportBrowserProfile,
    sidebar: Option<&crate::import_readers::arc_sidebar::ArcSidebar>,
    read: &mut ReadProfile,
    patience: &Patience<'_>,
) {
    use crate::import_readers::{arc_extras, favicons};
    let pages = read_pages(read);
    if pages.is_empty() {
        return;
    }
    let path = (!only_in_sidebar(plan, profile)).then(|| PathBuf::from(&profile.path));
    let cache = arc_folder
        .zip(sidebar)
        .map(|(folder, sidebar)| (folder.to_path_buf(), sidebar.icon_items.clone()));
    let found = patience.part(&patience::ICONS, move |_| {
        let found = path.map_or_else(Vec::new, |path| {
            favicons::chromium(&[path.as_path()], &pages)
        });
        let Some((arc, items)) = cache else {
            return (0, found);
        };
        let folder = arc.join(arc_extras::ICON_CACHE_FOLDER);
        let cached = arc_extras::cached_favicons(&folder, &arc, &items, &pages, &found);
        (cached.len(), favicons::preferring(cached, found))
    });
    (read.arc_cached_icons, read.favicons) = found.unwrap_or_default();
}

pub fn read_plan_reading(
    plan: &ImportPlan,
    home: Option<&Path>,
    cancel: &AtomicBool,
    unlocked: UnlockedKey,
    asks: bool,
    dia_tabs: DiaTabsReader<'_>,
) -> Result<Vec<ReadProfile>, String> {
    let patience = Patience::unheard(cancel);
    read_parts(plan, home, unlocked, asks, dia_tabs, &patience)
}

pub(crate) fn read_parts(
    plan: &ImportPlan,
    home: Option<&Path>,
    unlocked: UnlockedKey,
    asks: bool,
    dia_tabs: DiaTabsReader<'_>,
    patience: &Patience<'_>,
) -> Result<Vec<ReadProfile>, String> {
    let mut read = if plan.source_id == SAFARI || plan.source_id == SAFARI_EXPORT {
        vec![platform::read_safari(plan, home, patience)?]
    } else if let Some(file) = &plan.file {
        let path = PathBuf::from(file);
        vec![ReadProfile {
            bookmarks: patience.part(&patience::BOOKMARKS, move |_| {
                read_source(&ImportSource::BookmarksFile { path })
            }),
            ..ReadProfile::default()
        }]
    } else {
        read_profiles(plan, home, unlocked, asks, dia_tabs, patience)
    };
    patience.stop_naming();
    if let Some(first) = read.first_mut() {
        first.unanswered.extend(patience.take_unanswered(plan));
        if patience.gave_up() {
            first.notes.push(format!(
                "Some of {}'s data didn't answer in time, so it was left out.",
                plan.source_name
            ));
        }
    }
    Ok(read)
}

fn read_profiles(
    plan: &ImportPlan,
    home: Option<&Path>,
    unlocked: UnlockedKey,
    asks: bool,
    dia_tabs: DiaTabsReader<'_>,
    patience: &Patience<'_>,
) -> Vec<ReadProfile> {
    let chromium_based = family(plan) != Family::Firefox;
    let mut key: HeldKey = match unlocked {
        Some(key) => Some(Ok(key)),
        None if chromium_based && needs_unlock(plan) => {
            let plan = plan.clone();
            let found = patience.part(&patience::KEY, move |_| unlock::unlock_key(&plan));
            Some(found.unwrap_or_else(|| Err(NO_ANSWER.to_owned())))
        }
        None => None,
    }
    .map(Arc::new);
    let arc_folder = (family(plan) == Family::Arc)
        .then(|| {
            let (plan, home) = (plan.clone(), home.map(Path::to_path_buf));
            patience.part(&patience::ARC_FOLDER, move |_| {
                arc_folder_of_plan(&plan, home.as_deref())
            })
        })
        .flatten()
        .flatten();
    let arc = arc_folder.clone().map(|folder| {
        patience.part(&patience::ARC_SIDEBAR, move |_| {
            crate::import_readers::arc_sidebar::load(&folder)
        })
    });
    let arc_spaces_known = !matches!(arc, Some(None));
    let arc = arc.flatten().flatten();
    let app_kinds = from_app(plan, asks);
    let mut dia: Option<Option<Result<DiaTabsResult, String>>> = None;
    let mut disk: Option<Option<Vec<(String, String)>>> = None;
    let mut out = Vec::new();
    for (index, profile) in plan.profiles.iter().enumerate() {
        if patience.cancelled() {
            break;
        }
        if !chromium_based {
            let mut read = firefox::read_firefox(plan, profile, patience);
            read.unanswered = patience.take_unanswered(plan);
            out.push(read);
            continue;
        }
        let sidebar_only = only_in_sidebar(plan, profile);
        let mut read = if sidebar_only {
            ReadProfile {
                name: profile.name.clone(),
                ..ReadProfile::default()
            }
        } else {
            read_chromium(plan, profile, &key, asks, patience)
        };
        if patience.cancelled() {
            break;
        }
        read.color = None;
        if let Some(key) = &key
            && !sidebar_only
        {
            read_secrets(plan, profile, key, &mut read, patience);
        }
        if wants(plan, "autofill") && !sidebar_only {
            read_autofill(plan, Path::new(&profile.path), &key, &mut read, patience);
        }
        if index + 1 == plan.profiles.len() || patience.cancelled() {
            key = None;
        }
        if family(plan) == Family::Arc && by_spaces(plan) {
            let all = arc
                .as_ref()
                .map(|sidebar| {
                    sidebar
                        .spaces
                        .iter()
                        .filter(|s| s.profile_id == profile.id)
                        .cloned()
                        .collect()
                })
                .ok_or_else(|| ARC_SIDEBAR_UNREAD.to_owned());
            if all.is_err() {
                read.notes.push(ARC_SIDEBAR_UNREAD.to_owned());
            }
            read.spaces = Some(all.map(|all| spaces_wanted(plan, all)));
        }
        if family(plan) == Family::Arc && wants(plan, "favorites") {
            read.favorites = Some(
                arc.as_ref()
                    .map(|sidebar| {
                        sidebar
                            .favorites
                            .get(&profile.id)
                            .cloned()
                            .unwrap_or_default()
                    })
                    .ok_or_else(|| ARC_SIDEBAR_UNREAD.to_owned()),
            );
        }
        if let Some(folder) = arc_folder
            .as_deref()
            .filter(|_| index == 0 && arc_spaces_known)
        {
            read_arc_extras(plan, home, folder, arc.as_ref(), &mut read, patience);
        }
        if read.dia.apple_script
            && let Some(disk) = disk.get_or_insert_with(|| {
                let own = plan.clone();
                patience.part(&patience::DIA_PROFILES, move |_| dia_disk_profiles(&own))
            })
        {
            match dia.get_or_insert_with(dia_tabs) {
                Some(Ok(result)) => {
                    let brought = crate::import_readers::dia_tabs::profiles_for(result, disk)
                        .get(&profile.id)
                        .map(|found| dia_profile_tabs(plan, found))
                        .unwrap_or_default();
                    if read.dia.unreadable && brought.is_empty() {
                        read.refused.extend(app_kinds.iter().copied());
                    }
                    read.tabs = Some(Ok(brought));
                }
                Some(Err(problem)) => read.tabs = Some(Err(problem.clone())),
                None => {}
            }
        }
        if patience.cancelled() {
            break;
        }
        let folder = arc_folder.as_deref();
        read_chromium_favicons(plan, folder, profile, arc.as_ref(), &mut read, patience);
        if !sidebar_only {
            let path = PathBuf::from(&profile.path);
            read.search_engine = patience
                .part(&patience::SEARCH_ENGINE, move |_| {
                    crate::import_readers::chromium_search_engine::read(&path)
                })
                .flatten();
        }
        read.unanswered = patience.take_unanswered(plan);
        out.push(read);
    }
    if let (Some(Some(Ok(result))), Some(Some(disk))) = (&dia, &disk) {
        if result.window_count == 0
            && let Some(first) = out.iter_mut().find(|r| r.dia.apple_script)
        {
            first.tabs = Some(Err(format!("{DIA_NOT_BROUGHT} Dia had no windows open.")));
        }
        let extra = crate::import_readers::dia_tabs::profiles_without_folder(
            result,
            disk,
            wants(plan, "pinnedTabs"),
            wants(plan, "tabs"),
        );
        ardia_telemetry::counts::add(
            "import_dia_profiles_matched",
            crate::import_readers::dia_tabs::profiles_for(result, disk).len() as u64,
        );
        ardia_telemetry::counts::add("import_dia_profiles_without_folder", extra.len() as u64);
        for extra in extra {
            out.push(ReadProfile {
                name: extra.name.clone(),
                tabs: Some(Ok(dia_profile_tabs(plan, extra))),
                dia: DiaOutcome {
                    source: true,
                    extra: true,
                    ..DiaOutcome::default()
                },
                ..ReadProfile::default()
            });
        }
    }
    out
}

fn listed_profiles(plan: &ImportPlan) -> Vec<(String, String)> {
    plan.profiles
        .iter()
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect()
}

fn dia_disk_profiles(plan: &ImportPlan) -> Vec<(String, String)> {
    let (Some(found), Some(root)) = (
        definition(&plan.source_id),
        plan.profiles
            .first()
            .and_then(|p| Path::new(&p.path).parent()),
    ) else {
        return listed_profiles(plan);
    };
    let mut all: Vec<(String, String)> = crate::import::chromium_profiles(found, root)
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect();
    for (id, name) in listed_profiles(plan) {
        if !all.iter().any(|(known, _)| *known == id) {
            all.push((id, name));
        }
    }
    all
}

fn dia_profile_tabs(
    plan: &ImportPlan,
    found: &crate::import_readers::dia_tabs::DiaTabsProfile,
) -> Vec<ImportedTab> {
    let mut tabs = Vec::new();
    if wants(plan, "pinnedTabs") {
        tabs.extend(found.pinned.iter().cloned());
    }
    if wants(plan, "tabs") {
        tabs.extend(found.tabs.iter().cloned().map(|mut t| {
            t.pinned = false;
            t
        }));
    }
    tabs
}
