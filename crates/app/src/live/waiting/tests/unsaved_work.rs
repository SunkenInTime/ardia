use std::sync::atomic::AtomicUsize;

use super::*;

struct Page {
    pr: MergedPullRequest,
    holds: Arc<AtomicBool>,
    asks: Arc<AtomicUsize>,
}

impl Page {
    fn new() -> Self {
        let pr = MergedPullRequest::new();
        let holds = Arc::new(AtomicBool::new(false));
        let asks = Arc::new(AtomicUsize::new(0));
        let (held, asked) = (Arc::clone(&holds), Arc::clone(&asks));
        pr.hub.set_unsaved_work_check(Arc::new(move |tabs| {
            asked.fetch_add(tabs.len(), Ordering::Relaxed);
            if held.load(Ordering::Relaxed) {
                Vec::new()
            } else {
                tabs
            }
        }));
        Self { pr, holds, asks }
    }

    fn asked(&self) -> usize {
        self.asks.swap(0, Ordering::Relaxed)
    }

    fn retitle(&self, title: String) {
        self.pr.update(PageUpdate {
            title: Some(title),
            ..PageUpdate::default()
        });
    }
}

#[test]
fn a_merged_pull_requests_tab_with_unsaved_work_stays_until_the_engine_says_it_is_done() {
    let _scope = crate::control_scope::ControlScope::isolated();
    for (codes, stays) in [
        (vec![7, 26], true),
        (vec![7, 27, 101], true),
        (vec![100, 7], true),
        (vec![102, 7, 24], true),
        (vec![7], false),
        (vec![101, 7], false),
        (vec![7, 6, 24], false),
    ] {
        let (world, pr) = MergedPullRequest::in_a_running_app();
        pr.hub.ask_before_closing(world.app.weak());
        world.pump();
        let page = world.engine_tab(&pr.tab);
        world.engine.set_soft_keeps(page, codes.clone());
        pr.merge();
        world.pump();
        assert_eq!(pr.is_open(), stays, "{codes:?}");
        world.engine.set_soft_keeps(page, vec![7]);
        pr.refresh_finds_nothing_new();
        world.pump();
        assert!(!pr.is_open(), "{codes:?} are gone");
    }
}

#[test]
fn only_the_finished_tabs_that_hold_nothing_close() {
    let pr = MergedPullRequest::new();
    let kept = pr.tab.clone();
    let ordinary = pr.open_tab("https://bitbucket.org/a/b/pull-requests/1");
    pr.own(&ordinary);
    let holding = kept.clone();
    pr.hub.set_unsaved_work_check(Arc::new(move |mut tabs| {
        tabs.retain(|tab| *tab != holding);
        tabs
    }));
    pr.merge();
    let state = pr.store.snapshot();
    assert!(state.tab(kept.as_str()).is_some());
    assert!(state.tab(ordinary.as_str()).is_none());
}

#[test]
fn nothing_closes_once_the_app_that_could_answer_is_gone() {
    let pr = MergedPullRequest::new();
    pr.hub.ask_before_closing(std::sync::Weak::new());
    pr.merge();
    assert!(pr.is_open());
}

#[test]
fn a_kept_tab_is_asked_once_a_refresh_and_not_at_every_change_of_its_page() {
    let page = Page::new();
    page.holds.store(true, Ordering::Relaxed);
    page.pr.merge();
    assert_eq!(page.asked(), 1);
    for refresh in 0..10 {
        for change in 0..50 {
            page.retitle(format!("{refresh} {change}"));
        }
        assert_eq!(page.asked(), 0);
        page.pr.refresh_finds_nothing_new();
        assert_eq!(page.asked(), 1);
    }
}

#[test]
fn fifty_kept_tabs_are_asked_once_each_a_refresh() {
    let page = Page::new();
    page.holds.store(true, Ordering::Relaxed);
    for _ in 1..50 {
        page.pr.own(
            &page
                .pr
                .open_tab("https://bitbucket.org/a/b/pull-requests/1"),
        );
    }
    page.pr.merge();
    assert_eq!(page.asked(), 50);
    for _ in 0..10 {
        page.retitle(String::from("changed"));
        page.pr.refresh_finds_nothing_new();
    }
    assert_eq!(page.asked(), 500);
}

#[test]
fn leaving_a_tab_asks_once_however_many_changes_follow_before_the_close_runs() {
    let page = Page::new();
    page.pr.activate(&page.pr.tab);
    page.pr.merge();
    let jobs: Arc<parking_lot::Mutex<Vec<MainWork>>> = Arc::default();
    let queue = Arc::clone(&jobs);
    page.pr
        .hub
        .set_main_runner(Arc::new(move |work| queue.lock().push(work)));
    page.pr.activate(&page.pr.start);
    for change in 0..20 {
        page.retitle(change.to_string());
    }
    let run = || {
        let waiting = std::mem::take(&mut *jobs.lock());
        waiting.into_iter().for_each(|work| work(&page.pr.hub));
    };
    page.holds.store(true, Ordering::Relaxed);
    run();
    assert_eq!(page.asked(), 1);
    page.pr.activate(&page.pr.tab);
    page.pr.activate(&page.pr.start);
    page.holds.store(false, Ordering::Relaxed);
    run();
    assert_eq!(page.asked(), 1, "leaving it again asks again");
    assert!(!page.pr.is_open());
}

