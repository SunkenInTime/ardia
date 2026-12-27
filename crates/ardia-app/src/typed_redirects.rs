use std::collections::HashMap;

use ardia_engine::{EngineEvent, EngineTabId};
use ardia_state::model::Millis;
use ardia_state::omnibox::typed_redirects::{
    INTENT_MS, SETTLE_MS, is_http_url, leaves_the_site, normalized_url, starts_a_typed_watch,
};
use ardia_state::store::now_ms;
use ardia_state::{Action, ProfileId, TabId};
use ardia_telemetry::consent::Consent;

use crate::coordinator::AppCoordinator;

struct Intent {
    url: String,
    profile: ProfileId,
    at: Millis,
    consent: Option<Consent>,
}

#[derive(Clone)]
struct Landing {
    url: String,
    target_url: String,
    profile: ProfileId,
    until: Millis,
}

#[derive(Default)]
pub struct TypedRedirectWatch {
    intents: HashMap<TabId, Intent>,
    landings: HashMap<TabId, Landing>,
}

impl TypedRedirectWatch {
    fn drop_expired(&mut self, now: Millis) {
        self.intents
            .retain(|_, intent| now - intent.at <= INTENT_MS);
        self.landings.retain(|_, landing| now <= landing.until);
    }

    fn forget(&mut self, tab: &TabId) {
        self.intents.remove(tab);
        self.landings.remove(tab);
    }

    pub(crate) fn keep_tabs(&mut self, open: impl Fn(&TabId) -> bool) {
        self.intents.retain(|tab, _| open(tab));
        self.landings.retain(|tab, _| open(tab));
    }

    pub fn len(&self) -> usize {
        self.intents.len() + self.landings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

enum Seen<'a> {
    Committed,
    Title(&'a str),
    Favicon(&'a str),
    Gone,
}

fn seen(event: &EngineEvent) -> Option<(EngineTabId, Seen<'_>)> {
    Some(match event {
        EngineEvent::DocumentCommitted { tab } => (*tab, Seen::Committed),
        EngineEvent::TitleChanged { tab, title } => (*tab, Seen::Title(title)),
        EngineEvent::FaviconChanged {
            tab,
            url: Some(url),
        } => (*tab, Seen::Favicon(url)),
        EngineEvent::TabWillClose { tab } | EngineEvent::TabRemoved { tab, .. } => {
            (*tab, Seen::Gone)
        }
        _ => return None,
    })
}

impl AppCoordinator {
    pub(crate) fn note_typed_intent(&self, tab: &TabId, url: &str) {
        let state = self.store.snapshot();
        let mut bridge = self.bridge.lock();
        let watch = &mut bridge.typed_redirects;
        watch.forget(tab);
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        if !state.settings.command_bar_history
            || listed.is_incognito()
            || !starts_a_typed_watch(url, &state.search_engines(&listed.profile_id))
        {
            return;
        }
        let now = now_ms();
        watch.drop_expired(now);
        watch.intents.insert(
            tab.clone(),
            Intent {
                url: normalized_url(url),
                profile: listed.profile_id.clone(),
                at: now,
                consent: ardia_telemetry::counts::consent_in_scope(),
            },
        );
    }

    pub(crate) fn note_typed_redirect_event(&self, event: &EngineEvent) {
        let Some((engine_tab, seen)) = seen(event) else {
            return;
        };
        let Some(tab) = self.state_tab(engine_tab) else {
            return;
        };
        match seen {
            Seen::Committed => self.typed_commit(engine_tab, &tab),
            Seen::Title(title) => self.typed_landing_seen(&tab, title, None),
            Seen::Favicon(icon) => self.typed_landing_seen(&tab, "", Some(icon)),
            Seen::Gone => self.bridge.lock().typed_redirects.forget(&tab),
        }
    }

    fn typed_commit(&self, engine_tab: EngineTabId, tab: &TabId) {
        let intent = {
            let mut bridge = self.bridge.lock();
            let watch = &mut bridge.typed_redirects;
            watch.landings.remove(tab);
            watch.intents.remove(tab)
        };
        let Some(intent) = intent else {
            return;
        };
        let now = now_ms();
        if now - intent.at > INTENT_MS {
            return;
        }
        let Some(info) = self
            .engine()
            .and_then(|engine| engine.tab_info(engine_tab).ok())
        else {
            return;
        };
        let committed = if info.committed_url.is_empty() {
            info.url
        } else {
            info.committed_url
        };
        if !leaves_the_site(&intent.url, &committed) {
            return;
        }
        let state = self.store.snapshot();
        if !state.settings.command_bar_history || intent.profile.is_incognito() {
            return;
        }
        self.dispatch_quietly(Action::RecordTypedRedirect {
            profile: intent.profile.clone(),
            url: intent.url.clone(),
            target_url: committed.clone(),
            title: String::new(),
            favicon: None,
            counts_visit: true,
        });
        ardia_telemetry::counts::add_for(
            intent.consent.as_ref(),
            "command_bar_typed_redirects_recorded",
            1,
        );
        self.bridge.lock().typed_redirects.landings.insert(
            tab.clone(),
            Landing {
                url: intent.url,
                target_url: committed,
                profile: intent.profile,
                until: now + SETTLE_MS,
            },
        );
    }

    fn typed_landing_seen(&self, tab: &TabId, title: &str, favicon: Option<&str>) {
        let landing = {
            let mut bridge = self.bridge.lock();
            let watch = &mut bridge.typed_redirects;
            watch.drop_expired(now_ms());
            watch.landings.get(tab).cloned()
        };
        let Some(landing) = landing else {
            return;
        };
        let title = if ardia_state::tabs::is_placeholder_title(title, &landing.target_url) {
            ""
        } else {
            title
        };
        if title.is_empty() && favicon.is_none_or(|icon| !is_http_url(icon)) {
            return;
        }
        self.dispatch_quietly(Action::RecordTypedRedirect {
            profile: landing.profile,
            url: landing.url,
            target_url: landing.target_url,
            title: title.to_owned(),
            favicon: favicon.filter(|icon| is_http_url(icon)).map(str::to_owned),
            counts_visit: false,
        });
    }
}
