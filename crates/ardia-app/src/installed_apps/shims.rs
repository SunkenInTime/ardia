use ardia_fs::settled_times::AskedAt;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::{InstalledApp, ShimsFolder};
use crate::control_scope::PerScope;

const SHIMS_RECHECK_AFTER: Duration = Duration::from_secs(2);
const MULTI_PROFILE_DIR: &str = "-";

type ShimProfiles = HashMap<String, Vec<String>>;

#[derive(Default)]
struct ShimsCache {
    checked: Option<(PathBuf, PathBuf, Instant)>,
    seen: Stamps,
    apps: Vec<ShimApp>,
    shim_profiles: ShimProfiles,
    reading: bool,
    problem: Option<String>,
}

#[derive(Clone, Copy, Default)]
struct Stamps {
    shims: Option<SystemTime>,
    local_state: Option<SystemTime>,
}

struct Reading {
    apps: Option<Vec<ShimApp>>,
    checked: HashSet<PathBuf>,
    problem: Option<String>,
    profiles: Option<ShimProfiles>,
    seen: Stamps,
}

#[derive(Default)]
struct Scan {
    apps: Vec<ShimApp>,
    checked: HashSet<PathBuf>,
    problem: Option<std::io::Error>,
}

#[derive(Clone, PartialEq, Eq)]
struct ShimApp {
    name: String,
    path: PathBuf,
    user_data_dir: PathBuf,
    shortcut_id: Option<String>,
    profile_dir: Option<String>,
    origin: String,
}

struct ShimPlist {
    name: String,
    user_data_dir: String,
    start_url: String,
    shortcut_id: Option<String>,
    profile_dir: Option<String>,
}

static CACHE: PerScope<ShimsCache> = PerScope::new();

pub(super) fn installed_app_matching(
    folder: &ShimsFolder,
    url: &str,
    now: Instant,
) -> (Option<InstalledApp>, bool) {
    let Some(origin) = origin_of(url) else {
        return (None, false);
    };
    CACHE.with(|cache| {
        if !cache.covers(folder) {
            return (None, true);
        }
        let app = cache
            .apps
            .iter()
            .find(|app| app.origin == origin && matches_profile(app, folder, &cache.shim_profiles))
            .map(|app| InstalledApp {
                name: app.name.clone(),
                path: Some(app.path.clone()),
                app_id: app.id().map(str::to_owned),
                profile_folder: profile_folder_of(app, folder),
            });
        (app, cache.is_stale(now))
    })
}

pub(super) fn is_still(app: &InstalledApp, url: &str) -> bool {
    let Some(path) = &app.path else {
        return false;
    };
    let Ok(Some(found)) = read_shim(path.clone()) else {
        return false;
    };
    found.id() == app.app_id.as_deref()
        && origin_of(url).is_some_and(|origin| origin == found.origin)
}

impl ShimApp {
    fn id(&self) -> Option<&str> {
        self.shortcut_id
            .as_deref()
            .or_else(|| app_id_from_data_dir(&self.user_data_dir))
    }
}

impl ShimsCache {
    fn covers(&self, folder: &ShimsFolder) -> bool {
        self.checked.as_ref().is_some_and(|(dir, chromium, _)| {
            *dir == folder.dir && *chromium == folder.chromium_dir
        })
    }

    fn is_stale(&self, now: Instant) -> bool {
        self.checked
            .as_ref()
            .is_none_or(|(_, _, at)| now.saturating_duration_since(*at) >= SHIMS_RECHECK_AFTER)
    }
}

pub(super) struct ReadingClaim(());

impl Drop for ReadingClaim {
    fn drop(&mut self) {
        CACHE.with(|cache| cache.reading = false);
    }
}

pub(super) fn claim_reading() -> Option<ReadingClaim> {
    let free = CACHE.with(|cache| !std::mem::replace(&mut cache.reading, true));
    free.then(|| ReadingClaim(()))
}

pub(super) fn read(folder: &ShimsFolder, began: Instant) -> bool {
    let known = CACHE.with(|cache| {
        cache
            .covers(folder)
            .then(|| (cache.seen, cache.apps.clone()))
    });
    let (seen, known) = known.unzip();
    let mut reading = Reading::of(folder, seen);
    reading.check_what_is_gone(&known.unwrap_or_default());
    commit(folder, reading, began)
}

fn commit(folder: &ShimsFolder, mut reading: Reading, began: Instant) -> bool {
    let (changed, problem) = CACHE.with(|cache| {
        let newer = cache.checked.as_ref().is_some_and(|(_, _, at)| *at > began);
        if newer {
            return (false, None);
        }
        if cache.covers(folder) {
            reading.keep_unchecked(&cache.apps);
        }
        let changed = reading
            .apps
            .as_ref()
            .is_some_and(|apps| *apps != cache.apps)
            || reading
                .profiles
                .as_ref()
                .is_some_and(|profiles| *profiles != cache.shim_profiles);
        let news = reading.problem != cache.problem;
        if let Some(apps) = reading.apps {
            cache.apps = apps;
            cache.problem = reading.problem;
        }
        if let Some(profiles) = reading.profiles {
            cache.shim_profiles = profiles;
        }
        cache.seen = reading.seen;
        cache.checked = Some((folder.dir.clone(), folder.chromium_dir.clone(), began));
        (changed, cache.problem.clone().filter(|_| news))
    });
    if let Some(problem) = problem {
        log::warn!("couldn't read every installed web app: {problem}");
    }
    changed
}

fn modified_at(path: &Path, asked_at: AskedAt) -> (Option<SystemTime>, bool) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (None, false);
    };
    (
        meta.modified().ok(),
        asked_at.sees_every_later_change_to(&meta),
    )
}

