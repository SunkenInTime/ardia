mod extensions;
mod imported;
mod reads;
mod secure_dns;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use ardia_state::ProfileId;
use ardia_ui::host_data::HostTopics;
use ardia_ui::settings::data::{CallReply, SettingsCall, SettingsQuery};
use futures::channel::oneshot;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::coordinator::AppCoordinator;
use crate::path_picker::{PathRequest, read_picked, write_picked};

fn shown_error(error: ardia_engine::EngineError) -> String {
    match error {
        ardia_engine::EngineError::Service { message, .. } => message,
        other => other.to_string(),
    }
}

pub const UNLOCK_FOR: Duration = Duration::from_secs(5 * 60);
pub const PASSWORDS_FILE_NAME: &str = "Ardia Passwords.csv";

#[derive(Default)]
pub struct SettingsValues {
    entries: HashMap<SettingsQuery, (Value, u64)>,
    next_revision: u64,
}

impl SettingsValues {
    pub fn get(&self, query: &SettingsQuery) -> Option<&Value> {
        self.entries.get(query).map(|(value, _)| value)
    }

    pub fn revision_of(&self, query: &SettingsQuery) -> Option<u64> {
        self.entries.get(query).map(|(_, revision)| *revision)
    }

    pub fn keys(&self) -> impl Iterator<Item = &SettingsQuery> {
        self.entries.keys()
    }

    pub fn contains_key(&self, query: &SettingsQuery) -> bool {
        self.entries.contains_key(query)
    }

    pub fn insert(&mut self, query: SettingsQuery, value: Value) {
        self.next_revision += 1;
        self.entries.insert(query, (value, self.next_revision));
    }

    pub fn remove(&mut self, query: &SettingsQuery) {
        self.entries.remove(query);
    }
}

#[derive(Default)]
pub struct SettingsServices {
    values: SettingsValues,
    asked: HashSet<SettingsQuery>,
    reads: u64,
    newest_reads: HashMap<SettingsQuery, u64>,
    #[cfg(test)]
    held: Option<Vec<oneshot::Sender<Option<Value>>>>,
    unlocked: HashMap<ProfileId, Instant>,
}

impl SettingsServices {
    fn begin_read(&mut self, query: &SettingsQuery) -> u64 {
        self.reads += 1;
        self.newest_reads.insert(query.clone(), self.reads);
        self.reads
    }

    pub fn unlocked(&self, profile: &ProfileId, now: Instant) -> bool {
        self.unlocked
            .get(profile)
            .is_some_and(|at| now.saturating_duration_since(*at) < UNLOCK_FOR)
    }

    pub fn forget(&mut self, queries: &[SettingsQuery]) {
        for query in queries {
            self.values.remove(query);
            self.asked.remove(query);
            self.newest_reads.remove(query);
        }
    }

    pub fn forget_profile(&mut self, profile: &ProfileId) {
        self.values
            .entries
            .retain(|query, _| query.profile() != Some(profile));
        self.asked.retain(|query| query.profile() != Some(profile));
        self.newest_reads
            .retain(|query, _| query.profile() != Some(profile));
        self.unlocked.remove(profile);
    }
}

pub fn origin_of_login(url: &str) -> String {
    let trimmed = url.trim();
    let has_scheme = trimmed.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    let absolute = if has_scheme {
        trimmed.to_owned()
    } else if let Some(rest) = trimmed.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        format!("https://{trimmed}")
    };
    let Some((scheme, rest)) = absolute.split_once("://") else {
        return String::new();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() {
        return String::new();
    }
    format!("{scheme}://{host}")
}

fn answered(value: Value) -> CallReply {
    let (answer, reply) = oneshot::channel();
    let _ = answer.send(Ok(value));
    reply
}

fn refused(message: &str) -> CallReply {
    let (answer, reply) = oneshot::channel();
    let _ = answer.send(Err(message.to_owned()));
    reply
}

impl AppCoordinator {
    pub(crate) fn settings_value_of(&self, query: &SettingsQuery) -> Option<Value> {
        if let SettingsQuery::PasswordsUnlocked(profile) = query {
            let open = self
                .bridge
                .lock()
                .settings_services
                .unlocked(profile, Instant::now());
            return Some(Value::Bool(open));
        }
        if query == &SettingsQuery::ControlApprovals {
            self.note_approvals_seen();
        }
        let (cached, ask) = {
            let mut bridge = self.bridge.lock();
            let services = &mut bridge.settings_services;
            (
                services.values.get(query).cloned(),
                services.asked.insert(query.clone()),
            )
        };
        if ask {
            self.fetch_settings_value(query.clone());
        }
        cached
    }

    pub(crate) fn settings_revision_of(&self, query: &SettingsQuery) -> Option<u64> {
        if matches!(
            query,
            SettingsQuery::PasswordsUnlocked(_) | SettingsQuery::ControlApprovals
        ) {
            return None;
        }
        self.bridge
            .lock()
            .settings_services
            .values
            .revision_of(query)
    }

    pub(crate) fn cached_settings_value(&self, query: &SettingsQuery) -> Option<Value> {
        self.bridge
            .lock()
            .settings_services
            .values
            .get(query)
            .cloned()
    }

