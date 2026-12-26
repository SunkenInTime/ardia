use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use ardia_state::actions::{Action, NewTab};
use ardia_state::model::TabPin;
use ardia_state::windows::WindowKind;
use ardia_state::{ContainerId, ProfileId};
use serde_json::json;

use super::*;
use crate::tab_lifecycle::tests::World;

const PAGE_PROCESS: u32 = 4_000_001;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    TimePasses,
    QuestionShows,
    CloseAgain,
    Stay,
    Leave,
}

const STEPS: [Step; 5] = [
    Step::TimePasses,
    Step::QuestionShows,
    Step::CloseAgain,
    Step::Stay,
    Step::Leave,
];

struct Closing {
    world: World,
    tab: TabId,
    page: EngineTabId,
    passed: Arc<AtomicU64>,
}

impl Closing {
    fn new(shares_with: Option<usize>) -> Self {
        ENDED.with_borrow_mut(Vec::clear);
        let world = World::new(2);
        let tab = world.hidden[0].clone();
        let page = world.engine_tab(&tab);
        let session = |tab: &TabId| {
            let page = world.engine_tab(tab);
            world.engine.tab_info(page).unwrap().tab_id
        };
        let own = session(&tab);
        let mut in_its_process = vec![own];
        in_its_process.extend(shares_with.map(|other| session(&world.hidden[other])));
        let front = session(&world.front);
        world
            .engine
            .set_service_handler("ac_tasks_list", move |_, _| {
                let mut tasks = vec![
                    json!({ "type": "browser", "pid": std::process::id(), "tabIds": [own] }),
                    json!({ "type": "renderer", "pid": 7, "tabIds": [front] }),
                    json!({ "type": "gpu", "pid": 9, "tabIds": [] }),
                ];
                tasks.extend(in_its_process.iter().map(
                    |tab| json!({ "type": "renderer", "pid": PAGE_PROCESS, "tabIds": [tab] }),
                ));
                Ok(json!({ "tasks": tasks }))
            });
        let passed = Arc::new(AtomicU64::new(0));
        let (start, reading) = (Instant::now(), Arc::clone(&passed));
        world
            .app
            .set_clock(move || start + Duration::from_secs(reading.load(Ordering::Acquire)));
        world.engine.set_asks_before_leaving(page, true).unwrap();
        let closing = Self {
            world,
            tab,
            page,
            passed,
        };
        closing.take(Step::CloseAgain);
        assert_eq!(closing.world.engine.leave_prompts(), [closing.page]);
        closing
    }

    fn settle(&self) {
        for _ in 0..6 {
            self.world.app.poll_parked();
            self.world.pump();
        }
    }

    fn take(&self, step: Step) {
        let (app, engine) = (&self.world.app, &self.world.engine);
        match step {
            Step::TimePasses => {
                self.passed
                    .fetch_add(ANSWER_LIMIT.as_secs(), Ordering::AcqRel);
                app.clock().moved();
            }
            Step::QuestionShows => engine.emit(self.question()),
            Step::CloseAgain => {
                let _ = app.dispatch_action(Action::CloseTabs {
                    tabs: vec![self.tab.clone()],
                    last_closes_window: false,
                });
            }
            Step::Stay | Step::Leave => {
                engine.answer_leave_prompt(self.page, step == Step::Leave);
            }
        }
        self.settle();
    }

    fn question(&self) -> EngineEvent {
        EngineEvent::ActivationRequested {
            tab: self.page,
            reason: "page".into(),
            from_other_app: false,
        }
    }

