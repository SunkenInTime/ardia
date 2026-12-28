use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use ardia_state::ProfileId;

use super::InstalledApp;
use crate::coordinator::AppCoordinator;

const ASK_AGAIN_AFTER: Duration = Duration::from_secs(2);
const REMEMBERED: usize = 64;

type Page = (ProfileId, String);

#[derive(Default)]
pub(crate) struct LinkApps {
    known: HashMap<Page, (Option<InstalledApp>, Instant)>,
    asking: HashSet<Page>,
}

impl LinkApps {
    fn look_up(&mut self, page: &Page, now: Instant) -> (Option<InstalledApp>, bool) {
        let known = self.known.get(page);
        let stale =
            known.is_none_or(|(_, at)| now.saturating_duration_since(*at) >= ASK_AGAIN_AFTER);
        let app = known.and_then(|(app, _)| app.clone());
        (app, stale && self.asking.insert(page.clone()))
    }

    fn learn(&mut self, page: Page, app: Option<InstalledApp>, now: Instant) -> bool {
        self.asking.remove(&page);
        if self.known.len() >= REMEMBERED && !self.known.contains_key(&page) {
            self.known.clear();
        }
        let before = self.known.insert(page, (app.clone(), now));
        before.and_then(|(before, _)| before) != app
    }
}

impl AppCoordinator {
    pub(super) fn app_known_to_engine(
        &self,
        profile: &ProfileId,
        url: &str,
    ) -> Option<InstalledApp> {
        let page = (profile.clone(), without_query(url)?);
        let (app, ask) = self.bridge.lock().link_apps.look_up(&page, Instant::now());
        if ask {
            self.post(move |me| me.ask_engine_for_app(page));
        }
        app
    }

    pub(super) fn ask_engine_for_app_now(&self, profile: &ProfileId, url: &str) {
        let Some(url) = without_query(url) else {
            return;
        };
        let page = (profile.clone(), url);
        let answer = self
            .request_app_for(&page)
            .and_then(|mut reply| reply.try_take())
            .and_then(Result::ok);
        if let Some(answer) = answer {
            self.learn_app(page, app_in(&answer));
        }
    }

    fn ask_engine_for_app(&self, page: Page) {
        let Some(reply) = self.request_app_for(&page) else {
            return self.learn_app(page, None);
        };
        let me = self.weak();
        self.spawn(async move {
            let app = reply.await.ok().and_then(|answer| app_in(&answer));
            if let Some(me) = me.upgrade() {
                me.learn_app(page, app);
            }
        });
    }

    fn request_app_for(
        &self,
        (profile, url): &Page,
    ) -> Option<ardia_engine::Reply<serde_json::Value>> {
        let dir = self.service_profile_dir(profile)?;
        let engine = self.engine()?;
        Some(
            ardia_engine::Services::new(engine.as_ref(), &dir)
                .web_apps()
                .for_link(url),
        )
    }

    fn learn_app(&self, page: Page, app: Option<InstalledApp>) {
        let changed = self
            .bridge
            .lock()
            .link_apps
            .learn(page, app, Instant::now());
        if changed {
            self.tell_installed_apps_changed();
        }
    }
}

fn without_query(url: &str) -> Option<String> {
    let mut parsed = url::Url::parse(url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    Some(parsed.into())
}

fn app_in(answer: &serde_json::Value) -> Option<InstalledApp> {
    let app = answer.get("app")?;
    Some(InstalledApp {
        name: app.get("name")?.as_str()?.to_owned(),
        path: None,
        app_id: Some(app.get("id")?.as_str()?.to_owned()),
        profile_folder: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str) -> Page {
        (ProfileId::from("work"), without_query(url).unwrap())
    }

    fn app(id: &str) -> InstalledApp {
        app_in(&serde_json::json!({ "app": { "id": id, "name": "Notes" } })).unwrap()
    }

    #[test]
    fn a_page_is_asked_about_once_and_again_only_after_a_while() {
        let mut apps = LinkApps::default();
        let start = Instant::now();
        let notes = page("https://notes.test/a?b=1#c");
        assert_eq!(notes, page("https://notes.test/a"));
        assert_eq!(apps.look_up(&notes, start), (None, true));
        assert_eq!(apps.look_up(&notes, start), (None, false));
        assert!(apps.learn(notes.clone(), Some(app("one")), start));
        assert_eq!(apps.look_up(&notes, start), (Some(app("one")), false));
        let later = start + ASK_AGAIN_AFTER;
        assert_eq!(apps.look_up(&notes, later), (Some(app("one")), true));
        assert!(!apps.learn(notes.clone(), Some(app("one")), later));
        assert!(apps.learn(notes.clone(), None, later));
        assert_eq!(apps.look_up(&notes, later), (None, false));
    }

    #[test]
    fn what_is_remembered_never_grows_past_its_limit() {
        let mut apps = LinkApps::default();
        let now = Instant::now();
        for n in 0..REMEMBERED * 3 {
            apps.learn(page(&format!("https://notes.test/{n}")), None, now);
            assert!(apps.known.len() <= REMEMBERED);
        }
    }

    #[test]
    fn only_web_pages_have_apps_and_no_app_is_no_app() {
        assert_eq!(without_query("file:///C:/notes.html"), None);
        assert_eq!(without_query("chrome://settings"), None);
        assert_eq!(app_in(&serde_json::json!({ "app": null })), None);
        assert_eq!(app_in(&serde_json::json!({})), None);
    }
}
