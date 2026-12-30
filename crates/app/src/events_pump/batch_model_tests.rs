use super::{EngineEvent, PageBatch, PageUpdate, TabId, drop_retired_media_reports};
use engine::{EngineTabId, PageMessage, PipState};
use telemetry::Consent;

const KINDS: usize = 7;
const TABS: usize = 2;
const PERIODS: usize = 2;
const UPDATES: usize = KINDS * TABS * PERIODS;

#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    url: Option<String>,
    title: Option<String>,
    favicon: Option<Option<String>>,
    favicon_navigation: Option<u64>,
    loading: Option<bool>,
    can_go_back: Option<bool>,
}

impl Shown {
    fn apply(&mut self, update: &PageUpdate) {
        if let Some(url) = &update.url {
            self.url = Some(url.clone());
        }
        if let Some(title) = &update.title {
            self.title = Some(title.clone());
        }
        if let Some(favicon) = &update.favicon {
            self.favicon = Some(favicon.clone());
            self.favicon_navigation = update.favicon_navigation;
        }
        if let Some(loading) = update.loading {
            self.loading = Some(loading);
        }
        if let Some(back) = update.can_go_back {
            self.can_go_back = Some(back);
        }
    }
}

fn update_of(kind: usize, at: usize) -> PageUpdate {
    let mut update = PageUpdate::default();
    match kind {
        0 => update.url = Some(format!("https://example.com/{at}")),
        1 => update.title = Some(format!("title {at}")),
        2 => {
            update.favicon = Some(Some(format!("icon {at}")));
            update.favicon_navigation = Some(at as u64);
        }
        3 => update.favicon = Some(None),
        4 => update.loading = Some(at.is_multiple_of(2)),
        5 => update.can_go_back = Some(true),
        _ => update.can_go_back = Some(false),
    }
    update
}

fn walk<const STEPS: usize>(symbols: usize, mut visit: impl FnMut([usize; STEPS])) {
    for trace in 0..symbols.pow(STEPS as u32) {
        let mut rest = trace;
        visit(std::array::from_fn(|_| {
            let symbol = rest % symbols;
            rest /= symbols;
            symbol
        }));
    }
}

fn shown_after<'a>(updates: impl Iterator<Item = (&'a TabId, &'a PageUpdate)>) -> [Shown; TABS] {
    let mut shown: [Shown; TABS] = Default::default();
    for (tab, update) in updates {
        shown[usize::from(tab.as_str() == "tab-1")].apply(update);
    }
    shown
}

fn back_changes<'a>(updates: impl Iterator<Item = &'a PageUpdate>) -> Vec<bool> {
    let mut changes: Vec<bool> = updates.filter_map(|update| update.can_go_back).collect();
    changes.dedup();
    changes
}

#[test]
fn every_batched_trace_shows_what_applying_each_update_in_order_would() {
    let tabs = [TabId::new("tab-0"), TabId::new("tab-1")];
    let periods = [
        Consent::from_epoch("model-before"),
        Consent::from_epoch("model-after"),
    ];
    for home in [false, true] {
        walk::<3>(UPDATES, |trace| {
            let mut batch = PageBatch::default();
            let mut raw = Vec::new();
            for (at, symbol) in trace.into_iter().enumerate() {
                let tab = &tabs[symbol / KINDS % TABS];
                let period = &periods[symbol / (KINDS * TABS)];
                let update = update_of(symbol % KINDS, at);
                raw.push((tab.clone(), period.clone(), update.clone()));
                telemetry::counts::counting_under(period.clone(), || {
                    batch.add(tab.clone(), update, home);
                });
                let batched = shown_after(batch.buckets.iter().map(|(tab, _, page)| (tab, page)));
                let applied = shown_after(raw.iter().map(|(tab, _, page)| (tab, page)));
                assert_eq!(batched, applied, "{trace:?} home={home}");
                for (tab, shown) in tabs.iter().zip(&applied) {
                    assert_eq!(batch.waiting_url(tab), shown.url.as_deref());
                    assert_eq!(batch.waiting_title(tab), shown.title.as_deref());
                    let mut merged = batch.buckets.iter().filter(|(listed, _, _)| listed == tab);
                    let mut earlier = None;
                    for (_, period, _) in raw.iter().filter(|(listed, _, _)| listed == tab) {
                        if earlier.replace(period) != Some(period) {
                            assert!(
                                merged.any(|(_, token, _)| token == period),
                                "{trace:?} counted an update under another consent period"
                            );
                        }
                    }
                    if home {
                        let own = |listed: &TabId| listed == tab;
                        assert_eq!(
                            back_changes(
                                batch
                                    .buckets
                                    .iter()
                                    .filter(|(listed, _, _)| own(listed))
                                    .map(|(_, _, page)| page)
                            ),
                            back_changes(
                                raw.iter()
                                    .filter(|(listed, _, _)| own(listed))
                                    .map(|(_, _, page)| page)
                            ),
                            "{trace:?} lost a history step of a home tab"
                        );
                    }
                }
            }
        });
    }
}