impl Reading {
    fn of(folder: &ShimsFolder, seen: Option<Stamps>) -> Self {
        let known = seen.unwrap_or_default();
        let asked_at = AskedAt::now();
        let (shims, shims_settled) = modified_at(&folder.dir, asked_at);
        let look = seen.is_none() || shims.is_none() || shims != known.shims;
        let found = look.then(|| scan(&folder.dir));
        let problem = found.as_ref().and_then(|found| found.problem.as_ref());
        let problem = problem.map(ToString::to_string);
        let shims = shims.filter(|_| problem.is_none());
        let (apps, checked) = found.map(|found| (found.apps, found.checked)).unzip();
        let path = folder.chromium_dir.join("Local State");
        let (local_state, state_settled) = modified_at(&path, asked_at);
        let (profiles, local_state) =
            if seen.is_some() && local_state.is_some() && local_state == known.local_state {
                (None, local_state)
            } else {
                match read_app_shim_profiles(&path) {
                    Ok(profiles) => (Some(profiles), local_state),
                    Err(problem) => {
                        let forget =
                            seen.is_none() || problem.kind() == std::io::ErrorKind::NotFound;
                        (forget.then(ShimProfiles::new), None)
                    }
                }
            };
        Self {
            apps,
            checked: checked.unwrap_or_default(),
            problem,
            profiles,
            seen: Stamps {
                shims: shims.filter(|_| shims_settled),
                local_state: local_state.filter(|_| state_settled),
            },
        }
    }

    fn check_what_is_gone(&mut self, known: &[ShimApp]) {
        if self.problem.is_some() {
            let gone = known.iter().map(|app| &app.path);
            let gone = gone.filter(|path| matches!(path.try_exists(), Ok(false)));
            self.checked.extend(gone.cloned());
        }
    }

    fn keep_unchecked(&mut self, current: &[ShimApp]) {
        let Some(apps) = self.apps.as_mut().filter(|_| self.problem.is_some()) else {
            return;
        };
        let unchecked = current.iter();
        apps.extend(
            unchecked
                .filter(|app| !self.checked.contains(&app.path))
                .cloned(),
        );
        sort_apps(apps);
    }
}

fn matches_profile(app: &ShimApp, folder: &ShimsFolder, shim_profiles: &ShimProfiles) -> bool {
    let Ok(relative) = app.user_data_dir.strip_prefix(&folder.chromium_dir) else {
        return false;
    };
    let Some(Component::Normal(first)) = relative.components().next() else {
        return false;
    };
    if first == OsStr::new(folder.profile_folder.as_str()) {
        return true;
    }
    if first != OsStr::new(MULTI_PROFILE_DIR) {
        return false;
    }
    if let Some(installed) = app.id().and_then(|id| shim_profiles.get(id)) {
        return installed.iter().any(|name| name == &folder.profile_folder);
    }
    match app.profile_dir.as_deref() {
        Some(profile) => profile == folder.profile_folder,
        None => true,
    }
}

fn app_id_from_data_dir(path: &Path) -> Option<&str> {
    path.file_name()
        .and_then(OsStr::to_str)
        .and_then(|name| name.strip_prefix("_crx_"))
        .filter(|id| !id.is_empty())
}

fn profile_folder_of(app: &ShimApp, folder: &ShimsFolder) -> Option<String> {
    let relative = app.user_data_dir.strip_prefix(&folder.chromium_dir).ok()?;
    match relative.components().next() {
        Some(Component::Normal(first)) => {
            let name = first.to_str()?;
            (name != MULTI_PROFILE_DIR).then(|| name.to_owned())
        }
        _ => None,
    }
}

fn read_app_shim_profiles(path: &Path) -> std::io::Result<ShimProfiles> {
    let raw = std::fs::read_to_string(path)?;
    let parsed: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    let mut out = HashMap::new();
    let Some(shims) = parsed
        .get("app_shims")
        .and_then(serde_json::Value::as_object)
    else {
        return Ok(out);
    };
    for (app_id, entry) in shims {
        let Some(profiles) = entry
            .get("installed_profiles")
            .and_then(serde_json::Value::as_array)
        else {
            continue;
        };
        let names = profiles
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect();
        out.insert(app_id.clone(), names);
    }
    Ok(out)
}

fn scan(dir: &Path) -> Scan {
    match std::fs::read_dir(dir) {
        Ok(entries) => scan_entries(entries),
        Err(problem) => {
            let mut nothing = Scan::default();
            nothing.miss(problem);
            nothing
        }
    }
}

fn scan_entries(entries: impl IntoIterator<Item = std::io::Result<std::fs::DirEntry>>) -> Scan {
    let mut scan = Scan::default();
    for entry in entries {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(problem) => {
                scan.miss(problem);
                continue;
            }
        };
        let checked = match read_shim(path.clone()) {
            Ok(app) => {
                scan.apps.extend(app);
                true
            }
            Err(problem) => !scan.miss(problem),
        };
        if checked {
            scan.checked.insert(path);
        }
    }
    sort_apps(&mut scan.apps);
    scan
}

impl Scan {
    fn miss(&mut self, problem: std::io::Error) -> bool {
        use std::io::ErrorKind::{InvalidData, NotADirectory, NotFound};
        let unread = !matches!(problem.kind(), NotFound | NotADirectory | InvalidData);
        if unread {
            self.problem.get_or_insert(problem);
        }
        unread
    }
}

fn sort_apps(apps: &mut [ShimApp]) {
    apps.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
}

fn read_shim(app_dir: PathBuf) -> std::io::Result<Option<ShimApp>> {
    if app_dir.extension().is_none_or(|ext| ext != "app") {
        return Ok(None);
    }
    let plist = read_shim_plist(&app_dir.join("Contents/Info.plist"))?;
    Ok(plist.and_then(|plist| {
        Some(ShimApp {
            name: plist.name,
            path: app_dir,
            user_data_dir: PathBuf::from(plist.user_data_dir),
            shortcut_id: plist.shortcut_id,
            profile_dir: plist.profile_dir,
            origin: origin_of(&plist.start_url)?,
        })
    }))
}