    fn fetch_settings_value(&self, query: SettingsQuery) {
        if query == SettingsQuery::SavedInstallId {
            self.fetch_saved_install_id();
            return;
        }
        if query == SettingsQuery::ControlApprovals {
            self.fetch_control_approvals();
            return;
        }
        if let SettingsQuery::HiddenElements(profile) = &query {
            self.fetch_hidden_elements(profile.clone());
            return;
        }
        let read = self.bridge.lock().settings_services.begin_read(&query);
        let me = self.weak();
        let asked = std::time::Instant::now();
        self.spawn(async move {
            let Some(me) = me.upgrade() else {
                return;
            };
            let Some(profile) = query.profile().cloned() else {
                return;
            };
            let (Some(engine), Some(dir)) = (me.engine(), me.service_profile_dir(&profile)) else {
                me.bridge.lock().settings_services.asked.remove(&query);
                let _ = me.resolve_profile(&profile);
                return;
            };
            let expected_folder =
                crate::reconcile::canonical_profile_folder(&me.store().snapshot(), &profile);
            let expected_gen = me.bridge.lock().profile_generation(&profile);
            let services = ardia_engine::Services::new(engine.as_ref(), &dir);
            let asked_at = Instant::now();
            let reply = match &query {
                SettingsQuery::Passwords(_) => services.passwords().list().await,
                SettingsQuery::NeverSaved(_) => services.passwords().exceptions().await,
                SettingsQuery::Addresses(_) => services.autofill().addresses().await,
                SettingsQuery::Cards(_) => services.autofill().cards().await,
                SettingsQuery::SiteOrigins(_) => services.sites().origins().await,
                SettingsQuery::Site(_, origin) => services.sites().settings(origin).await,
                SettingsQuery::Zooms(_) => services.sites().zoom_levels().await,
                SettingsQuery::Extensions(_) => match services.extensions().list().await {
                    Ok(listed) => {
                        let listed = crate::extension_package::localized_listing(
                            listed,
                            &crate::idle_profiles::profile_dir_on_disk(engine.as_ref(), &dir),
                        );
                        let ids = enabled_extension_ids(&listed);
                        let grants = if ids.is_empty() {
                            None
                        } else {
                            services
                                .extensions()
                                .active_grants(&ids)
                                .await
                                .inspect_err(|problem| {
                                    log::debug!("extension grants weren't read: {problem}")
                                })
                                .ok()
                        };
                        Ok(match grants {
                            Some(grants) => with_api_permissions(listed, &grants),
                            None => listed,
                        })
                    }
                    failed => failed,
                },
                SettingsQuery::PasswordsUnlocked(_)
                | SettingsQuery::SavedInstallId
                | SettingsQuery::ControlApprovals
                | SettingsQuery::HiddenElements(_) => return,
            };
            ardia_profile::record_latency_since(ardia_profile::Span::SettingsQuery, asked);
            {
                let current_state = me.store().snapshot();
                let mut bridge = me.bridge.lock();
                if !current_state.profiles.contains_key(&profile)
                    || crate::reconcile::canonical_profile_folder(&current_state, &profile)
                        != expected_folder
                    || bridge.profile_generation(&profile) != expected_gen
                {
                    return;
                }
                let services = &mut bridge.settings_services;
                if services.newest_reads.get(&query) != Some(&read) {
                    return;
                }
                match reply {
                    Ok(value) => {
                        if matches!(query, SettingsQuery::Passwords(_)) {
                            note_password_list_shown(&value, asked_at.elapsed());
                        }
                        if matches!(query, SettingsQuery::Extensions(_))
                            && let Some(rows) = value.get("extensions").and_then(Value::as_array)
                        {
                            let recovered = rows
                                .iter()
                                .filter(|row| {
                                    row["location"].as_str() == Some("FROM_STORE")
                                        && row["fromWebStore"].as_bool() != Some(true)
                                })
                                .count();
                            if recovered != 0 {
                                ardia_telemetry::counts::add(
                                    "extension_settings_store_sources_recovered",
                                    recovered as u64,
                                );
                            }
                        }
                        let value = shaped_reply(&query, value);
                        services.values.insert(query, value);
                    }
                    Err(problem) => {
                        log::debug!("settings data {query:?} wasn't read: {problem}");
                        services.asked.remove(&query);
                        return;
                    }
                }
            }
            me.signal.emit(HostTopics::SYNC);
        });
    }

    pub(crate) fn refresh_settings_values(&self, queries: Vec<SettingsQuery>) {
        self.bridge.lock().settings_services.forget(&queries);
        self.refetch_settings_queries(queries);
        self.signal.emit(HostTopics::SYNC);
    }

    pub(crate) fn recheck_settings_values(&self, wanted: impl Fn(&SettingsQuery) -> bool) {
        let known: HashSet<SettingsQuery> = {
            let services = &self.bridge.lock().settings_services;
            let known = services.values.keys().chain(&services.asked);
            known.cloned().collect()
        };
        self.refetch_settings_queries(known.into_iter().filter(wanted));
    }

    fn refetch_settings_queries(&self, queries: impl IntoIterator<Item = SettingsQuery>) {
        for query in queries {
            if !matches!(query, SettingsQuery::PasswordsUnlocked(_)) {
                self.bridge
                    .lock()
                    .settings_services
                    .asked
                    .insert(query.clone());
                self.fetch_settings_value(query);
            }
        }
    }

    fn fetch_saved_install_id(&self) {
        let Some(dir) = self.config.data_dir.clone() else {
            return;
        };
        let (found, read) = oneshot::channel();
        std::thread::spawn(move || {
            let _ = found.send(crate::sharing_doc::install_id(&dir));
        });
        let answer = async move {
            let id = read.await.ok().flatten();
            let watch = ardia_telemetry::client()
                .and_then(|client| client.watch_status())
                .map(|(report, until, turned_sharing_on)| {
                    json!({ "report": report, "until": until, "turnedSharingOn": turned_sharing_on })
                });
            Some(json!({ "installId": id, "watch": watch }))
        };
        self.store_newest_answer(SettingsQuery::SavedInstallId, answer, |_| true);
    }

    fn fetch_hidden_elements(&self, profile: ProfileId) {
        let query = SettingsQuery::HiddenElements(profile.clone());
        let Some(read) = self.profile_hidden_filters(&profile) else {
            self.bridge.lock().settings_services.asked.remove(&query);
            let _ = self.resolve_profile(&profile);
            return;
        };
        let expected_folder =
            crate::reconcile::canonical_profile_folder(&self.store().snapshot(), &profile);
        let expected_gen = self.bridge.lock().profile_generation(&profile);
        let answer = async move {
            let filters = read.await.unwrap_or_else(|problem| {
                log::debug!("hidden elements weren't read: {problem}");
                Vec::new()
            });
            Some(json!(filters))
        };
        self.store_newest_answer(query, answer, move |me| {
            let current_state = me.store().snapshot();
            current_state.profiles.contains_key(&profile)
                && crate::reconcile::canonical_profile_folder(&current_state, &profile)
                    == expected_folder
                && me.bridge.lock().profile_generation(&profile) == expected_gen
        });
    }

    pub(crate) fn hidden_elements_changed_for_settings(&self) {
        let stale: HashSet<SettingsQuery> = {
            let services = &self.bridge.lock().settings_services;
            let known = services.values.keys().chain(&services.asked);
            known
                .filter(|query| matches!(query, SettingsQuery::HiddenElements(_)))
                .cloned()
                .collect()
        };
        if !stale.is_empty() {
            self.refresh_settings_values(stale.into_iter().collect());
        }
    }

    fn restore_hidden_for_settings(&self, profile: &ProfileId, filters: Vec<String>) -> CallReply {
        let Some(restore) = self.restore_profile_hidden(profile, filters) else {
            return refused("the profile isn't open");
        };
        let (answer, reply) = oneshot::channel();
        let me = self.weak();
        self.spawn(async move {
            let result = restore.await;
            if let Some(me) = me.upgrade() {
                me.hidden_elements_changed_for_settings();
            }
            let _ = answer.send(result.map(|()| json!({})));
        });
        reply
    }

    fn read_user_filters_for_settings(&self, profile: &ProfileId) -> CallReply {
        let Some(read) = self.profile_user_filters(profile) else {
            return refused("the profile isn't open");
        };
        let (answer, reply) = oneshot::channel();
        self.spawn(async move {
            let result = read.await.and_then(|value| match value {
                Value::String(_) => Ok(value),
                _ => Err("uBlock Origin gave no filters".to_owned()),
            });
            let _ = answer.send(result);
        });
        reply
    }

