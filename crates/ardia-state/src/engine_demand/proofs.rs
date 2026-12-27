use super::*;

#[derive(Clone, Copy)]
struct Page {
    content: PageContent,
    awake: bool,
}

impl Page {
    fn any() -> Self {
        let content = match kani::any::<u8>() % 3 {
            0 => PageContent::Native,
            1 => PageContent::Web(PageEngine::Webkit),
            _ => PageContent::Web(PageEngine::Chromium),
        };
        Self {
            content,
            awake: kani::any(),
        }
    }

    fn runs_in_chromium(self, webkit: bool) -> bool {
        self.awake
            && match self.content {
                PageContent::Native => false,
                PageContent::Web(PageEngine::Webkit) => !webkit,
                PageContent::Web(PageEngine::Chromium) => true,
            }
    }
}

fn any_pages() -> [Page; 3] {
    [Page::any(), Page::any(), Page::any()]
}

fn demand(pages: [Page; 3], webkit: bool) -> ProfileEngineDemand {
    let mut demand = ProfileEngineDemand::default();
    for page in pages {
        demand = demand.with(EngineRequirement::of_page(page.content, page.awake, webkit));
    }
    demand
}

#[kani::proof]
#[kani::unwind(4)]
fn a_profile_without_an_awake_chromium_page_never_spawns_chromium() {
    let webkit = kani::any();
    let pages = any_pages();
    for page in pages {
        kani::assume(!page.runs_in_chromium(webkit));
    }
    let demand = demand(pages, webkit);
    assert!(!demand.needs_chromium_at_boot());
    assert!(demand.transition(kani::any()) != DemandTransition::SpawnChromium);
}

#[kani::proof]
#[kani::unwind(4)]
fn an_awake_chromium_page_spawns_chromium_at_once_and_holds_it() {
    let webkit = kani::any();
    let pages = any_pages();
    let at: usize = kani::any();
    kani::assume(at < pages.len());
    kani::assume(pages[at].runs_in_chromium(webkit));
    let demand = demand(pages, webkit);
    assert!(demand.needs_chromium_at_boot());
    assert!(demand.transition(false) == DemandTransition::SpawnChromium);
    assert!(demand.transition(true) == DemandTransition::KeepIdle);
}

#[kani::proof]
#[kani::unwind(4)]
fn closing_or_sleeping_every_chromium_page_makes_the_engine_evictable() {
    let webkit = kani::any();
    let mut pages = any_pages();
    for page in &mut pages {
        if page.runs_in_chromium(webkit) {
            if kani::any() {
                page.awake = false;
            } else {
                page.content = PageContent::Native;
            }
        }
    }
    let demand = demand(pages, webkit);
    assert!(demand.transition(true) == DemandTransition::EligibleForEviction);
    assert!(demand.transition(false) == DemandTransition::KeepIdle);
}