fn read_shim_plist(path: &Path) -> std::io::Result<Option<ShimPlist>> {
    std::fs::read_to_string(path).map(|plist| shim_plist(&plist))
}

fn shim_plist(plist: &str) -> Option<ShimPlist> {
    let name = plist_string(plist, "CrAppModeShortcutName")?;
    let start_url = plist_string(plist, "CrAppModeShortcutURL")?;
    let user_data_dir = plist_string(plist, "CrAppModeUserDataDir")?;
    let shortcut_id = plist_string(plist, "CrAppModeShortcutID").filter(|v| !v.is_empty());
    let profile_dir = plist_string(plist, "CrAppModeProfileDir").filter(|v| !v.is_empty());
    Some(ShimPlist {
        name,
        user_data_dir,
        start_url,
        shortcut_id,
        profile_dir,
    })
}

fn plist_string(plist: &str, key: &str) -> Option<String> {
    let key_open = format!("<key>{key}</key>");
    let key_at = plist.find(&key_open)?;
    let value = plist[key_at + key_open.len()..]
        .trim_start()
        .strip_prefix("<string>")?;
    let value_end = value.find("</string>")?;
    Some(unescape(&value[..value_end]))
}

fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn origin_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    match parsed.port() {
        Some(port) => Some(format!("{}://{host}:{port}", parsed.scheme())),
        None => Some(format!("{}://{host}", parsed.scheme())),
    }
}

#[cfg(test)]
fn clear_injected_shims() {
    CACHE.with(|cache| *cache = ShimsCache::default());
}

#[cfg(test)]
mod tests {
    use super::super::{captured_profile, captures_link_for_app, open_if_the_same};
    use super::*;
    use crate::coordinator::AppCoordinator;

    fn last_read_saw_an_older_folder() {
        CACHE.with(|cache| cache.seen.shims = Some(SystemTime::UNIX_EPOCH));
    }

    fn write_shim(dir: &Path, name: &str, start_url: &str, data_dir: &Path) {
        write_shim_with(dir, name, start_url, data_dir, None, None);
    }

    fn write_shim_with(
        dir: &Path,
        name: &str,
        start_url: &str,
        data_dir: &Path,
        shortcut_id: Option<&str>,
        profile_dir: Option<&str>,
    ) {
        let app = dir.join(format!("{name}.app/Contents"));
        std::fs::create_dir_all(&app).unwrap();
        let extra_id = shortcut_id
            .map(|id| format!("<key>CrAppModeShortcutID</key><string>{id}</string>"))
            .unwrap_or_default();
        let extra_profile = profile_dir
            .map(|p| format!("<key>CrAppModeProfileDir</key><string>{p}</string>"))
            .unwrap_or_default();
        let plist = format!(
            "<plist><dict>\
             <key>CrAppModeShortcutName</key><string>{name}</string>\
             <key>CrAppModeShortcutURL</key><string>{start_url}</string>\
             <key>CrAppModeUserDataDir</key><string>{}</string>\
             {extra_id}{extra_profile}\
             </dict></plist>",
            data_dir.to_string_lossy()
        );
        std::fs::write(app.join("Info.plist"), plist).unwrap();
    }

    fn matching(folder: &ShimsFolder, url: &str) -> Option<InstalledApp> {
        matching_at(folder, url, Instant::now())
    }

    fn matching_at(folder: &ShimsFolder, url: &str, now: Instant) -> Option<InstalledApp> {
        let (app, stale) = installed_app_matching(folder, url, now);
        if !stale {
            return app;
        }
        read(folder, now);
        installed_app_matching(folder, url, now).0
    }

    fn chromium_dir() -> PathBuf {
        PathBuf::from("/Users/me").join("Ardia").join("Chromium")
    }

    fn folder(dir: &Path, profile: &str) -> ShimsFolder {
        ShimsFolder {
            dir: dir.to_path_buf(),
            chromium_dir: chromium_dir(),
            profile_folder: profile.to_owned(),
        }
    }

    fn web_app_dir(profile: &str, id: &str) -> PathBuf {
        chromium_dir()
            .join(profile)
            .join("Web Applications")
            .join(id)
    }

    #[test]
    fn plist_values_are_read_and_unescaped() {
        let scratch = tempfile::tempdir().unwrap();
        write_shim(
            scratch.path(),
            "Notes",
            "https://notes.example/?a=1&amp;b=2",
            &web_app_dir("Default", "_crx_1"),
        );
        let app = scratch.path().join("Notes.app");
        let plist = read_shim_plist(&app.join("Contents/Info.plist"))
            .unwrap()
            .unwrap();
        assert_eq!(plist.name, "Notes");
        assert_eq!(plist.start_url, "https://notes.example/?a=1&b=2");
        assert_eq!(
            plist.user_data_dir,
            web_app_dir("Default", "_crx_1").to_string_lossy()
        );
        assert!(read_shim_plist(Path::new("/no/such/plist")).is_err());
        let keyless = scratch.path().join("Keyless.app/Contents");
        std::fs::create_dir_all(&keyless).unwrap();
        std::fs::write(keyless.join("Info.plist"), "<plist><dict/></plist>").unwrap();
        assert!(read_shim_plist(&keyless.join("Info.plist")).is_ok_and(|plist| plist.is_none()));
    }