    fn save_user_filters_for_settings(
        &self,
        profile: &ProfileId,
        expected: &str,
        text: &str,
    ) -> CallReply {
        let Some(save) = self.save_profile_user_filters(profile, expected, text) else {
            return refused("the profile isn't open");
        };
        let (answer, reply) = oneshot::channel();
        let me = self.weak();
        self.spawn(async move {
            let result = save.await;
            match &result {
                Ok(_) => {
                    ardia_telemetry::counts::count("content_blocker_user_filters_saved");
                    if let Some(me) = me.upgrade() {
                        me.hidden_elements_changed_for_settings();
                        me.refresh_content_blocker();
                    }
                }
                Err(_) => {
                    ardia_telemetry::counts::count("content_blocker_user_filters_save_failures");
                }
            }
            let _ = answer.send(result.map(|_| json!({})));
        });
        reply
    }

    fn add_extension_from_link(&self, profile: &ProfileId, link: &str) -> CallReply {
        let (answer, reply) = oneshot::channel();
        let result = match ardia_state::extension_rules::web_store_extension_id(link) {
            None => Err(ardia_state::extension_rules::NOT_A_STORE_LINK.to_owned()),
            Some(id) => {
                self.open_in_extension_profile(
                    profile,
                    &[ardia_state::extension_rules::web_store_detail_url(&id)],
                );
                Ok(json!({ "opened": id }))
            }
        };
        let _ = answer.send(result);
        reply
    }

    fn choose_unpacked_extension(&self) -> CallReply {
        let chosen = self.choose_path(crate::path_picker::PathRequest::OpenFolder);
        let (answer, reply) = oneshot::channel();
        self.spawn(async move {
            let folder = match chosen.await {
                Ok(Ok(Some(folder))) => folder,
                Ok(Err(problem)) => {
                    let _ = answer.send(Err(problem));
                    return;
                }
                Ok(Ok(None)) | Err(_) => {
                    let _ = answer.send(Ok(json!({})));
                    return;
                }
            };
            let (found, read) = oneshot::channel();
            std::thread::spawn(move || {
                let _ = found.send(crate::extension_package::inspect_unpacked(&folder));
            });
            let info = read
                .await
                .unwrap_or_else(|_| json!({ "error": "the folder couldn't be read" }));
            let _ = answer.send(Ok(info));
        });
        reply
    }

    fn fetch_control_approvals(&self) {
        let (found, read) = oneshot::channel();
        if let Some(dir) = self.config.data_dir.clone() {
            let doorbell = self.control_doorbell_on();
            std::thread::spawn(move || {
                let now = ardia_state::store::now_ms() as f64 / 1000.0;
                let _ = found.send(crate::control_approvals::read_wire(&dir, now, doorbell));
            });
        } else {
            let _ = found.send(json!({ "approvals": [], "problem": "Ardia has no data folder." }));
        }
        let answer = async move { read.await.ok() };
        self.store_newest_answer(SettingsQuery::ControlApprovals, answer, |_| true);
    }

    fn run_off_thread(
        &self,
        work: impl FnOnce() -> Result<Value, String> + Send + 'static,
        stale: Vec<SettingsQuery>,
    ) -> CallReply {
        let (answer, reply) = oneshot::channel();
        let (done, finished) = oneshot::channel();
        let carried = crate::counted::carried();
        std::thread::spawn(move || {
            let _counting = carried.enter();
            let _ = done.send(work());
        });
        let me = self.weak();
        self.spawn(async move {
            let result = finished
                .await
                .unwrap_or_else(|_| Err("the work stopped".to_owned()));
            if result.is_ok()
                && !stale.is_empty()
                && let Some(me) = me.upgrade()
            {
                me.refresh_settings_values(stale);
            }
            let _ = answer.send(result);
        });
        reply
    }