fn event_of(symbol: usize) -> EngineEvent {
    let tab = EngineTabId::from_raw((symbol % TABS) as u64 + 1).expect("an id above zero");
    match symbol / TABS {
        0 => EngineEvent::DiscardedChanged {
            tab,
            discarded: true,
            reason: None,
        },
        1 => EngineEvent::PageMessage {
            tab,
            message: PageMessage {
                kind: "nowPlaying".to_owned(),
                json: String::new(),
                frame_id: String::new(),
                main_frame: true,
                origin: None,
            },
        },
        2 => EngineEvent::AudioChanged {
            tab,
            audible: true,
            muted: false,
        },
        3 => EngineEvent::PipChanged {
            tab,
            state: PipState::default(),
        },
        _ => EngineEvent::TitleChanged {
            tab,
            title: String::new(),
        },
    }
}

#[test]
fn every_event_trace_drops_only_media_reports_from_before_a_discard() {
    walk::<5>(5 * TABS, |trace| {
        let mut events: Vec<_> = trace
            .iter()
            .map(|symbol| crate::counted::Counted::new(event_of(*symbol)))
            .collect();
        drop_retired_media_reports(&mut events);
        let kept: Vec<EngineEvent> = events.iter().map(|event| event.get().clone()).collect();
        let expected: Vec<EngineEvent> = trace
            .iter()
            .enumerate()
            .filter(|(at, symbol)| {
                let discard = *symbol % TABS;
                let reports_media = (1..=3).contains(&(*symbol / TABS));
                !(reports_media && trace[at + 1..].contains(&discard))
            })
            .map(|(_, symbol)| event_of(*symbol))
            .collect();
        assert_eq!(kept, expected, "{trace:?}");
    });
}

#[test]
fn a_redirect_keeps_the_last_shown_title_in_every_delivery_order() {
    use crate::counted::Counted;
    use crate::tab_lifecycle::tests::World;
    use EngineEvent::{
        DocumentCommitted, FaviconChanged, LoadFailed, LoadingChanged, ShownTitleChanged,
        UrlChanged, ZoomChanged,
    };
    use Step::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        Redirect,
        Finish,
        Commit,
        AbortSource,
        Icon,
        Zoom,
    }

    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::new(0);
    let tab = world.engine_tab(&world.front);
    let source = "https://front.example/";
    let target = "https://destination.example/";
    let icon = "data:image/png;base64,AA==";
    let shown = |url: &str, title: &str| ShownTitleChanged {
        tab,
        url: url.into(),
        title: title.into(),
    };
    let address = |url: &str| UrlChanged {
        tab,
        url: url.into(),
    };
    let send = |events: Vec<EngineEvent>| {
        world
            .app
            .apply_counted_events(events.into_iter().map(Counted::new).collect());
    };
    world.engine.set_committed_page(tab, target).unwrap();
    let mut cases = 0;
    for order in permutations([Redirect, Finish, Commit, AbortSource, Icon, Zoom]) {
        let at = |step| order.iter().position(|&s| s == step).unwrap();
        if at(Redirect) > at(Finish) {
            continue;
        }
        send(vec![
            address(source),
            shown(source, "Inbox"),
            LoadingChanged { tab, loading: true },
            ZoomChanged { tab, zoom: 1.0 },
            FaviconChanged { tab, url: None },
        ]);
        let mut events = Vec::new();
        for step in order {
            match step {
                Redirect => events.extend([address(target), shown(target, "")]),
                Finish => events.extend([
                    LoadingChanged {
                        tab,
                        loading: false,
                    },
                    shown(target, "Inbox"),
                ]),
                Commit => events.push(DocumentCommitted { tab }),
                AbortSource => events.push(LoadFailed {
                    tab,
                    url: source.into(),
                    code: -3,
                    description: "ERR_ABORTED".into(),
                }),
                Icon => events.push(FaviconChanged {
                    tab,
                    url: Some(icon.into()),
                }),
                Zoom => events.push(ZoomChanged { tab, zoom: 1.5 }),
            }
        }
        send(events);
        let state = world.app.store().snapshot();
        let page = &state.tabs[&world.front];
        assert_eq!(page.url, target, "{order:?}");
        assert_eq!(page.title, "Inbox", "{order:?}");
        assert!(!page.live.loading, "{order:?}");
        assert_eq!(page.zoom, 1.5, "{order:?}");
        assert_eq!(
            page.favicon.as_deref(),
            (at(Icon) > at(Redirect)).then_some(icon),
            "{order:?}"
        );
        cases += 1;
    }
    assert_eq!(cases, 360);
}

fn permutations<T: Copy, const N: usize>(steps: [T; N]) -> impl Iterator<Item = [T; N]> {
    (0..(1..=N).product::<usize>()).map(move |mut index| {
        let mut order = steps;
        for i in 0..N {
            order.swap(i, i + index % (N - i));
            index /= N - i;
        }
        order
    })
}
