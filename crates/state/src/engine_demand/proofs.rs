use super::*;

#[derive(Clone, Copy)]
enum Shows {
    Shell,
    Web(PageEngine),
    Pdf {
        view: TabView,
        at_request: bool,
        moving: bool,
        request: Option<u64>,
    },
}

#[derive(Clone, Copy)]
struct Page {
    shows: Shows,
    awake: bool,
}

impl Page {
    fn any() -> Self {
        let shows = match kani::any::<u8>() % 4 {
            0 => Shows::Shell,
            1 => Shows::Web(PageEngine::Webkit),
            2 => Shows::Web(PageEngine::Chromium),
            _ => Shows::Pdf {
                view: TabView {
                    shown: kani::any(),
                    native_pdf: kani::any(),
                    committed: kani::any(),
                },
                at_request: kani::any(),
                moving: kani::any(),
                request: kani::any(),
            },
        };
        Self {
            shows,
            awake: kani::any(),
        }
    }

    fn content(self) -> PageContent {
        match self.shows {
            Shows::Shell => PageContent::Native,
            Shows::Web(engine) => PageContent::Web(engine),
            Shows::Pdf {
                view,
                at_request,
                moving,
                request,
            } => {
                if pdf_needs_no_engine(view, at_request, moving, request) {
                    PageContent::Native
                } else {
                    PageContent::Web(PageEngine::Chromium)
                }
            }
        }
    }

    fn runs_in_chromium(self, webkit: bool) -> bool {
        self.awake
            && match self.shows {
                Shows::Shell => false,
                Shows::Web(PageEngine::Webkit) => !webkit,
                Shows::Web(PageEngine::Chromium) => true,
                Shows::Pdf {
                    view,
                    at_request,
                    moving,
                    request,
                } => {
                    let unseen = view.committed.is_none() || view.committed != request;
                    !view.native_pdf || moving || (!at_request && unseen)
                }
            }
    }
}

fn any_pages() -> [Page; 3] {
    [Page::any(), Page::any(), Page::any()]
}

fn demand(pages: [Page; 3], webkit: bool) -> ProfileEngineDemand {
    let mut demand = ProfileEngineDemand::default();
    for page in pages {
        demand = demand.with(EngineRequirement::of_page(
            page.content(),
            page.awake,
            webkit,
        ));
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
                page.shows = Shows::Shell;
            }
        }
    }
    let demand = demand(pages, webkit);
    assert!(demand.transition(true) == DemandTransition::EligibleForEviction);
    assert!(demand.transition(false) == DemandTransition::KeepIdle);
}