    pub(crate) fn settings_call_in(&self, call: SettingsCall, dir: Option<String>) -> CallReply {
        match &call {
            SettingsCall::SecureDns(request) => return self.secure_dns(request),
            SettingsCall::ExportBookmarks(profile) => {
                return self.export_bookmarks_for_settings(profile);
            }
            SettingsCall::ResetAnonymousId => {
                let Some(dir) = self.config.data_dir.clone() else {
                    return refused("no data folder");
                };
                return self.run_off_thread(move || reset_install_id(&dir), call.stale());
            }
            SettingsCall::StopWatch => {
                return self.run_off_thread(
                    || {
                        if let Some(client) = ardia_telemetry::client() {
                            client.stop_watch();
                        }
                        Ok(Value::Null)
                    },
                    call.stale(),
                );
            }
            SettingsCall::Recheck(queries) => {
                self.recheck_settings_values(|query| queries.contains(query));
                return answered(Value::Null);
            }
            SettingsCall::RevokeApproval(key) => {
                let Some(dir) = self.config.data_dir.clone() else {
                    return refused("no data folder");
                };
                let key = key.clone();
                let me = self.weak();
                return self.run_off_thread(
                    move || {
                        let coordinator =
                            me.upgrade().ok_or_else(|| "Ardia is closing.".to_owned())?;
                        coordinator
                            .revoke_control_key(&dir, &key)
                            .map(|removed| json!({ "removed": removed }))
                    },
                    call.stale(),
                );
            }
            SettingsCall::RestoreHiddenElements { profile, filters } => {
                return self.restore_hidden_for_settings(profile, filters.clone());
            }
            SettingsCall::ReadUserFilters(profile) => {
                return self.read_user_filters_for_settings(profile);
            }
            SettingsCall::SaveUserFilters {
                profile,
                expected,
                text,
            } => {
                return self.save_user_filters_for_settings(profile, expected, text);
            }
            SettingsCall::AddExtensionFromLink(profile, link) => {
                return self.add_extension_from_link(profile, link);
            }
            SettingsCall::ChooseUnpackedExtension(_) => {
                return self.choose_unpacked_extension();
            }
            SettingsCall::ViewMyData => {
                let Some(dir) = self.config.data_dir.clone() else {
                    return refused("no data folder");
                };
                let downloads = local_copy_folder(&dir, self.config.scratch);
                let reveal = !self.config.background;
                let consent = crate::counted::token();
                return self.run_off_thread(
                    move || {
                        let exported = export_local_copy(
                            &dir,
                            &downloads,
                            ardia_state::store::now_ms(),
                            reveal,
                        );
                        ardia_telemetry::capture_for(
                            LOCAL_COPY_EXPORTED_EVENT,
                            local_copy_exported_properties(&exported),
                            consent.as_ref(),
                        );
                        exported
                    },
                    Vec::new(),
                );
            }
            _ => {}
        }
        let Some(profile) = call.profile().cloned() else {
            return refused("no profile");
        };
        let (Some(engine), Some(dir)) = (self.engine(), dir) else {
            return refused("the profile isn't open");
        };
        if let SettingsCall::RevealPassword { .. } = &call
            && !self
                .bridge
                .lock()
                .settings_services
                .unlocked(&profile, Instant::now())
        {
            return refused("Not authenticated");
        }
        let (answer, reply) = oneshot::channel();
        let carry_profile = self.store().snapshot().engine_profile(&profile);
        let me = self.weak();
        self.spawn(async move {
            let services = ardia_engine::Services::new(engine.as_ref(), &dir);
            let stale = call.stale();
            let installs = matches!(call, SettingsCall::InstallUnpackedExtension { .. });
            let changes_extensions = matches!(
                call,
                SettingsCall::SetExtensionEnabled { .. }
                    | SettingsCall::ConfigureExtension { .. }
                    | SettingsCall::ReloadExtension { .. }
                    | SettingsCall::UninstallExtension { .. }
                    | SettingsCall::InstallUnpackedExtension { .. }
            );
            let result: Result<Value, String> = match call {
                SettingsCall::UnlockPasswords(_) => {
                    let reply = services.passwords().unlock().await;
                    let open = reply
                        .as_ref()
                        .ok()
                        .and_then(|v| v.get("unlocked").and_then(Value::as_bool))
                        .unwrap_or(false);
                    if open && let Some(me) = me.upgrade() {
                        me.bridge
                            .lock()
                            .settings_services
                            .unlocked
                            .insert(profile.clone(), Instant::now());
                        me.relock_later(profile.clone());
                    }
                    reply.map_err(shown_error)
                }
                SettingsCall::RevealPassword {
                    origin, username, ..
                } => services
                    .passwords()
                    .reveal(&origin, &username)
                    .await
                    .map(|secret| json!({ "password": secret.expose().get("password").cloned() }))
                    .map_err(shown_error),
                SettingsCall::UpdatePassword {
                    origin,
                    username,
                    new_username,
                    password,
                    ..
                } => services
                    .passwords()
                    .update(
                        &origin,
                        &username,
                        new_username.as_deref(),
                        Zeroizing::new(password.0),
                    )
                    .await
                    .map(|_| json!({ "ok": true }))
                    .map_err(shown_error),
                SettingsCall::RemovePassword {
                    origin, username, ..
                } => services
                    .passwords()
                    .remove(&origin, &username)
                    .await
                    .map_err(shown_error),
                SettingsCall::AllowSaving { origin, .. } => services
                    .passwords()
                    .allow(&origin)
                    .await
                    .map_err(shown_error),
                SettingsCall::ImportPasswords(_) => {
                    import_passwords_csv(
                        services,
                        choose_from(&me, PathRequest::open_file(&["csv"])),
                    )
                    .await
                }
                SettingsCall::ExportPasswords(_) => {
                    export_passwords_csv(
                        services,
                        choose_from(&me, PathRequest::save(PASSWORDS_FILE_NAME)),
                    )
                    .await
                }
                SettingsCall::SaveAddress { address, .. } => services
                    .autofill()
                    .save_address(address)
                    .await
                    .map_err(shown_error),
                SettingsCall::SaveCard { card, number, .. } => services
                    .call_secret(
                        "ac_autofill_save_card",
                        json!({ "card": card, "number": number.map(|n| n.0).unwrap_or_default() }),
                    )
                    .await
                    .map(|secret| json!({ "id": secret.expose().get("id").cloned() }))
                    .map_err(shown_error),
                SettingsCall::RemoveAutofill { id, .. } => {
                    services.autofill().remove(&id).await.map_err(shown_error)
                }
                SettingsCall::CardNumber { id, .. } => services
                    .autofill()
                    .card_number(&id)
                    .await
                    .map(|secret| json!({ "number": secret.expose().get("number").cloned() }))
                    .map_err(shown_error),
                SettingsCall::SetSiteSetting {
                    origin,
                    kind,
                    value,
                    ..
                } => match me.upgrade() {
                    Some(me) => me
                        .write_site_setting(services, &origin, Some((&kind, &value)))
                        .await
                        .map_err(shown_error),
                    None => Err("the profile isn't open".to_owned()),
                },
                SettingsCall::ResetSite { origin, .. } => match me.upgrade() {
                    Some(me) => me
                        .write_site_setting(services, &origin, None)
                        .await
                        .map_err(shown_error),
                    None => Err("the profile isn't open".to_owned()),
                },
                SettingsCall::ClearSiteData { origin, .. } => match me.upgrade() {
                    Some(me) => me
                        .clear_one_site(
                            std::sync::Arc::clone(&engine),
                            dir.clone(),
                            carry_profile,
                            origin,
                            crate::webkit::site_data::SiteReach::EveryContainer,
                        )
                        .await
                        .map_err(|_| "the clear did not finish".to_owned())
                        .and_then(|r| r.map_err(shown_error)),
                    None => Err("the profile isn't open".to_owned()),
                },
                SettingsCall::ResetZoom { host, .. } => services
                    .sites()
                    .reset_zoom(&host)
                    .await
                    .map_err(shown_error),
                SettingsCall::SetExtensionEnabled { id, enabled, .. } => services
                    .extensions()
                    .set_enabled(&id, enabled)
                    .await
                    .map_err(shown_error),
                SettingsCall::ConfigureExtension { id, options, .. } => services
                    .extensions()
                    .configure(&id, options)
                    .await
                    .map_err(shown_error),
                SettingsCall::ReloadExtension { id, .. } => {
                    services.extensions().reload(&id).await.map_err(shown_error)
                }
                SettingsCall::UninstallExtension { id, .. } => services
                    .extensions()
                    .uninstall(&id)
                    .await
                    .map_err(shown_error),
                SettingsCall::InstallUnpackedExtension { path, .. } => services
                    .extensions()
                    .install(&path)
                    .await
                    .map_err(shown_error),
                SettingsCall::SecureDns(_)
                | SettingsCall::ExportBookmarks(_)
                | SettingsCall::ResetAnonymousId
                | SettingsCall::StopWatch
                | SettingsCall::ViewMyData
                | SettingsCall::RevokeApproval(_)
                | SettingsCall::Recheck(_)
                | SettingsCall::RestoreHiddenElements { .. }
                | SettingsCall::ReadUserFilters(_)
                | SettingsCall::SaveUserFilters { .. }
                | SettingsCall::AddExtensionFromLink(..)
                | SettingsCall::ChooseUnpackedExtension(_) => Err("unreachable".to_owned()),
            };
            if let Some(me) = me.upgrade() {
                if result.is_ok() && !stale.is_empty() {
                    me.refresh_settings_values(stale);
                }
                if result.is_ok() {
                    me.signal.emit(HostTopics::EXTENSIONS);
                }
                if result.is_ok() && installs {
                    ardia_telemetry::counts::count("unpacked_extension_installs");
                }
                if result.is_ok() && changes_extensions {
                    me.refresh_toolbar_extensions(Some(&dir));
                }
            }
            let _ = answer.send(result);
        });
        reply
    }

