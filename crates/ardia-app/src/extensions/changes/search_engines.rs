mod reads;

use std::time::Duration;

use ardia_engine::Services;
use ardia_state::downloads::engine_profile_of_folder;
use ardia_state::omnibox::engines::{ExtensionSearchEngine, valid_search_template};
use ardia_state::omnibox::providers::remote_request_allowed;
use ardia_state::settings::SettingsPatch;
use ardia_state::{Action, ProfileId};
use serde_json::{Value, json};

use crate::coordinator::AppCoordinator;
use crate::reconcile::canonical_profile_folder;
use reads::Read;
pub(crate) use reads::Reads;

const AFTER_CHANGE: Duration = Duration::from_millis(400);
const AFTER_LAUNCH: Duration = Duration::from_secs(3);

impl AppCoordinator {
    pub(crate) fn extension_search_engines_changed(&self, profile_filter: Option<&str>) {
        let state = self.store().snapshot();
        let source = profile_filter.map(engine_profile_of_folder);

        for profile in state.profiles.keys() {
            let folder = canonical_profile_folder(&state, profile);

            if source.is_none_or(|source| source == engine_profile_of_folder(&folder)) {
                self.read_search_engines_after(profile, AFTER_CHANGE);
            }
        }
    }

    pub(crate) fn read_search_engines_at_launch(&self, profile: &ProfileId) {
        self.read_search_engines_after(profile, AFTER_LAUNCH);
    }

    fn read_search_engines_after(&self, profile: &ProfileId, delay: Duration) {
        let read = {
            let mut bridge = self.bridge.lock();
            if profile.is_incognito() || bridge.profiles.engine_of(profile).is_none() {
                return;
            }
            let reads = bridge.search_engine_reads.entry(profile.clone());
            reads.or_default().ask()
        };
        self.read_later(profile, read, delay);
    }

    fn read_later(&self, profile: &ProfileId, read: Read, delay: Duration) {
        let target = profile.clone();

        if !self.later_under(
            "ardia-extension-search-engines",
            crate::counted::token(),
            delay,
            move |me| me.read_search_engines(&target, read),
        ) {
            self.read_search_engines(profile, read);
        }
    }

    fn is_latest_read(&self, profile: &ProfileId, read: Read) -> bool {
        let bridge = self.bridge.lock();
        let reads = bridge.search_engine_reads.get(profile);
        reads.is_some_and(|reads| reads.is_latest(read))
    }

    fn read_search_engines(&self, profile: &ProfileId, read: Read) {
        if !self.is_latest_read(profile, read)
            || self.bridge.lock().profiles.engine_of(profile).is_none()
        {
            return;
        }
        let Some(engine) = self.engine() else {
            return;
        };
        let Some(dir) = self.service_profile_dir(profile) else {
            return self.read_again(profile, read);
        };
        let expected_folder = canonical_profile_folder(&self.store().snapshot(), profile);
        let expected_generation = self.bridge.lock().profile_generation(profile);
        let reply = Services::new(engine.as_ref(), &dir).search().engines();
        let me = self.weak();
        let profile = profile.clone();

        self.spawn(async move {
            let listed = reply.await;
            let Some(me) = me.upgrade() else {
                return;
            };
            let state = me.store().snapshot();

            if !me.is_latest_read(&profile, read)
                || !state.profiles.contains_key(&profile)
                || canonical_profile_folder(&state, &profile) != expected_folder
                || me.bridge.lock().profile_generation(&profile) != expected_generation
            {
                return;
            }

            match listed.map(|value| extension_engines(&profile, &value)) {
                Ok(Some(engines)) => return me.save_search_engines(&profile, engines),
                Ok(None) => log::warn!("the search engines of {profile} came back unreadable"),
                Err(problem) => {
                    log::warn!("the search engines of {profile} didn't load: {problem}");
                }
            }
            me.read_again(&profile, read);
        });
    }

    fn read_again(&self, profile: &ProfileId, read: Read) {
        let wait = {
            let mut bridge = self.bridge.lock();
            let reads = bridge.search_engine_reads.get_mut(profile);
            reads.and_then(|reads| reads.failed(read))
        };
        if let Some(wait) = wait {
            self.read_later(profile, read, wait);
        }
    }