    #[test]
    fn a_key_without_a_string_value_does_not_borrow_the_next_keys_string() {
        let plist = "<dict>\n\t<key>CrAppModeShortcutURL</key>\n\t<true/>\n\
                     \t<key>CrBundleIdentifier</key>\n\t<string>https://other.test/</string>\n</dict>";
        assert_eq!(plist_string(plist, "CrAppModeShortcutURL"), None);
        let spaced = "<key>CrAppModeShortcutName</key>\n\t\t<string>Mail</string>";
        assert_eq!(
            plist_string(spaced, "CrAppModeShortcutName").as_deref(),
            Some("Mail")
        );
    }

    #[test]
    fn origins_match_on_scheme_host_and_port() {
        assert_eq!(
            origin_of("https://www.youtube.com/watch?v=x"),
            Some("https://www.youtube.com".into())
        );
        assert_eq!(
            origin_of("http://example.com:8080/page"),
            Some("http://example.com:8080".into())
        );
        assert_eq!(
            origin_of("https://secure.test"),
            Some("https://secure.test".into())
        );
        assert_eq!(origin_of("about:blank"), None);
        assert_eq!(origin_of("file:///tmp/a.html"), None);
        assert_eq!(
            origin_of("https://user:pass@host.test/"),
            Some("https://host.test".into())
        );
        assert_eq!(
            origin_of("https://example.com:443/"),
            Some("https://example.com".into())
        );
        assert_eq!(
            origin_of("HTTPS://WWW.Example.COM/"),
            Some("https://www.example.com".into())
        );
        assert_eq!(
            origin_of("http://[::1]:3000/app"),
            Some("http://[::1]:3000".into())
        );
        assert_eq!(origin_of("https://"), None);
    }