    fn relock_later(&self, profile: ProfileId) {
        let me = self.weak();
        let wait = crate::content_blocker::delay(UNLOCK_FOR);
        self.spawn(async move {
            let _ = wait.await;
            if let Some(me) = me.upgrade() {
                let now = Instant::now();
                let locked = {
                    let mut bridge = me.bridge.lock();
                    let services = &mut bridge.settings_services;
                    let expired = !services.unlocked(&profile, now);
                    if expired {
                        services.unlocked.remove(&profile);
                    }
                    expired
                };
                if locked {
                    me.signal.emit(HostTopics::SYNC);
                }
            }
        });
    }

    fn export_bookmarks_for_settings(&self, profile: &ProfileId) -> CallReply {
        let html = self
            .store
            .snapshot()
            .bookmarks_of(profile)
            .map(|tree| crate::bookmark_actions::bookmarks_html(tree));
        let Some(html) = html else {
            return answered(json!({}));
        };
        let chosen = self.choose_path(crate::path_picker::PathRequest::save(
            crate::bookmark_actions::EXPORT_FILE_NAME,
        ));
        let (answer, reply) = oneshot::channel();
        self.spawn(async move {
            let result = match chosen.await {
                Ok(Ok(Some(path))) => write_picked(path, html)
                    .await
                    .map(|path| json!({ "path": path.to_string_lossy() })),
                Ok(Err(problem)) => Err(problem),
                Ok(Ok(None)) | Err(_) => Ok(json!({})),
            };
            let _ = answer.send(result);
        });
        reply
    }
}

pub const LOCAL_KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1000;

pub fn local_copy_folder(data_dir: &std::path::Path, isolated: bool) -> std::path::PathBuf {
    if isolated {
        return data_dir.join("Downloads");
    }
    std::env::var_os("HOME")
        .map(|home| std::path::PathBuf::from(home).join("Downloads"))
        .unwrap_or_else(|| data_dir.join("Downloads"))
}