    fn save_search_engines(&self, profile: &ProfileId, engines: Vec<ExtensionSearchEngine>) {
        let state = self.store().snapshot();
        let saved = &state.settings.extension_search_engines;
        let replaced = |e: &&ExtensionSearchEngine| {
            e.profile == profile.as_str() || state.profile(&e.profile).is_none()
        };

        if saved.iter().filter(replaced).eq(&engines) {
            return;
        }
        let next: Vec<_> = saved
            .iter()
            .filter(|e| !replaced(e))
            .cloned()
            .chain(engines)
            .collect();

        let _ = self.dispatch_action(Action::UpdateSettings {
            patch: SettingsPatch::new().set("extensionSearchEngines", json!(next)),
            from_sync: false,
        });
    }
}

fn extension_engines(profile: &ProfileId, listed: &Value) -> Option<Vec<ExtensionSearchEngine>> {
    let mut engines: Vec<ExtensionSearchEngine> = Vec::new();

    for listed in listed.get("engines")?.as_array()? {
        let Some(engine) = extension_engine(profile, listed) else {
            continue;
        };

        if !engines
            .iter()
            .any(|e| e.extension_id == engine.extension_id)
        {
            engines.push(engine);
        }
    }

    Some(engines)
}

fn extension_engine(profile: &ProfileId, listed: &Value) -> Option<ExtensionSearchEngine> {
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let extension = listed.get("extension")?;
    let extension_id = text(extension, "id");
    let url = without_placeholders(&text(listed, "url"));

    if extension_id.is_empty()
        || listed["isOmniboxExtension"].as_bool() == Some(true)
        || !valid_search_template(&url)
    {
        return None;
    }
    let extension_name = text(extension, "name");
    let name = Some(text(listed, "name"))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| extension_name.clone());

    Some(ExtensionSearchEngine {
        profile: profile.to_string(),
        extension_id,
        extension_name,
        name,
        keyword: text(listed, "keyword"),
        url,
        suggest_url: Some(without_placeholders(&text(listed, "suggestionsUrl")))
            .filter(|url| valid_search_template(url) && remote_request_allowed(url)),
        is_default: listed["default"].as_bool() == Some(true),
    })
}

