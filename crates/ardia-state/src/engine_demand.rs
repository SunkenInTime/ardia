use std::sync::Arc;

use crate::downloads::profile_folder_of;
use crate::engines::{engine_for_url, needs_chromium, page_engine_of};
use crate::ids::ProfileId;
use crate::model::{PageEngine, PageKind};
use crate::new_tab_home::NewTabHome;
use crate::omnibox::url::{AppRoute, app_url_route};
use crate::platform::PlatformCapabilities;
use crate::settings::Settings;
use crate::state::BrowserState;
use crate::tabs::{Tab, is_blank_address};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EngineRequirement {
    #[default]
    None,
    WebKit,
    Chromium,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageContent {
    Native,
    Web(PageEngine),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabView {
    pub shown: bool,
    pub native_pdf: bool,
    pub committed: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DemandTransition {
    SpawnChromium,
    KeepIdle,
    EligibleForEviction,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfileEngineDemand {
    webkit: bool,
    chromium: bool,
}

pub fn shell_draws(url: &str) -> bool {
    is_blank_address(url)
        || matches!(
            app_url_route(url),
            Some(AppRoute::NewTab | AppRoute::Page(_) | AppRoute::Settings(None))
        )
}

const fn pdf_needs_no_engine(
    view: TabView,
    at_request: bool,
    moving: bool,
    request: Option<u64>,
) -> bool {
    let arrived = match (view.committed, request) {
        (Some(committed), Some(request)) => committed == request,
        _ => false,
    };
    view.native_pdf && !moving && (at_request || arrived)
}

fn content_of(state: &BrowserState, tab: &Tab, view: TabView) -> PageContent {
    if tab.live.new_tab_home == Some(NewTabHome::WaitingForExtension) {
        return PageContent::Web(PageEngine::Chromium);
    }
    let pending = tab.live.navigation.as_deref();
    let asked = tab.page.navigation().or(pending).unwrap_or(&tab.url);
    let drawn = |url: &str| shell_draws(url) && !(is_blank_address(url) && tab.live.opened_by_page);
    if drawn(asked) && drawn(&tab.url) {
        return PageContent::Native;
    }
    let moving = tab.live.loading || pending.is_some_and(|next| next != tab.url);
    if !needs_chromium(&tab.url)
        && pdf_needs_no_engine(view, asked == tab.url, moving, tab.page.navigation_seq())
    {
        return PageContent::Native;
    }
    if [asked, tab.url.as_str()]
        .into_iter()
        .any(|url| needs_chromium(url) && !drawn(url))
    {
        return PageContent::Web(PageEngine::Chromium);
    }
    if drawn(asked) {
        let mut committed = tab.clone();
        committed.page.nav = None;
        return PageContent::Web(page_engine_of(state, &committed));
    }
    PageContent::Web(page_engine_of(state, tab))
}

fn is_awake(tab: &Tab, shown: bool) -> bool {
    match tab.page.kind {
        PageKind::Loaded | PageKind::Adopted => true,
        PageKind::Idle => shown || tab.live.navigation.is_some(),
        PageKind::Asleep | PageKind::Frozen { .. } => false,
    }
}

impl EngineRequirement {
    pub const fn of_page(content: PageContent, awake: bool, webkit_available: bool) -> Self {
        if !awake {
            return Self::None;
        }
        match content {
            PageContent::Native => Self::None,
            PageContent::Web(PageEngine::Webkit) if webkit_available => Self::WebKit,
            PageContent::Web(PageEngine::Webkit | PageEngine::Chromium) => Self::Chromium,
        }
    }

    pub fn of_tab(
        state: &BrowserState,
        os: PlatformCapabilities,
        tab: &Tab,
        view: TabView,
    ) -> Self {
        Self::of_page(
            content_of(state, tab, view),
            is_awake(tab, view.shown),
            os.webkit_engine_option(),
        )
    }

    pub fn of_surface(
        settings: &Settings,
        os: PlatformCapabilities,
        url: &str,
        native_section: impl Fn(&str) -> bool,
    ) -> Self {
        let in_settings = matches!(
            app_url_route(url),
            Some(AppRoute::Settings(Some(section))) if native_section(&section)
        );
        let content = if in_settings || shell_draws(url) {
            PageContent::Native
        } else if needs_chromium(url) {
            PageContent::Web(PageEngine::Chromium)
        } else {
            PageContent::Web(engine_for_url(settings, url))
        };
        Self::of_page(content, true, os.webkit_engine_option())
    }
}

impl ProfileEngineDemand {
    pub const fn with(self, requirement: EngineRequirement) -> Self {
        match requirement {
            EngineRequirement::None => self,
            EngineRequirement::WebKit => Self {
                webkit: true,
                ..self
            },
            EngineRequirement::Chromium => Self {
                chromium: true,
                ..self
            },
        }
    }

    pub fn of_tabs<'a>(
        state: &BrowserState,
        os: PlatformCapabilities,
        tabs: impl IntoIterator<Item = &'a Arc<Tab>>,
        view: impl Fn(&Tab) -> TabView,
    ) -> Self {
        tabs.into_iter().fold(Self::default(), |demand, tab| {
            demand.with(EngineRequirement::of_tab(state, os, tab, view(tab)))
        })
    }

    pub fn of_profile(
        state: &BrowserState,
        os: PlatformCapabilities,
        profile: &ProfileId,
        view: impl Fn(&Tab) -> TabView,
    ) -> Self {
        let folder =
            |id: &ProfileId| profile_folder_of(&state.engine_profile(&id.suggestion_source()));
        let wanted = folder(profile);
        let tabs = state
            .tabs
            .values()
            .filter(|tab| folder(&tab.profile_id) == wanted);
        Self::of_tabs(state, os, tabs, view)
    }

    pub const fn needs_webkit(self) -> bool {
        self.webkit
    }

    pub const fn needs_chromium_at_boot(self) -> bool {
        self.chromium
    }

    pub const fn transition(self, chromium_running: bool) -> DemandTransition {
        match (self.chromium, chromium_running) {
            (true, false) => DemandTransition::SpawnChromium,
            (false, true) => DemandTransition::EligibleForEviction,
            (true, true) | (false, false) => DemandTransition::KeepIdle,
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(kani)]
mod proofs;