    #[test]
    fn matching_uses_the_start_url_origin_and_skips_other_data_dirs() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        write_shim(
            scratch.path(),
            "YouTube",
            "https://www.youtube.com/?feature=ytca",
            &web_app_dir("Default", "_crx_1"),
        );
        write_shim(
            scratch.path(),
            "Chrome",
            "https://www.youtube.com/",
            &Path::new("/Users/me/Library/Application Support/Google/Chrome")
                .join("Default")
                .join("Web Applications")
                .join("_crx_9"),
        );
        write_shim(
            scratch.path(),
            "Notes",
            "https://notes.test/app",
            &web_app_dir("Default", "_crx_2"),
        );
        let f = folder(scratch.path(), "Default");
        clear_injected_shims();
        let matched = matching(&f, "https://www.youtube.com/watch?v=1").unwrap();
        assert_eq!(
            matched.name, "YouTube",
            "the Chrome-data-dir shim is skipped"
        );
        let notes = matching(&f, "https://notes.test/other/path").unwrap();
        assert_eq!(notes.name, "Notes");
        assert!(matching(&f, "https://elsewhere.test/").is_none());
        assert!(matching(&f, "about:blank").is_none());
        clear_injected_shims();
    }

    #[test]
    fn an_app_installed_in_another_profile_does_not_match() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        write_shim(
            scratch.path(),
            "Work Mail",
            "https://mail.test/",
            &web_app_dir("Profile work", "_crx_1"),
        );
        write_shim(
            scratch.path(),
            "Ten Mail",
            "https://ten.test/",
            &web_app_dir("Profile 10", "_crx_2"),
        );
        clear_injected_shims();
        assert!(matching(&folder(scratch.path(), "Default"), "https://mail.test/").is_none());
        assert_eq!(
            matching(
                &folder(scratch.path(), "Profile work"),
                "https://mail.test/"
            )
            .map(|app| app.name)
            .as_deref(),
            Some("Work Mail")
        );
        assert!(matching(&folder(scratch.path(), "Profile 1"), "https://ten.test/").is_none());
        clear_injected_shims();
    }

    #[test]
    fn multi_profile_shims_follow_local_state_installed_profiles() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        let shims = scratch.path().join("shims");
        let chromium = scratch.path().join("Chromium");
        std::fs::create_dir_all(&chromium).unwrap();
        let multi = chromium.join("-").join("Web Applications");
        write_shim_with(
            &shims,
            "YouTube",
            "https://www.youtube.com/",
            &multi.join("_crx_ytapp"),
            Some("ytapp"),
            Some(""),
        );
        write_shim_with(
            &shims,
            "Removed",
            "https://removed.test/",
            &multi.join("_crx_gone"),
            Some("gone"),
            Some(""),
        );
        write_shim_with(
            &shims,
            "Fresh",
            "https://fresh.test/",
            &multi.join("_crx_fresh"),
            Some("fresh"),
            Some(""),
        );
        std::fs::write(
            chromium.join("Local State"),
            r#"{"app_shims":{"ytapp":{"installed_profiles":["Profile work"]},"gone":{"installed_profiles":[]}}}"#,
        )
        .unwrap();
        let for_profile = |profile: &str| ShimsFolder {
            dir: shims.clone(),
            chromium_dir: chromium.clone(),
            profile_folder: profile.to_owned(),
        };
        clear_injected_shims();
        assert!(matching(&for_profile("Default"), "https://www.youtube.com/watch?v=1").is_none());
        assert_eq!(
            matching(
                &for_profile("Profile work"),
                "https://www.youtube.com/watch?v=1"
            )
            .map(|app| app.name)
            .as_deref(),
            Some("YouTube")
        );
        assert!(matching(&for_profile("Profile work"), "https://removed.test/").is_none());
        assert_eq!(
            matching(&for_profile("Default"), "https://fresh.test/")
                .map(|app| app.name)
                .as_deref(),
            Some("Fresh")
        );
        let local_state = chromium.join("Local State");
        std::fs::write(&local_state, "{broken").unwrap();
        let bumped = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&local_state)
            .unwrap()
            .set_modified(bumped)
            .unwrap();
        let later = Instant::now() + SHIMS_RECHECK_AFTER + Duration::from_secs(5);
        assert!(
            matching_at(
                &for_profile("Default"),
                "https://www.youtube.com/watch?v=1",
                later
            )
            .is_none(),
            "a failed Local State read keeps the last confirmed profile membership"
        );
        std::fs::write(
            &local_state,
            r#"{"app_shims":{"ytapp":{"installed_profiles":["Default","Profile work"]}}}"#,
        )
        .unwrap();
        let recovered = later + SHIMS_RECHECK_AFTER + Duration::from_secs(5);
        assert_eq!(
            matching_at(
                &for_profile("Default"),
                "https://www.youtube.com/watch?v=1",
                recovered
            )
            .map(|app| app.name)
            .as_deref(),
            Some("YouTube"),
            "a failed Local State read stays retryable once the file recovers"
        );
        clear_injected_shims();
    }

    #[test]
    fn a_shown_page_never_waits_for_the_first_read_or_a_recheck() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        let write = |name: &str, id: &str| {
            let url = format!("https://{}.test/", name.to_lowercase());
            write_shim(scratch.path(), name, &url, &web_app_dir("Default", id));
        };
        write("First", "_crx_1");
        let f = folder(scratch.path(), "Default");
        let start = Instant::now();
        let shown = |url: &str, now: Instant| {
            let (app, stale) = installed_app_matching(&f, url, now);
            (app.map(|app| app.name), stale)
        };
        clear_injected_shims();
        assert_eq!(shown("https://first.test/", start), (None, true));
        let claim = claim_reading().expect("nobody reads yet");
        assert!(claim_reading().is_none(), "one read at a time");
        assert!(read(&f, start), "the first read finds the app");
        assert_eq!(
            shown("https://first.test/", start),
            (Some("First".into()), false)
        );

        write("Second", "_crx_2");
        last_read_saw_an_older_folder();
        let later = start + SHIMS_RECHECK_AFTER;
        assert_eq!(
            shown("https://first.test/", later),
            (Some("First".into()), true),
            "a stale answer still shows while the folder is read again"
        );
        assert_eq!(shown("https://second.test/", later), (None, true));
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _claim = claim;
            panic!("told to crash");
        }));
        assert!(crashed.is_err());
        let _claim = claim_reading().expect("a read that ended lets the next one start");
        read(&f, later);
        assert_eq!(
            shown("https://second.test/", later),
            (Some("Second".into()), false)
        );
        assert!(!read(&f, later), "nothing changed, so nothing redraws");
        clear_injected_shims();
    }

    #[test]
    fn a_slow_scan_never_replaces_a_newer_one() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        let f = folder(scratch.path(), "Default");
        clear_injected_shims();
        let began = Instant::now();
        let slow = Reading::of(&f, None);
        write_shim(
            scratch.path(),
            "Notes",
            "https://notes.test/",
            &web_app_dir("Default", "_crx_1"),
        );
        let later = began + Duration::from_millis(1);
        assert!(read(&f, later));
        assert!(!commit(&f, slow, began), "the older scan is dropped");
        let shown = installed_app_matching(&f, "https://notes.test/", later).0;
        assert_eq!(shown.map(|app| app.name).as_deref(), Some("Notes"));
        clear_injected_shims();
    }

    #[test]
    fn a_clicks_read_that_beats_the_background_one_still_tells_the_menu() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let app = AppCoordinator::new(
            std::sync::Arc::new(ardia_state::BrowserStore::in_memory(
                ardia_ui::mock::fresh_state(),
                ardia_state::ids::IdGen::with_launch("installed-apps-menu"),
            )),
            std::sync::Arc::new(ardia_engine::MockBrowserEngine::started()),
            crate::coordinator::CoordinatorConfig::default(),
        );
        app.start();
        app.pump();
        let scratch = tempfile::tempdir().unwrap();
        write_shim(
            scratch.path(),
            "Notes",
            "https://notes.test/",
            &web_app_dir("Default", "_crx_1"),
        );
        let f = folder(scratch.path(), "Default");
        clear_injected_shims();
        let began = Instant::now();
        let in_background = Reading::of(&f, None);
        let before = app.menu_revision();
        app.read_shims_now(&f);
        app.pump();
        assert!(
            !commit(&f, in_background, began),
            "the late read says nothing"
        );
        assert_eq!(app.menu_revision(), before + 1);
        app.read_shims_now(&f);
        app.pump();
        assert_eq!(app.menu_revision(), before + 1, "nothing changed");
        clear_injected_shims();
    }

    #[test]
    fn an_app_taken_out_of_a_profile_is_not_opened_from_a_remembered_answer() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        write_shim(
            scratch.path(),
            "Notes",
            "https://notes.test/",
            &web_app_dir("Default", "_crx_1"),
        );
        let f = folder(scratch.path(), "Default");
        clear_injected_shims();
        let start = Instant::now();
        read(&f, start);
        std::fs::remove_dir_all(scratch.path().join("Notes.app")).unwrap();
        last_read_saw_an_older_folder();
        let acted = start + Duration::from_millis(1);
        let shown = installed_app_matching(&f, "https://notes.test/", acted).0;
        assert!(shown.is_some(), "the button may still show it");
        read(&f, acted);
        assert!(
            installed_app_matching(&f, "https://notes.test/", acted)
                .0
                .is_none()
        );
        clear_injected_shims();
    }

    #[test]
    fn a_sibling_of_the_chromium_dir_is_skipped() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        write_shim(
            scratch.path(),
            "Other",
            "https://www.youtube.com/",
            &chromium_dir()
                .with_file_name("ChromiumOther")
                .join("Default"),
        );
        clear_injected_shims();
        assert!(
            matching(
                &folder(scratch.path(), "Default"),
                "https://www.youtube.com/"
            )
            .is_none()
        );
        clear_injected_shims();
    }

    #[cfg(unix)]
    #[test]
    fn a_rescan_follows_a_different_shims_folder() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        write_shim(
            first.path(),
            "First",
            "https://first.test/",
            &web_app_dir("Default", "_crx_1"),
        );
        write_shim(
            second.path(),
            "Second",
            "https://second.test/",
            &web_app_dir("Default", "_crx_2"),
        );
        let stamp = std::fs::metadata(first.path()).unwrap().modified().unwrap();
        std::fs::File::open(second.path())
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        clear_injected_shims();
        assert!(matching(&folder(first.path(), "Default"), "https://first.test/").is_some());
        assert_eq!(
            matching(&folder(second.path(), "Default"), "https://second.test/")
                .map(|app| app.name)
                .as_deref(),
            Some("Second")
        );
        clear_injected_shims();
    }

    #[test]
    fn a_new_shim_shows_once_the_recheck_interval_passes() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        let shims = scratch.path().join("Chromium Apps.localized");
        let f = folder(&shims, "Default");
        let start = Instant::now();
        clear_injected_shims();
        assert!(matching_at(&f, "https://late.test/", start).is_none());
        write_shim(
            &shims,
            "Late",
            "https://late.test/",
            &web_app_dir("Default", "_crx_1"),
        );
        assert!(
            matching_at(&f, "https://late.test/", start + Duration::from_millis(500)).is_none(),
            "the folder isn't checked again within the interval"
        );
        assert_eq!(
            matching_at(
                &f,
                "https://late.test/",
                start + SHIMS_RECHECK_AFTER + Duration::from_millis(1)
            )
            .map(|app| app.name)
            .as_deref(),
            Some("Late")
        );
        clear_injected_shims();
    }

    #[test]
    fn a_folder_is_scanned_again_until_its_times_settle() {
        use ardia_fs::settled_times::{FILE_TIME_STEP, clock::after_the_last_change};
        let scratch = tempfile::tempdir().unwrap();
        write_shim(
            scratch.path(),
            "New",
            "https://new.test/",
            &web_app_dir("Default", "_crx_1"),
        );
        let f = folder(scratch.path(), "Default");
        let scanned_twice = || {
            let first = Reading::of(&f, None);
            Reading::of(&f, Some(first.seen)).apps.is_some()
        };
        for (after, again) in [(Duration::ZERO, true), (FILE_TIME_STEP, false)] {
            let scanned = after_the_last_change(scratch.path(), after, scanned_twice);
            assert_eq!(scanned, again, "asked {after:?} after the last change");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_shims_folder_retries_after_the_recheck_interval() {
        use std::os::unix::fs::PermissionsExt;

        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        let shims = scratch.path().join("shims");
        write_shim(
            &shims,
            "Locked",
            "https://locked.test/",
            &web_app_dir("Default", "_crx_1"),
        );
        std::fs::set_permissions(&shims, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read_dir(&shims).is_ok() {
            std::fs::set_permissions(&shims, std::fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let f = folder(&shims, "Default");
        let start = Instant::now();
        clear_injected_shims();
        assert!(matching_at(&f, "https://locked.test/", start).is_none());
        std::fs::set_permissions(&shims, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            matching_at(
                &f,
                "https://locked.test/",
                start + SHIMS_RECHECK_AFTER + Duration::from_millis(1)
            )
            .map(|app| app.name)
            .as_deref(),
            Some("Locked")
        );
        clear_injected_shims();
    }

    #[test]
    fn a_shims_folder_that_cant_be_read_to_the_end_is_read_again_and_loses_no_app() {
        let scratch = tempfile::tempdir().unwrap();
        for name in ["Kept", "Read"] {
            let data_dir = web_app_dir("Default", "_crx_1");
            write_shim(scratch.path(), name, "https://app.test/", &data_dir);
        }
        let whole = || std::fs::read_dir(scratch.path()).unwrap();
        let known = scan_entries(whole());
        assert!(known.problem.is_none() && known.apps.len() == 2);
        let only_read = whole().filter(|entry| {
            let entry = entry.as_ref().unwrap();
            entry.file_name() == "Read.app"
        });
        let broken = Err(std::io::Error::other("read failed"));
        let short = scan_entries(only_read.chain([broken]));
        assert_eq!(short.apps.len(), 1);
        let names = |mut reading: Reading| {
            reading.check_what_is_gone(&known.apps);
            reading.keep_unchecked(&known.apps);
            let apps = reading.apps.unwrap();
            apps.into_iter().map(|app| app.name).collect::<Vec<_>>()
        };
        let reading = |problem: Option<&str>| Reading {
            apps: Some(short.apps.clone()),
            checked: short.checked.clone(),
            problem: problem.map(str::to_owned),
            profiles: None,
            seen: Stamps::default(),
        };
        assert_eq!(
            names(reading(short.problem.as_ref().map(|_| "short"))),
            ["Kept", "Read"]
        );
        assert_eq!(names(reading(None)), ["Read"], "a whole read is believed");
        std::fs::remove_dir_all(scratch.path().join("Kept.app")).unwrap();
        assert_eq!(
            names(reading(Some("short"))),
            ["Read"],
            "it was uninstalled"
        );
    }

    #[test]
    fn an_app_replaced_by_something_else_is_forgotten_even_when_another_entry_cant_be_read() {
        let scratch = tempfile::tempdir().unwrap();
        let data_dir = web_app_dir("Default", "_crx_1");
        for name in ["Binary", "Emptied", "Replaced"] {
            write_shim(scratch.path(), name, "https://app.test/", &data_dir);
        }
        let list = || std::fs::read_dir(scratch.path()).unwrap();
        let known = scan_entries(list()).apps;
        assert_eq!(known.len(), 3);
        let plist = |name: &str| scratch.path().join(name).join("Contents/Info.plist");
        std::fs::write(plist("Binary.app"), b"bplist00\xff\xfe").unwrap();
        std::fs::remove_file(plist("Emptied.app")).unwrap();
        std::fs::write(plist("Replaced.app"), "<plist><dict></dict></plist>").unwrap();
        let broken = Err(std::io::Error::other("read failed"));
        let short = scan_entries(list().chain([broken]));
        let mut reading = Reading {
            apps: Some(short.apps),
            checked: short.checked,
            problem: short.problem.map(|problem| problem.to_string()),
            profiles: None,
            seen: Stamps::default(),
        };
        assert!(reading.problem.is_some());
        reading.check_what_is_gone(&known);
        reading.keep_unchecked(&known);
        assert!(reading.apps.unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn an_app_whose_file_cant_be_read_stays_installed_until_it_can() {
        use std::os::unix::fs::PermissionsExt;
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        let data_dir = web_app_dir("Default", "_crx_1");
        write_shim(scratch.path(), "Locked", "https://locked.test/", &data_dir);
        let plist = scratch.path().join("Locked.app/Contents/Info.plist");
        let mode = |mode| {
            std::fs::set_permissions(&plist, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let f = folder(scratch.path(), "Default");
        let start = Instant::now();
        let after =
            |rechecks: u32| start + (SHIMS_RECHECK_AFTER + Duration::from_millis(1)) * rechecks;
        clear_injected_shims();
        assert!(matching_at(&f, "https://locked.test/", start).is_some());
        mode(0o000);
        if std::fs::read(&plist).is_ok() {
            return;
        }
        last_read_saw_an_older_folder();
        assert!(matching_at(&f, "https://locked.test/", after(1)).is_some());
        let (problem, read_again) =
            CACHE.with(|cache| (cache.problem.clone(), cache.seen.shims.is_none()));
        assert!(problem.is_some() && read_again);
        mode(0o644);
        assert!(matching_at(&f, "https://locked.test/", after(2)).is_some());
        assert_eq!(CACHE.with(|cache| cache.problem.clone()), None);
        clear_injected_shims();
    }

    #[test]
    fn a_short_scan_keeps_only_what_is_known_when_it_is_saved() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        let f = folder(scratch.path(), "Default");
        let write = |name: &str| {
            let url = format!("https://{}.test/", name.to_lowercase());
            write_shim(
                scratch.path(),
                name,
                &url,
                &web_app_dir("Default", "_crx_1"),
            );
        };
        let shown = |now: Instant| {
            let known = |name: &str| {
                let url = format!("https://{name}.test/");
                installed_app_matching(&f, &url, now).0.is_some()
            };
            ["kept", "replaced", "added"].map(known)
        };
        write("Kept");
        write("Replaced");
        clear_injected_shims();
        let start = Instant::now();
        let step = |n: u32| start + Duration::from_millis(1) * n;
        assert!(read(&f, start));
        assert_eq!(shown(start), [true, true, false]);

        let known = CACHE.with(|cache| cache.apps.clone());
        let mut short = Reading::of(&f, None);
        short.apps = Some(Vec::new());
        short.checked.clear();
        short.problem = Some("read failed".into());
        short.check_what_is_gone(&known);

        let plist = scratch.path().join("Replaced.app/Contents/Info.plist");
        std::fs::write(plist, "<plist><dict></dict></plist>").unwrap();
        write("Added");
        last_read_saw_an_older_folder();
        assert!(read(&f, step(1)));
        assert_eq!(shown(step(1)), [true, false, true]);

        assert!(!commit(&f, short, step(2)), "nothing changed");
        assert_eq!(shown(step(2)), [true, false, true]);
        clear_injected_shims();
    }

    #[test]
    fn a_remembered_app_is_opened_only_while_it_is_still_the_same_one() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        let (url, page) = ("https://notes.test/", "https://notes.test/a?b=1");
        let write = |url: &str, id: &str| {
            write_shim(scratch.path(), "Notes", url, &web_app_dir("Default", id));
        };
        write(url, "_crx_notes");
        clear_injected_shims();
        let app = matching(&folder(scratch.path(), "Default"), page).unwrap();
        let opened = |url: &str| {
            let mut handed = None;
            let answer = open_if_the_same(&app, url, |path| {
                handed = Some(PathBuf::from(path));
                true
            });
            assert_eq!(answer, handed.is_some());
            handed
        };
        assert_eq!(opened(page).as_ref(), app.path.as_ref());
        assert_eq!(opened("https://other.test/"), None);
        write("https://other.test/", "_crx_notes");
        assert_eq!(opened(page), None, "another site's app");
        write(url, "_crx_other");
        assert_eq!(opened(page), None, "another app of the site");
        let plist = scratch.path().join("Notes.app/Contents/Info.plist");
        std::fs::write(&plist, "<plist><dict></dict></plist>").unwrap();
        assert_eq!(opened(page), None, "no web app any more");
        std::fs::remove_file(&plist).unwrap();
        std::fs::create_dir(&plist).unwrap();
        assert_eq!(opened(page), None, "it can't be read");
        clear_injected_shims();
    }

    #[test]
    fn a_non_ascii_host_does_not_panic() {
        assert_eq!(
            origin_of("http://é.example/"),
            Some("http://xn--9ca.example".into())
        );
    }

    #[test]
    fn a_matched_app_names_its_app_id_and_profile_folder() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let scratch = tempfile::tempdir().unwrap();
        write_shim_with(
            scratch.path(),
            "YouTube",
            "https://www.youtube.com/",
            &web_app_dir("Profile work", "_crx_ytapp"),
            Some("ytapp"),
            None,
        );
        write_shim(
            scratch.path(),
            "Notes",
            "https://notes.test/",
            &web_app_dir("Default", "_crx_2"),
        );
        let f = folder(scratch.path(), "Profile work");
        clear_injected_shims();
        let matched = matching(&f, "https://www.youtube.com/watch?v=1").unwrap();
        assert_eq!(matched.app_id.as_deref(), Some("ytapp"));
        assert_eq!(matched.profile_folder.as_deref(), Some("Profile work"));
        let notes = matching(&folder(scratch.path(), "Default"), "https://notes.test/x").unwrap();
        assert_eq!(notes.app_id.as_deref(), Some("2"));
        assert_eq!(notes.profile_folder.as_deref(), Some("Default"));
        clear_injected_shims();
    }

    #[test]
    fn links_are_captured_only_for_a_matching_app_outside_private_and_webkit() {
        let app = InstalledApp {
            name: "YouTube".into(),
            path: Some(PathBuf::from("/Applications/YouTube.app")),
            app_id: Some("ytapp".into()),
            profile_folder: Some("Default".into()),
        };
        assert!(captures_link_for_app(true, false, false, false, Some(&app)));
        assert!(!captures_link_for_app(
            false,
            false,
            false,
            false,
            Some(&app)
        ));
        assert!(!captures_link_for_app(true, true, false, false, Some(&app)));
        assert!(!captures_link_for_app(true, false, true, false, Some(&app)));
        assert!(!captures_link_for_app(true, false, false, true, Some(&app)));
        assert!(!captures_link_for_app(true, false, false, false, None));
    }

    fn pending_link(profile: Option<&str>) -> crate::events_pump::PendingLink {
        crate::events_pump::PendingLink {
            window: ardia_state::WindowId::new("w"),
            opener: ardia_state::TabId::new("t"),
            opener_engine: None,
            profile: profile.map(ardia_state::ProfileId::new),
            container: None,
            disposition: "foreground_tab".into(),
            app_link: false,
        }
    }

    #[test]
    fn a_link_is_captured_only_in_the_profile_it_was_created_in() {
        let created_in = ardia_state::ProfileId::new("work");
        assert_eq!(
            captured_profile(&pending_link(Some("work")), &created_in),
            Some(created_in.clone()),
            "the child keeps the profile it was created in"
        );
        let moved_to = ardia_state::ProfileId::new("personal");
        assert_eq!(
            captured_profile(&pending_link(Some("work")), &moved_to),
            None,
            "an opener that moved to another profile never captures"
        );
        assert_eq!(
            captured_profile(&pending_link(None), &moved_to),
            Some(moved_to.clone()),
            "a child without a recorded profile follows the opener's"
        );
    }

    #[test]
    fn a_link_clicked_in_a_container_stays_there() {
        let profile = ardia_state::ProfileId::new("work");
        let clicked_in_a_container = crate::events_pump::PendingLink {
            container: Some(ardia_state::ContainerId::new("bank")),
            ..pending_link(Some("work"))
        };
        assert_eq!(captured_profile(&clicked_in_a_container, &profile), None);
    }

    #[test]
    fn a_launch_for_a_loading_profile_waits_until_the_load_settles() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let store = std::sync::Arc::new(ardia_state::BrowserStore::in_memory(
            ardia_ui::mock::fresh_state(),
            ardia_state::ids::IdGen::with_launch("installed-apps-profile-wait"),
        ));
        let mock: std::sync::Arc<dyn ardia_engine::BrowserEngine> =
            std::sync::Arc::new(ardia_engine::MockBrowserEngine::started());
        let app = AppCoordinator::new(
            store,
            mock,
            crate::coordinator::CoordinatorConfig::default(),
        );
        app.start();
        let work = app
            .dispatch_action(ardia_state::actions::Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .unwrap()
            .profile
            .unwrap();
        assert!(app.engine_profile(&work).is_none(), "Work isn't loaded yet");
        app.bridge.lock().profile_waits.insert(work.clone(), 1);
        let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marked = ran.clone();
        app.when_profile_loaded(
            &work,
            Box::new(move |_: &AppCoordinator| {
                marked.store(true, std::sync::atomic::Ordering::SeqCst)
            }),
        );
        let ran_now = || ran.load(std::sync::atomic::Ordering::SeqCst);
        assert!(!ran_now(), "the launch waits for Work to load");
        app.wake_profile_load_waiters(&work);
        assert!(!ran_now(), "a load that is still out keeps it waiting");
        app.bridge.lock().profile_waits.remove(&work);
        app.wake_profile_load_waiters(&work);
        assert!(ran_now(), "the launch goes ahead once the load settles");
    }

    #[test]
    fn an_app_without_an_id_never_takes_the_link() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let store = std::sync::Arc::new(ardia_state::BrowserStore::in_memory(
            ardia_ui::mock::fresh_state(),
            ardia_state::ids::IdGen::with_launch("installed-apps-noid"),
        ));
        let mock: std::sync::Arc<dyn ardia_engine::BrowserEngine> =
            std::sync::Arc::new(ardia_engine::MockBrowserEngine::started());
        let app = AppCoordinator::new(
            store,
            mock,
            crate::coordinator::CoordinatorConfig::default(),
        );
        app.start();
        let profile = app.store().snapshot().profile_order[0].clone();
        let idless = InstalledApp {
            name: "Notes".into(),
            path: Some(PathBuf::from("/Applications/Notes.app")),
            app_id: None,
            profile_folder: None,
        };
        let took = app.open_link_in_installed_app(
            "https://notes.test/x",
            &idless,
            &profile,
            "links_opened_in_apps",
            |_| panic!("a launch that never started must not count as opened"),
            |_| panic!("a launch that never started must not run its fallback"),
        );
        assert!(!took, "the caller keeps the normal path");
    }
}