#[test]
fn leaving_another_finished_tab_asks_a_kept_one_once_and_closes_it_only_when_it_is_done() {
    for still_holds in [true, false] {
        let page = Page::new();
        let kept = page.pr.tab.clone();
        let read = page
            .pr
            .open_tab("https://bitbucket.org/a/b/pull-requests/1");
        page.pr.own(&read);
        page.pr.activate(&read);
        let holds = Arc::new(AtomicBool::new(true));
        let (held, asked, holder) = (Arc::clone(&holds), Arc::clone(&page.asks), kept.clone());
        page.pr
            .hub
            .set_unsaved_work_check(Arc::new(move |mut tabs| {
                asked.fetch_add(tabs.len(), Ordering::Relaxed);
                tabs.retain(|tab| *tab != holder || !held.load(Ordering::Relaxed));
                tabs
            }));
        page.pr.merge();
        assert_eq!(page.asked(), 1, "the tab on screen isn't asked");
        holds.store(still_holds, Ordering::Relaxed);
        page.retitle("changed".into());
        assert!(page.pr.is_open());
        assert_eq!(page.asked(), 0);
        page.pr.activate(&page.pr.start);
        assert_eq!(page.asked(), 2, "the one that was left and the kept one");
        let state = page.pr.store.snapshot();
        assert!(state.tab(read.as_str()).is_none());
        assert_eq!(state.tab(kept.as_str()).is_some(), still_holds);
    }
}

#[test]
fn a_kept_tab_somebody_closes_is_forgotten() {
    let page = Page::new();
    page.holds.store(true, Ordering::Relaxed);
    page.pr.merge();
    page.pr.act(Action::CloseTabs {
        tabs: vec![page.pr.tab.clone()],
        last_closes_window: false,
    });
    assert!(page.pr.hub.waiting.tabs.lock().is_empty());
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Merge,
    LookAt,
    Leave,
    Write,
    Send,
    Refresh,
    Play,
    Pause,
}

const STEPS: [Step; 8] = [
    Step::Merge,
    Step::LookAt,
    Step::Leave,
    Step::Write,
    Step::Send,
    Step::Refresh,
    Step::Play,
    Step::Pause,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Fact {
    Merged,
    Shown,
    Playing,
    Holds,
    Held,
    Closed,
}

#[derive(Default)]
struct Expected(HashSet<Fact>);

impl Expected {
    fn is(&self, fact: Fact) -> bool {
        self.0.contains(&fact)
    }

    fn set(&mut self, fact: Fact, on: bool) {
        if on {
            self.0.insert(fact);
        } else {
            self.0.remove(&fact);
        }
    }

    fn after(&mut self, step: Step) -> usize {
        let used = |now: &Self| now.is(Fact::Shown) || now.is(Fact::Playing);
        let was_used = used(self);
        match step {
            Step::Merge => self.set(Fact::Merged, true),
            Step::LookAt => self.set(Fact::Shown, true),
            Step::Leave => self.set(Fact::Shown, false),
            Step::Write => self.set(Fact::Holds, true),
            Step::Send => self.set(Fact::Holds, false),
            Step::Play => self.set(Fact::Playing, true),
            Step::Pause => self.set(Fact::Playing, false),
            Step::Refresh => {}
        }
        if used(self) {
            self.set(Fact::Held, false);
            return 0;
        }
        let looks = matches!(step, Step::Merge | Step::Refresh) || was_used;
        if self.is(Fact::Closed) || !self.is(Fact::Merged) || !looks {
            return 0;
        }
        self.set(Fact::Held, self.is(Fact::Holds));
        self.set(Fact::Closed, !self.is(Fact::Holds));
        1
    }
}

#[test]
fn every_order_of_events_keeps_unsaved_work_and_closes_the_rest_without_extra_questions() {
    const LENGTH: u32 = 5;
    let (mut kept, mut closed) = (0, 0);
    for order in 0..STEPS.len().pow(LENGTH) {
        let steps: Vec<Step> = (0..LENGTH)
            .map(|at| STEPS[order / STEPS.len().pow(at) % STEPS.len()])
            .collect();
        if !steps.iter().any(|step| matches!(step, Step::Merge)) {
            continue;
        }
        let page = Page::new();
        let mut expected = Expected::default();
        for step in &steps {
            if expected.is(Fact::Closed) {
                break;
            }
            match step {
                Step::Merge => page.pr.merge(),
                Step::LookAt => page.pr.activate(&page.pr.tab),
                Step::Leave => page.pr.activate(&page.pr.start),
                Step::Write => page.holds.store(true, Ordering::Relaxed),
                Step::Send => page.holds.store(false, Ordering::Relaxed),
                Step::Refresh => page.pr.refresh_finds_nothing_new(),
                Step::Play => page.pr.uses(TabUse::PLAYING),
                Step::Pause => page.pr.uses(TabUse::NONE),
            }
            let asks = expected.after(*step);
            assert_eq!(page.asked(), asks, "questions after {step:?} in {steps:?}");
            assert_eq!(
                page.pr.is_open(),
                !expected.is(Fact::Closed),
                "{step:?} in {steps:?}"
            );
            assert_eq!(
                page.pr
                    .hub
                    .waiting
                    .held_by_page
                    .lock()
                    .contains(&page.pr.tab),
                expected.is(Fact::Held),
                "{step:?} in {steps:?}"
            );
        }
        if expected.is(Fact::Closed) {
            closed += 1;
        } else {
            kept += 1;
        }
    }
    assert!(kept > 1000 && closed > 1000, "{kept} kept, {closed} closed");
}