fn without_placeholders(url: &str) -> String {
    let mut kept = String::with_capacity(url.len());
    let mut rest = url;

    while let Some(open) = rest.find('{') {
        let (before, tail) = rest.split_at(open);
        kept.push_str(before);
        let inner = &tail[1..];

        match inner.find(['{', '}', '%']) {
            Some(end) if inner[end..].starts_with('}') => rest = &inner[end + 1..],
            _ => {
                kept.push('{');
                rest = inner;
            }
        }
    }
    kept.push_str(rest);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_engines_an_extension_adds_to_the_address_bar_are_kept() {
        let profile = ProfileId::new("work");
        let listed = json!({ "engines": [
            { "name": "Google", "keyword": "google.com", "url": "https://google.com/?q=%s", "default": false },
            { "name": "", "keyword": "find", "url": "https://find.example/?q=%s&{google:RLZ}x=1",
              "suggestionsUrl": "https://find.example/suggest", "default": true, "isOmniboxExtension": false,
              "extension": { "id": "aaa", "name": "Finder" } },
            { "name": "Again", "keyword": "again", "url": "https://again.example/?q=%s",
              "extension": { "id": "aaa", "name": "Finder" } },
            { "name": "Notes", "keyword": "n", "url": "chrome-extension://bbb/?q=%s", "isOmniboxExtension": true,
              "extension": { "id": "bbb", "name": "Notes" } },
            { "name": "Fixed", "keyword": "f", "url": "https://fixed.example/",
              "extension": { "id": "ccc", "name": "Fixed" } }
        ] });

        assert_eq!(
            extension_engines(&profile, &listed),
            Some(vec![ExtensionSearchEngine {
                profile: "work".into(),
                extension_id: "aaa".into(),
                extension_name: "Finder".into(),
                name: "Finder".into(),
                keyword: "find".into(),
                url: "https://find.example/?q=%s&x=1".into(),
                suggest_url: None,
                is_default: true,
            }])
        );
        assert_eq!(extension_engines(&profile, &json!({})), None);
    }

    #[test]
    fn an_extension_can_only_add_a_web_address_that_the_typed_words_cant_change() {
        let profile = ProfileId::new("work");
        let kept = |url: &str, suggest: &str| {
            let listed = json!({ "engines": [{
                "name": "Finder", "keyword": "find", "url": url, "suggestionsUrl": suggest,
                "extension": { "id": "aaa", "name": "Finder" },
            }] });
            let mut engines = extension_engines(&profile, &listed).unwrap();
            engines.pop().map(|engine| engine.suggest_url.is_some())
        };
        let good = "https://find.example/?q=%s";
        assert_eq!(kept(good, good), Some(true));
        assert_eq!(kept("http://find.example/%s", ""), Some(false));
        for bad in [
            "javascript:find('%s')",
            "data:text/html,%s",
            "file:///tmp/%s",
            "chrome-extension://aaa/?q=%s",
            "https://%s/",
            "https://%s.find.example/",
            "https://find.example%s",
            "https://find.example/",
            "%s",
            "",
        ] {
            assert_eq!(kept(bad, good), None, "{bad} as a search address");
            assert_eq!(kept(good, bad), Some(false), "{bad} for suggestions");
        }
    }

    #[test]
    fn typing_only_reaches_a_public_https_address_that_an_extension_named() {
        let profile = ProfileId::new("work");
        let suggests = |origin: &str| {
            let address = format!("{origin}/ac?q=%s");
            let listed = json!({
                "name": "Finder", "keyword": "find", "url": address, "suggestionsUrl": address,
                "extension": { "id": "aaa", "name": "Finder" },
            });
            let engine = extension_engine(&profile, &listed);
            engine
                .expect("it can still be searched")
                .suggest_url
                .is_some()
        };
        for public in ["https://find.example", "https://api.find.example:8443"] {
            assert!(suggests(public), "{public}");
        }
        for private in [
            "http://find.example",
            "https://localhost",
            "https://localhost:8080",
            "https://app.localhost",
            "https://router.local",
            "https://nas.lan",
            "https://wiki.internal",
            "https://hub.home.arpa",
            "https://intranet",
            "https://127.0.0.1",
            "https://127.1",
            "https://2130706433",
            "https://0x7f.0.0.1",
            "https://0.0.0.0",
            "https://10.0.0.1",
            "https://172.16.0.1",
            "https://192.168.1.1",
            "https://169.254.169.254",
            "https://[::1]",
            "https://[::]",
            "https://[fd00::1]",
            "https://[fe80::1]",
            "https://[::ffff:127.0.0.1]",
        ] {
            assert!(!suggests(private), "{private}");
        }
    }

    #[test]
    fn a_profile_that_cant_be_looked_up_for_a_moment_is_read_again() {
        let world = crate::tab_lifecycle::tests::World::new(1);
        let (app, engine) = (&world.app, &world.engine);
        let profile = ProfileId::default_profile();
        engine.set_service_handler("ac_search_engines_list", |_, _| {
            Ok(json!({ "engines": [{
                "name": "Finder", "keyword": "find", "url": "https://find.example/?q=%s",
                "extension": { "id": "aaa", "name": "Finder" },
            }] }))
        });
        let id = app.engine_profile(&profile).expect("the profile is loaded");
        let read = {
            let mut bridge = app.bridge.lock();
            let reads = bridge.search_engine_reads.entry(profile.clone());
            reads.or_default().ask()
        };
        engine.fail_profile_info(id, Some(ardia_engine::EngineError::failed("not now")));
        app.read_search_engines(&profile, read);
        engine.fail_profile_info(id, None);
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while app
            .store()
            .snapshot()
            .search_engines(&profile)
            .iter()
            .all(|e| e.extension.is_none())
        {
            assert!(std::time::Instant::now() < until, "it was never read again");
            app.poll_parked();
            world.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn only_closed_placeholders_are_removed() {
        assert_eq!(without_placeholders("a{b}c{%s}d{e"), "ac{%s}d{e");
        assert_eq!(without_placeholders("{a{b}%s"), "{a%s");
    }
}