    fn open(&self) -> bool {
        let state = self.world.app.store().snapshot();
        state.tab(self.tab.as_str()).is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expected {
    Asking,
    QuestionOnScreen,
    Stays,
    Closed,
}

fn expected_after(before: Expected, step: Step) -> Option<Expected> {
    use Expected::{Asking, Closed, QuestionOnScreen, Stays};
    match (before, step) {
        (Stays, Step::CloseAgain) => Some(Asking),
        (_, Step::CloseAgain) => Some(before),
        (Asking, Step::TimePasses) => Some(Closed),
        (Asking, Step::QuestionShows) => Some(QuestionOnScreen),
        (QuestionOnScreen, Step::TimePasses) => Some(QuestionOnScreen),
        (Asking | QuestionOnScreen, Step::Stay) => Some(Stays),
        (Asking | QuestionOnScreen, Step::Leave) => Some(Closed),
        _ => None,
    }
}

#[test]
fn a_page_that_never_answers_closes_and_a_question_on_screen_is_never_taken_away() {
    let mut open = vec![(Vec::new(), Expected::Asking, false)];
    let mut walked = 0;
    while let Some((steps, state, process_ended)) = open.pop() {
        let closing = Closing::new(None);
        for step in &steps {
            closing.take(*step);
        }
        walked += 1;
        assert_eq!(closing.open(), state != Expected::Closed, "{steps:?}");
        let processes = vec![PAGE_PROCESS; usize::from(process_ended)];
        assert_eq!(ended(), processes, "{steps:?}");
        if steps.len() == 5 {
            continue;
        }
        for step in STEPS {
            if let Some(next) = expected_after(state, step) {
                let mut steps: Vec<Step> = steps.clone();
                steps.push(step);
                let silent = state == Expected::Asking && step == Step::TimePasses;
                open.push((steps, next, process_ended || silent));
            }
        }
    }
    assert!(walked > 40, "{walked} orders");
}

#[test]
fn a_question_that_shows_as_the_time_ends_still_counts() {
    let closing = Closing::new(None);
    let app = &closing.world.app;
    closing
        .passed
        .store(ANSWER_LIMIT.as_secs(), Ordering::Release);
    closing.world.engine.emit(closing.question());
    app.clock().moved();
    app.poll_parked();
    closing.settle();
    closing.take(Step::TimePasses);
    assert!(closing.open());
    assert_eq!(ended(), Vec::<u32>::new());
    closing.take(Step::Leave);
    assert!(!closing.open());
}

#[test]
fn a_process_another_open_tab_uses_is_kept_until_that_tab_closes_too() {
    let mut closing = Closing::new(Some(1));
    closing.take(Step::TimePasses);
    assert!(!closing.open(), "the tab closes without a second wait");
    assert_eq!(ended(), Vec::<u32>::new(), "the other tab keeps its page");
    let first = closing.page;
    closing.tab = closing.world.hidden[1].clone();
    closing.page = closing.world.engine_tab(&closing.tab);
    let engine = &closing.world.engine;
    engine.set_asks_before_leaving(closing.page, true).unwrap();
    closing.take(Step::CloseAgain);
    closing.take(Step::TimePasses);
    assert_eq!(ended(), [PAGE_PROCESS]);
    for page in [first, closing.page] {
        let engine = &closing.world.engine;
        assert!(engine.live_tabs().contains(&page), "its close waits");
        assert!(engine.answer_leave_prompt(page, true));
        assert!(!engine.live_tabs().contains(&page));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Leaves,
    Stays,
    Silent,
    AsksLateAndLeaves,
    AsksLateAndStays,
}

struct Sharing {
    world: World,
    passed: Arc<AtomicU64>,
    work: ProfileId,
    personal: ProfileId,
    tabs: [TabId; 2],
    pages: [EngineTabId; 2],
}

impl Sharing {
    fn new() -> Self {
        ENDED.with_borrow_mut(Vec::clear);
        let world = World::new(0);
        let app = &world.app;
        let state = app.store().snapshot();
        let window = state.window_order[0].clone();
        let personal = state.window(window.as_str()).unwrap().profile_id.clone();
        let created = Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        };
        let work = app.dispatch_action(created).unwrap().profile.unwrap();
        app.dispatch_quietly(Action::SwitchProfile {
            window: window.clone(),
            profile: work.clone(),
        });
        world.pump();
        let mut tabs = ["https://one.example/", "https://two.example/"].map(|url| {
            let tab = NewTab {
                url: Some(url.into()),
                profile: Some(work.clone()),
                ..NewTab::default()
            };
            let window = window.clone();
            let opened = app.dispatch_action(Action::NewTab { window, tab }).unwrap();
            world.pump();
            opened.tab.unwrap()
        });
        tabs.sort();
        let pages = tabs.each_ref().map(|tab| world.engine_tab(tab));
        let sessions = pages.map(|page| world.engine.tab_info(page).unwrap().tab_id);
        world
            .engine
            .set_service_handler("ac_tasks_list", move |_, _| {
                let tasks = [0, 1].map(|index| {
                    let process = PAGE_PROCESS + index as u32;
                    json!({ "type": "renderer", "pid": process, "tabIds": [sessions[index]] })
                });
                Ok(json!({ "tasks": tasks }))
            });
        let passed = Arc::new(AtomicU64::new(0));
        let (start, reading) = (Instant::now(), Arc::clone(&passed));
        app.set_clock(move || start + Duration::from_secs(reading.load(Ordering::Acquire)));
        for page in pages {
            world.engine.set_asks_before_leaving(page, true).unwrap();
        }
        let sharing = Self {
            world,
            passed,
            work,
            personal,
            tabs,
            pages,
        };
        sharing.share();
        sharing
    }

    fn share(&self) {
        let _ = self.world.app.dispatch_action(Action::ShareProfileData {
            profile: self.work.clone(),
            with: self.personal.clone(),
        });
        self.settle();
    }

    fn put_both_pages_in_one_process(&self) {
        let engine = &self.world.engine;
        let sessions = self.pages.map(|page| engine.tab_info(page).unwrap().tab_id);
        engine.set_service_handler("ac_tasks_list", move |_, _| {
            let page = json!({ "type": "renderer", "pid": PAGE_PROCESS, "tabIds": sessions });
            Ok(json!({ "tasks": [page] }))
        });
    }

    fn settle(&self) {
        for _ in 0..6 {
            self.world.app.poll_parked();
            self.world.pump();
        }
    }

    fn time_passes(&self) {
        self.passed
            .fetch_add(ANSWER_LIMIT.as_secs(), Ordering::AcqRel);
        self.world.app.clock().moved();
        self.settle();
    }

    fn answer(&self, page: usize, leave: bool) {
        assert!(
            self.world
                .engine
                .answer_leave_prompt(self.pages[page], leave)
        );
        self.settle();
    }

    fn first_answer(&self, page: usize, how: Page) {
        match how {
            Page::Leaves => self.answer(page, true),
            Page::Stays => self.answer(page, false),
            _ => self.time_passes(),
        }
    }

    fn shared(&self) -> bool {
        let state = self.world.app.store().snapshot();
        state.engine_profile(&self.work) == state.engine_profile(&self.personal)
    }
}

#[test]
fn pages_that_close_together_lose_nothing_unless_all_of_them_leave() {
    use Page::{AsksLateAndLeaves, AsksLateAndStays, Leaves, Silent, Stays};
    for first in [Leaves, Stays, Silent, AsksLateAndLeaves, AsksLateAndStays] {
        for second in [Leaves, Stays, Silent] {
            for another_tab in [false, true] {
                let case = format!("{first:?}, {second:?}, another tab: {another_tab}");
                let sharing = Sharing::new();
                let engine = &sharing.world.engine;
                assert_eq!(engine.leave_prompts(), [sharing.pages[0]], "{case}");
                sharing.first_answer(0, first);
                assert_eq!(ended(), Vec::<u32>::new(), "{case}: ended too early");
                if first != Stays {
                    assert!(engine.leave_prompts().contains(&sharing.pages[1]), "{case}");
                    if another_tab {
                        let state = sharing.world.app.store().snapshot();
                        sharing.world.app.dispatch_quietly(Action::NewTab {
                            window: state.window_order[0].clone(),
                            tab: NewTab {
                                url: Some("https://three.example/".into()),
                                profile: Some(sharing.work.clone()),
                                ..NewTab::default()
                            },
                        });
                        sharing.settle();
                    }
                    let asks_late = matches!(first, AsksLateAndLeaves | AsksLateAndStays);
                    if asks_late {
                        engine.emit(EngineEvent::ActivationRequested {
                            tab: sharing.pages[0],
                            reason: "page".into(),
                            from_other_app: false,
                        });
                        sharing.settle();
                    }
                    sharing.first_answer(1, second);
                    if asks_late && second != Stays {
                        assert!(!sharing.shared(), "{case}: the question was skipped");
                        assert_eq!(ended(), Vec::<u32>::new(), "{case}");
                        sharing.answer(0, first == AsksLateAndLeaves);
                    }
                }
                let stays = first == Stays || first == AsksLateAndStays || second == Stays;
                let goes_ahead = !stays && !another_tab;
                assert_eq!(sharing.shared(), goes_ahead, "{case}");
                let silent = [first, second]
                    .into_iter()
                    .zip(PAGE_PROCESS..)
                    .filter(|(page, _)| goes_ahead && *page == Silent)
                    .map(|(_, process)| process);
                assert_eq!(ended(), silent.collect::<Vec<_>>(), "{case}");
                let agreed: Vec<_> = engine.agreed_closes().into_iter().map(|(p, _)| p).collect();
                for (page, how) in sharing.pages.iter().zip([first, second]) {
                    let said_yes = goes_ahead && matches!(how, Leaves | AsksLateAndLeaves);
                    assert_eq!(agreed.contains(page), said_yes, "{case}: {page:?}");
                }
                if !goes_ahead {
                    let live = engine.live_tabs();
                    assert!(
                        sharing.pages.iter().all(|page| live.contains(page)),
                        "{case}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_page_that_agreed_is_closed_for_the_document_it_was_asked_about() {
    let closing = Closing::new(None);
    let engine = &closing.world.engine;
    let asked_about = engine.tab_info(closing.page).unwrap();
    closing.take(Step::Leave);
    assert!(!closing.open());
    let document = asked_about.committed_document_count;
    assert_eq!(engine.agreed_closes(), [(closing.page, document)]);
}

#[test]
fn a_page_nobody_asked_is_never_closed_as_agreed() {
    let closing = Closing::new(None);
    closing.take(Step::TimePasses);
    assert!(!closing.open(), "it never answered");
    assert!(closing.world.engine.agreed_closes().is_empty());
}

#[test]
fn a_silent_page_that_was_kept_closes_later_unless_its_question_shows() {
    for shows in [
        None,
        Some("before the action stops"),
        Some("after it stopped"),
    ] {
        let sharing = Sharing::new();
        let engine = &sharing.world.engine;
        let show = |when: &str| {
            if shows == Some(when) {
                engine.emit(EngineEvent::ActivationRequested {
                    tab: sharing.pages[0],
                    reason: "page".into(),
                    from_other_app: false,
                });
                sharing.settle();
            }
        };
        sharing.time_passes();
        show("before the action stops");
        sharing.answer(1, false);
        show("after it stopped");
        assert!(!sharing.shared());
        let close = || {
            let _ = sharing.world.app.dispatch_action(Action::CloseTabs {
                tabs: vec![sharing.tabs[0].clone()],
                last_closes_window: false,
            });
            sharing.settle();
        };
        let open = || {
            let state = sharing.world.app.store().snapshot();
            state.tab(sharing.tabs[0].as_str()).is_some()
        };
        close();
        assert!(open(), "{shows:?}");
        sharing.time_passes();
        assert_eq!(open(), shows.is_some(), "{shows:?}");
        let silent = vec![PAGE_PROCESS; usize::from(shows.is_none())];
        assert_eq!(ended(), silent, "{shows:?}");
        if shows.is_some() {
            sharing.answer(0, true);
            assert!(!open(), "{shows:?}");
        }
    }
}

#[test]
fn a_process_ends_when_all_its_pages_close_together() {
    for [first, second] in [
        [Page::Leaves, Page::Silent],
        [Page::Silent, Page::Leaves],
        [Page::Silent, Page::Silent],
    ] {
        let sharing = Sharing::new();
        sharing.put_both_pages_in_one_process();
        sharing.first_answer(0, first);
        assert_eq!(ended(), Vec::<u32>::new(), "{first:?}, {second:?}");
        sharing.first_answer(1, second);
        assert!(sharing.shared(), "{first:?}, {second:?}");
        assert_eq!(ended(), [PAGE_PROCESS], "{first:?}, {second:?}");
    }
}

#[test]
fn a_process_ends_when_its_other_page_closes_without_asking() {
    let sharing = Sharing::new();
    sharing.put_both_pages_in_one_process();
    sharing.answer(0, false);
    let engine = &sharing.world.engine;
    engine
        .set_asks_before_leaving(sharing.pages[1], false)
        .unwrap();
    sharing.share();
    sharing.time_passes();
    assert!(sharing.shared());
    assert_eq!(ended(), [PAGE_PROCESS]);

    let closing = Closing::new(Some(1));
    closing.take(Step::Stay);
    let _ = closing.world.app.dispatch_action(Action::CloseTabs {
        tabs: vec![closing.tab.clone(), closing.world.hidden[1].clone()],
        last_closes_window: false,
    });
    closing.settle();
    closing.take(Step::TimePasses);
    assert!(!closing.open());
    assert_eq!(ended(), [PAGE_PROCESS]);
}

struct Together {
    world: World,
    passed: Arc<AtomicU64>,
    tabs: Vec<TabId>,
}

impl Together {
    fn new(count: usize) -> Self {
        ENDED.with_borrow_mut(Vec::clear);
        let world = World::new(count);
        let mut tabs = world.hidden.clone();
        tabs.sort();
        let passed = Arc::new(AtomicU64::new(0));
        let (start, reading) = (Instant::now(), Arc::clone(&passed));
        world
            .app
            .set_clock(move || start + Duration::from_secs(reading.load(Ordering::Acquire)));
        Self {
            world,
            passed,
            tabs,
        }
    }

    fn open_window(&self) {
        self.act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        });
    }

    fn act(&self, action: Action) {
        let _ = self.world.app.dispatch_action(action);
        self.settle();
    }

    fn settle(&self) {
        for _ in 0..6 {
            self.world.app.poll_parked();
            self.world.pump();
        }
    }

    fn time_passes(&self) {
        self.passed
            .fetch_add(ANSWER_LIMIT.as_secs(), Ordering::AcqRel);
        self.world.app.clock().moved();
        self.settle();
    }

    fn page(&self, index: usize) -> EngineTabId {
        self.world.engine_tab(&self.tabs[index])
    }

    fn asks(&self, index: usize) {
        let page = self.page(index);
        self.world
            .engine
            .set_asks_before_leaving(page, true)
            .unwrap();
    }

    fn put_in_processes(&self, processes: &[&[usize]]) {
        let session = |index: &usize| {
            let page = self.page(*index);
            self.world.engine.tab_info(page).unwrap().tab_id
        };
        let tasks: Vec<Value> = processes
            .iter()
            .zip(PAGE_PROCESS..)
            .map(|(pages, process)| {
                let sessions: Vec<_> = pages.iter().map(session).collect();
                json!({ "type": "renderer", "pid": process, "tabIds": sessions })
            })
            .collect();
        self.world
            .engine
            .set_service_handler("ac_tasks_list", move |_, _| Ok(json!({ "tasks": tasks })));
    }

    fn close_all(&self) {
        self.act(Action::CloseTabs {
            tabs: self.tabs.clone(),
            last_closes_window: false,
        });
    }

    fn listed(&self) -> Vec<usize> {
        let state = self.world.app.store().snapshot();
        (0..self.tabs.len())
            .filter(|index| state.tab(self.tabs[*index].as_str()).is_some())
            .collect()
    }

    fn container(&self) -> (ProfileId, ContainerId) {
        let state = self.world.app.store().snapshot();
        let profile = state.profile_order[0].clone();
        let container = state.profiles[&profile].containers[1].id.clone();
        (profile, container)
    }

    fn move_to_container(&self, tab: &TabId) {
        self.act(Action::MoveTabToContainer {
            tab: tab.clone(),
            container: Some(self.container().1),
        });
    }

    fn containers(&self) -> Vec<Option<ContainerId>> {
        let state = self.world.app.store().snapshot();
        let of = |tab: &TabId| state.tabs[tab].container_id.clone();
        self.tabs.iter().map(of).collect()
    }
}

#[test]
fn a_silent_page_ends_once_the_pages_asked_after_it_have_answered() {
    for second in [Page::Leaves, Page::Stays, Page::Silent] {
        let together = Together::new(3);
        together.put_in_processes(&[&[0, 2], &[1]]);
        together.asks(0);
        together.asks(1);
        let page = together.page(1);
        together.close_all();
        together.time_passes();
        assert_eq!(ended(), Vec::<u32>::new(), "{second:?}: ended too early");
        assert_eq!(together.listed(), [0, 1, 2], "{second:?}");
        match second {
            Page::Silent => together.time_passes(),
            _ => {
                let leaves = second == Page::Leaves;
                assert!(together.world.engine.answer_leave_prompt(page, leaves));
                together.settle();
            }
        }
        let processes: &[u32] = match second {
            Page::Silent => &[PAGE_PROCESS, PAGE_PROCESS + 1],
            _ => &[PAGE_PROCESS],
        };
        assert_eq!(ended(), processes, "{second:?}");
        let stays: &[usize] = if second == Page::Stays { &[1] } else { &[] };
        assert_eq!(together.listed(), stays, "{second:?}");
    }
}

#[test]
fn closing_a_group_ends_its_silent_page_and_leaves_the_one_that_stays() {
    let together = Together::new(2);
    let name = "Pair".into();
    let created = together.world.app.dispatch_action(Action::CreateGroup {
        tabs: together.tabs.clone(),
        name,
    });
    let group = created.unwrap().group.unwrap();
    together.settle();
    together.put_in_processes(&[&[0], &[1]]);
    together.asks(0);
    together.asks(1);
    let page = together.page(1);
    crate::close_warnings::without_warnings(|| together.act(Action::CloseGroup { group }));
    together.time_passes();
    assert_eq!(ended(), Vec::<u32>::new());
    assert!(together.world.engine.answer_leave_prompt(page, false));
    together.settle();
    assert_eq!(ended(), [PAGE_PROCESS]);
    assert_eq!(together.listed(), [1]);
}

#[test]
fn a_page_that_starts_asking_meanwhile_keeps_its_process() {
    let together = Together::new(2);
    together.put_in_processes(&[&[0, 1]]);
    together.asks(0);
    let page = together.page(1);
    together.close_all();
    together.asks(1);
    together.time_passes();
    assert_eq!(ended(), Vec::<u32>::new());
    assert!(together.world.engine.answer_leave_prompt(page, false));
    together.settle();
    assert_eq!(together.listed(), [1]);
    assert_eq!(ended(), Vec::<u32>::new());
}

#[test]
fn a_silent_page_ends_when_its_tab_is_gone_by_then() {
    let closing = Closing::new(None);
    let _ = closing.world.app.store().dispatch(Action::CloseTabs {
        tabs: vec![closing.tab.clone()],
        last_closes_window: false,
    });
    closing.settle();
    assert!(!closing.open());
    closing.take(Step::TimePasses);
    assert_eq!(ended(), [PAGE_PROCESS]);
}

#[test]
fn deleting_a_container_ends_a_silent_page_only_if_every_page_leaves() {
    let together = Together::new(2);
    for tab in &together.tabs {
        together.move_to_container(tab);
    }
    together.put_in_processes(&[&[0], &[1]]);
    together.asks(0);
    together.asks(1);
    let pages = [together.page(0), together.page(1)];
    let (profile, container) = together.container();
    for leaves in [false, true] {
        together.act(Action::DeleteContainer {
            profile: profile.clone(),
            container: container.clone(),
        });
        together.time_passes();
        assert_eq!(ended(), Vec::<u32>::new(), "ended too early");
        let engine = &together.world.engine;
        assert!(engine.answer_leave_prompt(pages[1], leaves));
        together.settle();
        let processes = vec![PAGE_PROCESS; usize::from(leaves)];
        assert_eq!(ended(), processes, "leaves: {leaves}");
        let kept = (!leaves).then(|| container.clone());
        assert_eq!(together.containers(), [kept.clone(), kept]);
        if !leaves {
            assert_eq!([together.page(0), together.page(1)], pages);
        }
    }
}

#[test]
fn moving_a_pin_to_a_container_ends_its_silent_page_only_if_it_moves() {
    let together = Together::new(1);
    let tab = &together.tabs[0];
    together.act(Action::SetPin {
        tab: tab.clone(),
        pin: Some(TabPin::Row),
    });
    together.put_in_processes(&[&[0]]);
    together.asks(0);
    let page = together.page(0);
    let copies = || {
        let state = together.world.app.store().snapshot();
        let copies = state.tabs.values();
        copies.filter(|copy| copy.pin_key() == tab.as_str()).count()
    };
    for another_window in [true, false] {
        let before = copies();
        together.move_to_container(tab);
        if another_window {
            together.open_window();
            assert_eq!(copies(), before + 1, "the new window lists the pin too");
        }
        together.time_passes();
        let processes = vec![PAGE_PROCESS; usize::from(!another_window)];
        assert_eq!(ended(), processes, "another window: {another_window}");
        let moved = (!another_window).then(|| together.container().1);
        assert_eq!(together.containers(), [moved]);
        if another_window {
            assert_eq!(together.page(0), page);
        }
    }
}

#[test]
fn a_container_change_that_covers_other_pages_by_then_ends_nothing() {
    for changes in [false, true] {
        let together = Together::new(2);
        for tab in &together.tabs {
            together.move_to_container(tab);
        }
        together.put_in_processes(&[&[0, 1]]);
        together.asks(0);
        let other = together.page(1);
        let (profile, container) = together.container();
        together.act(Action::DeleteContainer { profile, container });
        if changes {
            together.move_to_container(&together.world.front);
        }
        together.time_passes();
        let processes = vec![PAGE_PROCESS; usize::from(!changes)];
        assert_eq!(ended(), processes, "changes: {changes}");
        let live = together.world.engine.live_tabs();
        assert_eq!(live.contains(&other), changes);
    }
}

#[test]
fn a_process_with_a_page_ardia_doesnt_know_is_kept() {
    let closing = Closing::new(None);
    let engine = &closing.world.engine;
    let own = engine.tab_info(closing.page).unwrap().tab_id;
    engine.set_service_handler("ac_tasks_list", move |_, _| {
        let tasks = [own, own + 1_000]
            .map(|tab| json!({ "type": "renderer", "pid": PAGE_PROCESS, "tabIds": [tab] }));
        Ok(json!({ "tasks": tasks }))
    });
    closing.take(Step::TimePasses);
    assert!(!closing.open());
    assert_eq!(ended(), Vec::<u32>::new());
}

#[test]
fn a_process_is_really_ended() {
    let (program, arguments) = if cfg!(windows) {
        ("ping", ["-n", "60", "127.0.0.1"].as_slice())
    } else {
        ("sleep", ["60"].as_slice())
    };
    let mut child = crate::spawn::spawn(
        std::process::Command::new(program)
            .args(arguments)
            .stdout(std::process::Stdio::null()),
    )
    .unwrap();
    assert!(crate::platform::ending::end_child(child.id()));
    assert!(!child.wait().unwrap().success());
}