pub fn local_copy_path(folder: &std::path::Path, day: &str) -> std::path::PathBuf {
    let base = format!("Ardia data {day}");
    let mut path = folder.join(format!("{base}.jsonl"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{base} {n}.jsonl"));
        n += 1;
    }
    path
}

pub fn export_local_copy(
    data_dir: &std::path::Path,
    folder: &std::path::Path,
    now: i64,
    reveal: bool,
) -> Result<Value, String> {
    let local = data_dir.join("Telemetry").join("local");
    let (data, lines) = crate::report_local::collect(&local, now - LOCAL_KEEP_MS);
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let path = local_copy_path(folder, &crate::report_local::utc_day(now));
    std::fs::write(&path, &data).map_err(|e| e.to_string())?;
    let bytes = data.len();
    if reveal {
        crate::native_ui::reveal_path(&path.to_string_lossy());
    }
    Ok(json!({ "lines": lines, "bytes": bytes, "path": path.to_string_lossy() }))
}

pub const LOCAL_COPY_EXPORTED_EVENT: &str = "local_copy_exported";

pub fn local_copy_exported_properties(
    exported: &Result<Value, String>,
) -> serde_json::Map<String, Value> {
    let field = |key: &str| {
        exported
            .as_ref()
            .ok()
            .and_then(|value| value.get(key))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    serde_json::Map::from_iter([
        ("ok".to_owned(), json!(exported.is_ok())),
        ("lines".to_owned(), json!(field("lines"))),
        ("bytes".to_owned(), json!(field("bytes"))),
    ])
}

pub fn reset_install_id(data_dir: &std::path::Path) -> Result<Value, String> {
    if let Some(id) = crate::telemetry::replace_install_id(data_dir) {
        return Ok(json!({ "installId": id }));
    }
    use ardia_state::persistence::DataDir;
    use ardia_state::persistence::documents::{DocRead, read_versioned, write_versioned};
    let dir = DataDir::new(data_dir);
    let doc = match read_versioned(
        &dir,
        crate::sharing_doc::DOC,
        "version",
        crate::sharing_doc::VERSION,
    ) {
        DocRead::Usable { doc, .. } => doc.into_iter().collect(),
        _ => serde_json::Map::new(),
    };
    let id = uuid::Uuid::new_v4().to_string();
    let mut saved = ardia_telemetry::choice::Saved::from_doc(doc);
    let session = ardia_telemetry::ids::uuidv7();
    saved.apply(ardia_telemetry::choice::new_identity(&saved, &id, &session));
    write_versioned(
        &dir,
        crate::sharing_doc::DOC,
        "version",
        crate::sharing_doc::VERSION,
        Value::Object(saved.doc().clone()),
    )
    .map_err(|e| e.to_string())?;
    let local = data_dir.join("Telemetry").join("local");
    if local.exists() {
        let _ = std::fs::remove_dir_all(&local);
    }
    Ok(json!({ "installId": id }))
}

fn choose_from(
    me: &std::sync::Weak<AppCoordinator>,
    request: PathRequest,
) -> oneshot::Receiver<crate::path_picker::Picked> {
    match me.upgrade() {
        Some(me) => me.choose_path(request),
        None => {
            let (answer, reply) = oneshot::channel();
            let _ = answer.send(Ok(None));
            reply
        }
    }
}

async fn chosen_csv(
    chosen: oneshot::Receiver<crate::path_picker::Picked>,
) -> Result<Option<std::path::PathBuf>, String> {
    chosen
        .await
        .unwrap_or_else(|_| Err("the file picker closed without an answer".to_owned()))
}

async fn import_passwords_csv<E: ardia_engine::BrowserEngine + ?Sized>(
    services: ardia_engine::Services<'_, E>,
    chosen: oneshot::Receiver<crate::path_picker::Picked>,
) -> Result<Value, String> {
    let Some(path) = chosen_csv(chosen).await? else {
        return Ok(json!({ "cancelled": true }));
    };
    let (credentials, left_out) = read_picked(path, crate::import_readers::csv::passwords).await?;
    let total = credentials.len() + left_out;
    let mut saved = 0usize;
    for credential in credentials {
        let origin = origin_of_login(&credential.url);
        if origin.is_empty() || credential.password.is_empty() {
            continue;
        }
        if services
            .passwords()
            .add(&origin, &credential.username, credential.password.clone())
            .await
            .is_ok()
        {
            saved += 1;
        }
    }
    Ok(json!({ "saved": saved, "skipped": total - saved }))
}

async fn export_passwords_csv<E: ardia_engine::BrowserEngine + ?Sized>(
    services: ardia_engine::Services<'_, E>,
    chosen: oneshot::Receiver<crate::path_picker::Picked>,
) -> Result<Value, String> {
    let consent = crate::counted::token();
    let Some(path) = chosen_csv(chosen).await? else {
        return Ok(json!({ "status": "cancelled" }));
    };
    let path = path.to_string_lossy().into_owned();
    let reply = services.passwords().export(&path).await.map_err(|e| {
        ardia_telemetry::counts::add_for(consent.as_ref(), "password_export_failures", 1);
        e.to_string()
    })?;
    let mut answer = reply.expose().clone();
    match answer.get("status").and_then(Value::as_str) {
        Some("succeeded") => {
            ardia_telemetry::counts::add_for(consent.as_ref(), "password_exports", 1)
        }
        Some("writeFailed") => {
            ardia_telemetry::counts::add_for(consent.as_ref(), "password_export_failures", 1)
        }
        _ => {}
    }
    if answer.get("path").is_none() {
        answer["path"] = Value::from(path);
    }
    Ok(answer)
}

fn note_password_list_shown(value: &Value, took: std::time::Duration) {
    let logins = value
        .as_array()
        .or_else(|| value.get("passwords").and_then(Value::as_array))
        .map_or(0, Vec::len);
    ardia_telemetry::counts::count("password_list_shows");
    if logins >= 1000 {
        ardia_telemetry::counts::count("password_list_large_shows");
    }
    if took.as_millis() >= 1000 {
        ardia_telemetry::counts::count("password_list_slow_shows");
    }
}

pub(crate) fn enabled_extension_ids(listed: &Value) -> Vec<String> {
    listed
        .get("extensions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| row.get("enabled").and_then(Value::as_bool) == Some(true))
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn with_api_permissions(mut listed: Value, grants: &Value) -> Value {
    let apis: HashMap<&str, &Value> = grants
        .get("grants")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|grant| {
            let id = grant.get("id").and_then(Value::as_str)?;
            let apis = grant.get("apis").filter(|apis| apis.is_array())?;
            Some((id, apis))
        })
        .collect();
    let rows = listed
        .get_mut("extensions")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut);
    for row in rows {
        let found = row
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| apis.get(id));
        if let Some(found) = found {
            row.insert("apis".to_owned(), (*found).clone());
        }
    }
    listed
}

pub(crate) fn grants_differ(listed: &Value, grants: &Value) -> bool {
    let Some(id) = grants.get("id").and_then(Value::as_str) else {
        return false;
    };
    let Some(apis) = grants.get("apis").filter(|apis| apis.is_array()) else {
        return false;
    };
    listed
        .get("extensions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(id))
        .is_some_and(|row| {
            row.get("enabled").and_then(Value::as_bool) == Some(true)
                && row.get("apis") != Some(apis)
        })
}

pub(crate) fn shaped_reply(query: &SettingsQuery, value: serde_json::Value) -> serde_json::Value {
    match query {
        SettingsQuery::Site(..) => match value.get("settings") {
            Some(settings) if settings.is_object() => settings.clone(),
            _ if value
                .as_object()
                .is_some_and(|fields| fields.contains_key("settings")) =>
            {
                serde_json::Value::Object(Default::default())
            }
            _ => value,
        },
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_enabled_extensions_are_asked_for_their_grants() {
        let listed = json!({"extensions": [
            {"id": "icloud", "enabled": true},
            {"id": "paused", "enabled": false},
            {"id": "", "enabled": true},
            {"name": "no id", "enabled": true}
        ]});
        assert_eq!(super::enabled_extension_ids(&listed), vec!["icloud"]);
        assert!(super::enabled_extension_ids(&json!({})).is_empty());
    }

    #[test]
    fn only_a_grant_change_the_list_hasnt_seen_needs_a_refetch() {
        let listed = json!({"extensions": [
            {"id": "icloud", "enabled": true, "apis": ["privacy", "storage"]},
            {"id": "bitwarden", "enabled": true, "apis": ["storage"]},
            {"id": "older", "enabled": true},
            {"id": "paused", "enabled": false}
        ]});
        let grants = |id: &str, apis: Value| json!({"id": id, "apis": apis});
        assert!(!super::grants_differ(
            &listed,
            &grants("icloud", json!(["privacy", "storage"]))
        ));
        assert!(super::grants_differ(
            &listed,
            &grants("bitwarden", json!(["privacy", "storage"]))
        ));
        assert!(super::grants_differ(
            &listed,
            &grants("older", json!(["privacy"]))
        ));
        assert!(!super::grants_differ(
            &listed,
            &grants("paused", json!(["privacy"]))
        ));
        assert!(!super::grants_differ(
            &listed,
            &grants("loading", json!(["privacy"]))
        ));
        assert!(!super::grants_differ(&listed, &json!({"id": "bitwarden"})));
        assert!(!super::grants_differ(
            &listed,
            &json!({"apis": ["privacy"]})
        ));
    }

    #[test]
    fn active_api_permissions_join_the_extension_rows_by_id() {
        let listed = json!({"extensions": [
            {"id": "icloud", "name": "iCloud Passwords", "enabled": true,
                "permissions": ["Ändern Ihrer datenschutzbezogenen Einstellungen"]},
            {"id": "reader", "name": "Reader", "enabled": true},
            {"id": "paused", "name": "Paused", "enabled": false},
            "not a row"
        ]});
        let grants = json!({"grants": [
            {"id": "icloud", "apis": ["nativeMessaging", "privacy"], "hosts": []},
            {"id": "reader", "apis": "not a list"},
            {"apis": ["privacy"]}
        ]});
        let merged = super::with_api_permissions(listed, &grants);
        assert_eq!(
            merged["extensions"][0]["apis"],
            json!(["nativeMessaging", "privacy"])
        );
        assert_eq!(
            merged["extensions"][0]["permissions"],
            json!(["Ändern Ihrer datenschutzbezogenen Einstellungen"])
        );
        assert!(merged["extensions"][1].get("apis").is_none());
        assert!(merged["extensions"][2].get("apis").is_none());
        assert_eq!(merged["extensions"][3], json!("not a row"));
    }

    #[test]
    fn an_engine_refusal_reaches_settings_as_its_own_words() {
        let refused = ardia_engine::services::parse_service_reply(
            "ac_extensions_configure",
            Some(r#"{"error":"This extension doesn't ask for that site"}"#),
        )
        .expect_err("a refusal");
        assert_eq!(
            super::shown_error(refused),
            "This extension doesn't ask for that site"
        );
        assert_eq!(
            super::shown_error(ardia_engine::EngineError::Cancelled),
            "the request was cancelled before the engine answered"
        );
    }

    #[test]
    fn site_replies_lose_their_settings_envelope() {
        let site = SettingsQuery::Site(
            ardia_state::ProfileId::from("p"),
            "https://a.example".into(),
        );
        let wrapped = serde_json::json!({ "settings": { "location": { "value": "ask", "isDefault": true } } });
        assert_eq!(
            super::shaped_reply(&site, wrapped),
            serde_json::json!({ "location": { "value": "ask", "isDefault": true } })
        );
        assert_eq!(
            super::shaped_reply(&site, serde_json::json!({ "settings": null })),
            serde_json::json!({})
        );
        let origins = SettingsQuery::SiteOrigins(ardia_state::ProfileId::from("p"));
        let listed = serde_json::json!({ "origins": ["https://a.example"] });
        assert_eq!(super::shaped_reply(&origins, listed.clone()), listed);
    }

    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_password_file_on_a_slow_drive_never_holds_the_main_thread() {
        use futures::FutureExt;
        let engine = ardia_engine::MockBrowserEngine::started();
        engine.set_service_handler("ac_passwords_add", |_, _| Ok(json!({ "ok": true })));
        let mut file = crate::path_picker::slow_file_tests::SlowFile::holding(
            "url,username,password\nhttps://a.example/,alex,pw\n",
        );
        let (answer, chosen) = oneshot::channel();
        answer.send(Ok(Some(file.path()))).unwrap();
        let services = ardia_engine::Services::new(&engine, "/mock/Default");
        let mut import = std::pin::pin!(import_passwords_csv(services, chosen));
        assert_eq!(import.as_mut().now_or_never(), None);
        file.answer();
        assert_eq!(
            futures::executor::block_on(import),
            Ok(json!({ "saved": 1, "skipped": 0 }))
        );
    }

    #[test]
    fn a_password_import_counts_the_rows_it_left_out() {
        let engine = ardia_engine::MockBrowserEngine::started();
        engine.set_service_handler("ac_passwords_add", |_, _| Ok(json!({ "ok": true })));
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("logins.csv");
        std::fs::write(
            &file,
            "url,username,password\nhttps://a.example/,alex,pw\nhttps://b.example/,alex,\n,alex,pw\n,,\n",
        )
        .expect("write");
        let (answer, chosen) = oneshot::channel();
        answer.send(Ok(Some(file))).unwrap();
        let services = ardia_engine::Services::new(&engine, "/mock/Default");
        assert_eq!(
            futures::executor::block_on(import_passwords_csv(services, chosen)),
            Ok(json!({ "saved": 1, "skipped": 2 }))
        );
    }

    #[test]
    fn logins_reduce_to_their_origin_like_the_old_import() {
        assert_eq!(origin_of_login("github.com/login"), "https://github.com");
        assert_eq!(
            origin_of_login("http://a.dev:8080/x?y"),
            "http://a.dev:8080"
        );
        assert_eq!(origin_of_login("//cdn.site"), "https://cdn.site");
        assert_eq!(origin_of_login("   "), "");
    }

    #[test]
    fn unlocking_lasts_five_minutes() {
        let mut services = SettingsServices::default();
        let profile = ProfileId::from("p".to_owned());
        let at = Instant::now();
        services.unlocked.insert(profile.clone(), at);
        assert!(services.unlocked(&profile, at + Duration::from_secs(60)));
        assert!(!services.unlocked(&profile, at + UNLOCK_FOR));
    }

    #[test]
    fn resetting_the_id_keeps_the_choice_and_drops_the_local_copy() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(
            dir.path().join(crate::sharing_doc::DOC),
            r#"{"version":2,"sharing":true,"installId":"old","epoch":"old","crashCursor":1,"crashesSince":1,"futureField":7}"#,
        )
        .expect("write");
        let before = ardia_state::store::now_ms();
        let local = dir.path().join("Telemetry").join("local");
        std::fs::create_dir_all(&local).expect("local");
        std::fs::write(local.join("app-2026-11-26.jsonl"), b"{}\n").expect("line");
        let reply = reset_install_id(dir.path()).expect("reset");
        let id = crate::sharing_doc::install_id(dir.path()).expect("an id");
        assert_ne!(id, "old");
        assert_eq!(reply["installId"], id);
        assert!(!local.exists());
        let doc: Value = serde_json::from_slice(
            &std::fs::read(dir.path().join(crate::sharing_doc::DOC)).expect("doc"),
        )
        .expect("json");
        assert_eq!(doc["sharing"], true);
        assert_eq!(doc["version"], 2);
        assert_eq!(doc["futureField"], 7);
        assert_ne!(
            doc["epoch"], "old",
            "nothing queued before the reset is sent"
        );
        for field in ["crashCursor", "crashesSince"] {
            assert!(doc[field].as_i64() >= Some(before), "{field}");
        }
    }

    #[test]
    fn local_copies_never_overwrite_an_earlier_one() {
        let dir = tempfile::tempdir().expect("dir");
        let first = local_copy_path(dir.path(), "2026-11-26");
        assert!(first.ends_with("Ardia data 2026-11-26.jsonl"));
        std::fs::write(&first, b"").expect("write");
        assert!(
            local_copy_path(dir.path(), "2026-11-26").ends_with("Ardia data 2026-11-26 2.jsonl")
        );
        let data = tempfile::tempdir().expect("data");
        let exported =
            export_local_copy(data.path(), dir.path(), 1_790_326_800_000, false).expect("export");
        assert_eq!(exported["lines"], 0);
    }

    #[test]
    fn an_export_reports_whether_it_worked_and_its_size_in_lines_and_bytes() {
        let data = tempfile::tempdir().expect("data");
        let local = data.path().join("Telemetry").join("local");
        std::fs::create_dir_all(&local).expect("local");
        let now = 1_790_326_800_000;
        let day = crate::report_local::utc_day(now);
        std::fs::write(
            local.join(format!("{day}.jsonl")),
            format!("{{\"at\":{now},\"event\":\"app_launched\"}}\n"),
        )
        .expect("line");
        let folder = tempfile::tempdir().expect("folder");
        let exported = export_local_copy(data.path(), folder.path(), now, false);
        let props = local_copy_exported_properties(&exported);
        assert_eq!(props["ok"], json!(true));
        assert_eq!(props["lines"], json!(1));
        assert!(props["bytes"].as_u64().unwrap_or(0) > 0);
        let failed = local_copy_exported_properties(&Err("disk full".into()));
        assert_eq!(failed["ok"], json!(false));
        assert_eq!(failed["lines"], json!(0));
        assert_eq!(failed["bytes"], json!(0));
        let mut keys: Vec<String> = props.keys().cloned().collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ardia_telemetry::schema::old_events()[LOCAL_COPY_EXPORTED_EVENT].fields
        );
    }

    #[test]
    fn a_site_changed_outside_settings_shows_its_new_value_in_settings() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        const ORIGIN: &str = "https://maps.example";
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = crate::tab_lifecycle::tests::World::new(1);
        let app = &world.app;
        let camera = std::sync::Arc::new(parking_lot::Mutex::new("ask".to_owned()));
        let reads = std::sync::Arc::new(AtomicUsize::new(0));
        let (saved, asked) = (camera.clone(), reads.clone());
        world
            .engine
            .set_service_handler("ac_site_settings_get", move |_, _| {
                asked.fetch_add(1, Ordering::SeqCst);
                Ok(json!({ "settings": { "camera": { "value": *saved.lock() } } }))
            });
        let saved = camera.clone();
        world
            .engine
            .set_service_handler("ac_site_settings_set", move |_, args| {
                *saved.lock() = args["value"].as_str().unwrap_or_default().to_owned();
                Ok(json!({ "ok": true }))
            });
        let state = app.store().snapshot();
        let profile = state.windows[&state.window_order[0]].profile_id.clone();
        let dir = app.service_profile_dir(&profile).expect("a profile folder");
        let query = SettingsQuery::Site(profile.clone(), ORIGIN.into());
        let write = |value: &str| {
            let engine: &dyn ardia_engine::BrowserEngine = world.engine.as_ref();
            let services = ardia_engine::Services::new(engine, &dir);
            let reply = app.write_site_setting(services, ORIGIN, Some(("camera", value)));
            app.spawn(async move {
                reply.await.expect("the setting is saved");
            });
            world.pump();
        };
        let shown = || app.cached_settings_value(&query);

        write("allow");
        assert_eq!(reads.load(Ordering::SeqCst), 0, "Settings never asked");
        app.settings_value_of(&query);
        world.pump();
        assert_eq!(shown(), Some(json!({ "camera": { "value": "allow" } })));

        write("block");
        assert_eq!(shown(), Some(json!({ "camera": { "value": "block" } })));

        let late = SettingsQuery::Site(profile, "https://late.example".into());
        world.engine.gate().hold_services(&["ac_site_settings_get"]);
        app.settings_value_of(&late);
        world.pump();
        write("allow");
        assert_eq!(app.cached_settings_value(&late), None);
        assert_ne!(world.engine.gate().release_all(), 0);
        app.poll_parked();
        world.pump();
        assert_eq!(
            app.cached_settings_value(&late),
            Some(json!({ "camera": { "value": "allow" } })),
            "an answer from before the change doesn't stay"
        );

        *camera.lock() = "ask".to_owned();
        drop(app.run_settings_call(SettingsCall::Recheck(vec![query.clone()])));
        assert_eq!(
            shown(),
            Some(json!({ "camera": { "value": "allow" } })),
            "the page keeps its value until the engine answers"
        );
    }

    #[test]
    fn only_the_newest_read_of_a_setting_counts_in_every_order_of_answers() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = crate::tab_lifecycle::tests::World::new(1);
        let app = &world.app;
        let gate = world.engine.gate();
        let camera = std::sync::Arc::new(parking_lot::Mutex::new(0));
        let saved = camera.clone();
        world
            .engine
            .set_service_handler("ac_site_settings_get", move |_, _| {
                Ok(json!({ "settings": { "camera": { "value": *saved.lock() } } }))
            });
        let state = app.store().snapshot();
        let profile = state.windows[&state.window_order[0]].profile_id.clone();
        gate.hold_services(&["ac_site_settings_get"]);
        let newest = Some(json!({ "camera": { "value": 2 } }));
        let orders = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for order in orders {
            for failing in 0..8 {
                let case = format!("answers {order:?}, failing {failing:03b}");
                let origin = format!("https://{order:?}-{failing}.example");
                let query = SettingsQuery::Site(profile.clone(), origin);
                let ids = [0, 1, 2].map(|read| {
                    *camera.lock() = read;
                    if read == 0 {
                        app.settings_value_of(&query);
                    } else {
                        drop(app.run_settings_call(SettingsCall::Recheck(vec![query.clone()])));
                    }
                    world.pump();
                    let held = gate.held();
                    assert_eq!(held.len(), read + 1, "{case}");
                    held[read].id
                });
                let mut expected = None;
                for read in order {
                    if failing & (1 << read) != 0 {
                        assert!(gate.cancel(ids[read]));
                    } else {
                        assert!(gate.release(ids[read]));
                        if read == 2 {
                            expected = newest.clone();
                        }
                    }
                    app.poll_parked();
                    world.pump();
                    assert_eq!(app.cached_settings_value(&query), expected, "{case}");
                }
                app.settings_value_of(&query);
                world.pump();
                let asks_again = usize::from(expected.is_none());
                assert_eq!(gate.release_all(), asks_again, "{case}");
                app.poll_parked();
                world.pump();
                assert_eq!(app.cached_settings_value(&query), newest, "{case}");
            }
        }
    }

    #[test]
    fn rechecking_a_page_reads_what_the_engine_changed_by_itself() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = crate::tab_lifecycle::tests::World::new(1);
        let app = &world.app;
        let zoom = std::sync::Arc::new(parking_lot::Mutex::new(1.0));
        let level = zoom.clone();
        world
            .engine
            .set_service_handler("ac_zoom_list", move |_, _| {
                let level = *level.lock();
                if level == 0.0 {
                    return Err(ardia_engine::EngineError::Cancelled);
                }
                Ok(json!({ "a.example": level }))
            });
        let state = app.store().snapshot();
        let profile = state.windows[&state.window_order[0]].profile_id.clone();
        let query = SettingsQuery::Zooms(profile);
        app.settings_value_of(&query);
        world.pump();
        *zoom.lock() = 2.0;
        app.settings_value_of(&query);
        world.pump();
        let shown = || app.cached_settings_value(&query);
        assert_eq!(shown(), Some(json!({ "a.example": 1.0 })));
        let recheck = || {
            drop(app.run_settings_call(SettingsCall::Recheck(vec![query.clone()])));
            world.pump();
        };
        recheck();
        assert_eq!(shown(), Some(json!({ "a.example": 2.0 })));
        *zoom.lock() = 0.0;
        recheck();
        assert_eq!(shown(), Some(json!({ "a.example": 2.0 })), "a failed read");
        *zoom.lock() = 3.0;
        recheck();
        assert_eq!(shown(), Some(json!({ "a.example": 3.0 })), "it asks again");
    }

    #[test]
    fn forgetting_drops_cached_answers() {
        let mut services = SettingsServices::default();
        let query = SettingsQuery::Cards(ProfileId::from("p".to_owned()));
        services.values.insert(query.clone(), json!({"cards": []}));
        services.asked.insert(query.clone());
        services.forget(std::slice::from_ref(&query));
        assert!(!services.values.contains_key(&query));
        assert!(!services.asked.contains(&query));
    }
}
