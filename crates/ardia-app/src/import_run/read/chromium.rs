use super::*;
use crate::import::chromium_reads;

pub(crate) fn decrypted<T>(
    outcome: crate::import_readers::chromium_secrets::Outcome<T>,
    word: &str,
    browser: &str,
    read: &mut ReadProfile,
) -> Result<Vec<T>, String> {
    if outcome.undecryptable == 0 {
        return Ok(outcome.items);
    }
    read.secrets_left += 1;
    ardia_telemetry::counts::add(
        if word == "password" {
            "import_passwords_undecryptable"
        } else {
            "import_cookies_undecryptable"
        },
        outcome.undecryptable as u64,
    );
    if outcome.items.is_empty() {
        return Err(format!("The {browser} key didn't decrypt any {word}s"));
    }
    read.notes.push(format!(
        "{} couldn't be decrypted.",
        plural(outcome.undecryptable, word)
    ));
    Ok(outcome.items)
}

pub(super) fn read_secrets(
    plan: &ImportPlan,
    profile: &ImportBrowserProfile,
    key: &Arc<Result<crate::import_readers::chromium_secrets::Key, String>>,
    read: &mut ReadProfile,
    patience: &Patience<'_>,
) {
    use crate::import_readers::chromium_secrets;
    let path = Path::new(&profile.path);
    let now = ardia_state::store::now_ms() as f64;
    let browser = plan.source_name.as_str();
    if wants(plan, "passwords") {
        let key = Arc::clone(key);
        let found = patience.if_there(
            &patience::PASSWORDS,
            path,
            chromium_reads,
            move |path, stop| match &*key {
                Ok(key) => chromium_secrets::logins(path, key, stop),
                Err(problem) => Err(problem.clone()),
            },
        );
        read.passwords =
            found.map(|found| found.and_then(|found| decrypted(found, "password", browser, read)));
    }
    if wants(plan, "cookies") {
        let key = Arc::clone(key);
        let found = patience.if_there(
            &patience::COOKIES,
            path,
            chromium_reads,
            move |path, stop| match &*key {
                Ok(key) => chromium_secrets::cookies(path, key, now, stop),
                Err(problem) => Err(problem.clone()),
            },
        );
        read.cookies =
            found.map(|found| found.and_then(|found| decrypted(found, "cookie", browser, read)));
    }
}

pub(super) fn read_autofill(
    plan: &ImportPlan,
    profile: &Path,
    key: &HeldKey,
    read: &mut ReadProfile,
    patience: &Patience<'_>,
) {
    use crate::import_readers::chromium_autofill;
    let key = key.clone();
    let Some(found) = patience.if_there(
        &patience::AUTOFILL,
        profile,
        chromium_reads,
        move |profile, stop| chromium_autofill::load(profile, opened(&key), stop),
    ) else {
        return;
    };
    let found = match found {
        Ok(outcome) => {
            if outcome.locked_cards > 0 {
                read.notes.push(format!(
                    "Unlock {} to import {}.",
                    plan.source_name,
                    plural(outcome.locked_cards, "saved card")
                ));
            }
            if outcome.undecryptable > 0 {
                read.secrets_left += 1;
                read.notes.push(format!(
                    "{} couldn't be decrypted.",
                    plural(outcome.undecryptable, "card")
                ));
            }
            if outcome.addresses.len() >= chromium_autofill::MAX_ADDRESSES
                || outcome.cards.len() >= chromium_autofill::MAX_CARDS
            {
                ardia_telemetry::counts::count("import_autofill_capped");
            }
            ardia_telemetry::counts::add("import_cards_locked", outcome.locked_cards as u64);
            ardia_telemetry::counts::add(
                "import_cards_undecryptable",
                outcome.undecryptable as u64,
            );
            Ok((outcome.addresses, outcome.cards))
        }
        Err(problem) if problem == chromium_autofill::NO_AUTOFILL => Ok((Vec::new(), Vec::new())),
        Err(problem) => Err(problem),
    };
    read.autofill = Some(found);
}

pub(super) fn read_chromium(
    plan: &ImportPlan,
    profile: &ImportBrowserProfile,
    key: &HeldKey,
    asks: bool,
    patience: &Patience<'_>,
) -> ReadProfile {
    let path = Path::new(&profile.path);
    let mut read = ReadProfile {
        name: profile.name.clone(),
        default_profile: profile.is_default,
        ..ReadProfile::default()
    };
    let reads_file = reads_sidebar_file(plan, profile, asks);
    let app_kinds = from_app(plan, asks);
    let locked_tabs = plan.without_key && profile.tabs_need_key;
    if wants(plan, "tabs")
        && family(plan) == Family::Chromium
        && !reads_file
        && !app_kinds.contains(&"tabs")
        && !locked_tabs
    {
        let key = key.clone();
        let found = patience.if_there(&patience::TABS, path, chromium_reads, move |path, _| {
            crate::import_readers::chromium_sessions::load(path, opened(&key))
        });
        read.tabs = found.map(|found| {
            found.map(|session| {
                read.tab_groups = session.groups;
                session.tabs
            })
        });
    }
    if dia_source(plan, asks) {
        read.dia.source = true;
        if profile.dia_sidebar && !reads_file && wants(plan, "favorites") {
            read.refused.push("favorites");
            read.notes.push(FAVORITES_LOCKED.to_owned());
        }
    }
    if reads_file {
        platform::read_dia_sidebar(plan, profile, key, asks, &app_kinds, &mut read, patience);
    }
    read.dia.apple_script = !app_kinds.is_empty() && (!reads_file || read.dia.unreadable);
    if wants(plan, "bookmarks") {
        let label = plan.source_name.clone();
        read.bookmarks =
            patience.if_there(&patience::BOOKMARKS, path, chromium_reads, |path, _| {
                read_source(&ImportSource::ChromiumProfile {
                    label,
                    path: path.to_path_buf(),
                })
            });
    }
    if wants(plan, "history") {
        read.history = patience.if_there(
            &patience::HISTORY,
            path,
            chromium_reads,
            crate::import_readers::chromium_history::read_cancellable,
        );
    }
    if wants(plan, "extensions") {
        let path = path.to_path_buf();
        read.extensions = patience.part(&patience::EXTENSIONS, move |_| extensions::list(&path));
    }
    read
}
