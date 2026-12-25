use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::Thread;
use std::time::{Duration, Instant};

use ardia_state::automation_rules::{Approvals, HookSpec};
use futures::channel::oneshot;
use parking_lot::Mutex;

use super::{RuleSlot, decide_rules, refresh_detached, slot_for};
use crate::coordinator::AppCoordinator;

pub(crate) const LINK_RULES_WAIT: Duration = Duration::from_millis(4);

pub(crate) type DecideRules = (Vec<HookSpec>, Approvals);

type Ask = (oneshot::Sender<()>, Thread);

#[derive(Default)]
pub(super) struct LinkReads {
    asked: Mutex<Option<Vec<Ask>>>,
    last_late: Mutex<Option<oneshot::Receiver<()>>>,
    deciding: AtomicBool,
}

struct Reader<'a>(&'a LinkReads);

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let unanswered = self.0.asked.lock().take();
            drop(unanswered);
        }
    }
}

struct Deciding<'a>(&'a AtomicBool);

impl Drop for Deciding<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

impl LinkReads {
    fn decide(&self) -> Deciding<'_> {
        self.deciding.store(true, Ordering::Relaxed);
        Deciding(&self.deciding)
    }

    fn next(&self) -> Option<Vec<Ask>> {
        let mut asked = self.asked.lock();
        let next = asked.take().filter(|asks| !asks.is_empty())?;
        *asked = Some(Vec::new());
        Some(next)
    }

    fn a_link_is_late(&self) -> bool {
        let mut last = self.last_late.lock();
        last.as_mut()
            .is_some_and(|opened| matches!(opened.try_recv(), Ok(None)))
    }
}

impl RuleSlot {
    fn answer_links(&self, config: &Path, data: &Path) {
        let _reader = Reader(&self.links);
        while let Some(asks) = self.links.next() {
            while !refresh_detached(&self.loaded, config, data) {}
            #[cfg(test)]
            self.crash_if_told();
            for (done, asker) in asks {
                let _ = done.send(());
                asker.unpark();
            }
        }
    }
}

fn reread(slot: &Arc<RuleSlot>, config: PathBuf, data: PathBuf) -> oneshot::Receiver<()> {
    let (done, read) = oneshot::channel();
    let ask = (done, std::thread::current());
    {
        let mut asked = slot.links.asked.lock();
        if let Some(asks) = asked.as_mut() {
            asks.push(ask);
            return read;
        }
        *asked = Some(vec![ask]);
    }
    let reading = Arc::clone(slot);
    let scope = crate::control_scope::ControlScope::current();
    let spawned =
        crate::counted::thread_under("ardia-link-rules", crate::counted::token(), move || {
            let _scope = scope.enter();
            ardia_platform::scheduling::ThreadRole::Interactive.apply();
            reading.answer_links(&config, &data);
        });
    if let Err(problem) = spawned {
        log::warn!("[automation] couldn't reread the rules for a link: {problem}");
        slot.links.asked.lock().take();
    }
    read
}

fn arrives_within(read: &mut oneshot::Receiver<()>, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    loop {
        match read.try_recv() {
            Ok(Some(())) => return true,
            Ok(None) => {}
            Err(_) => return false,
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        std::thread::park_timeout(left);
    }
}

impl AppCoordinator {
    pub(crate) fn with_link_rules(
        &self,
        then: impl FnOnce(&AppCoordinator, DecideRules) + 'static,
    ) {
        let Some((config, data)) = self.rule_dirs() else {
            return then(self, DecideRules::default());
        };
        let slot = slot_for(&config, &data);
        if slot.links.deciding.load(Ordering::Relaxed) {
            return then(self, self.reread_decide_hooks());
        }
        let mut read = reread(&slot, config, data);
        if !slot.links.a_link_is_late() && arrives_within(&mut read, self.config.link_rules_wait) {
            let rules = self.reread_decide_hooks();
            let _deciding = slot.links.decide();
            return then(self, rules);
        }
        let (opened, once_opened) = oneshot::channel::<()>();
        let link_before = slot.links.last_late.lock().replace(once_opened);
        let me = self.weak();
        self.spawn(async move {
            if let Some(link_before) = link_before {
                let _ = link_before.await;
            }
            let reread = read.await.is_ok();
            let Some(me) = me.upgrade() else {
                return;
            };
            let rules = if reread {
                me.reread_decide_hooks()
            } else {
                me.active_decide_hooks()
            };
            {
                let _deciding = slot.links.decide();
                then(&me, rules);
            }
            drop(opened);
        });
    }

    fn reread_decide_hooks(&self) -> DecideRules {
        self.with_rules_snapshot(decide_rules).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::super::tests::coordinator_waiting;
    use super::*;
    use ardia_state::automation_rules::HOOKS_FILE;

    const NO_HOOKS: &str = r#"{"hooks": []}"#;
    const A_HOOK: &str = r#"{"hooks": [{"name": "Ask", "on": "tab.opening", "match": ["*://ask.test/*"], "run": ["/bin/cat"]}]}"#;

    fn slot_of(app: &AppCoordinator) -> Arc<RuleSlot> {
        let (config, data) = app.rule_dirs().expect("folders");
        slot_for(&config, &data)
    }

    fn start_with_the_rules_read(app: &AppCoordinator) {
        assert!(app.loaded_hooks().is_empty());
        app.set_waker(|| {});
        app.start();
        app.pump();
    }

    fn wait_for_the_reader(slot: &RuleSlot) {
        while slot.links.asked.lock().is_some() {
            std::thread::yield_now();
        }
    }

    #[test]
    fn links_never_wait_for_a_stalled_disk_and_open_in_order_under_the_rules_as_they_are_now() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (dir, app) = coordinator_waiting(NO_HOOKS, Duration::from_millis(1));
        assert!(app.loaded_hooks().is_empty());
        let heard: Rc<RefCell<Vec<(u32, usize)>>> = Rc::default();
        let ask = |link: u32| {
            let heard = Rc::clone(&heard);
            app.with_link_rules(move |_, (hooks, _)| heard.borrow_mut().push((link, hooks.len())));
        };
        let slot = slot_of(&app);
        let stalled = slot.loaded.lock();
        ask(1);
        ask(2);
        assert!(heard.borrow().is_empty(), "the disk hasn't answered yet");
        std::fs::write(dir.path().join("config").join(HOOKS_FILE), A_HOOK).expect("hooks");
        drop(stalled);
        wait_for_the_reader(&slot);
        ask(3);
        assert!(
            heard.borrow().is_empty(),
            "a later link never overtakes one that still waits"
        );
        wait_for_the_reader(&slot);
        app.poll_parked();
        assert_eq!(*heard.borrow(), [(1, 1), (2, 1), (3, 1)]);
        assert!(!slot.links.a_link_is_late());
    }

    #[test]
    fn an_approval_withdrawn_while_a_link_waits_no_longer_counts() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (_dir, app) = coordinator_waiting(A_HOOK, Duration::ZERO);
        let key = app.automation_rules_view().pending[0].key.clone();
        app.approve_rule(&key);
        let approved: Rc<RefCell<Vec<bool>>> = Rc::default();
        let slot = slot_of(&app);
        let stalled = slot.loaded.lock();
        app.with_link_rules({
            let (approved, key) = (Rc::clone(&approved), key.clone());
            move |_, (_, approvals)| approved.borrow_mut().push(approvals.is_approved(&key))
        });
        drop(stalled);
        app.revoke_approved_rule(&key);
        wait_for_the_reader(&slot);
        app.poll_parked();
        assert_eq!(*approved.borrow(), [false]);
    }

    #[test]
    fn links_from_another_app_still_open_once_a_stalled_disk_answers() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (_dir, app) = coordinator_waiting(NO_HOOKS, Duration::ZERO);
        start_with_the_rules_read(&app);
        let slot = slot_of(&app);
        let links = ["https://one.test/", "https://two.test/"];
        let stalled = slot.loaded.lock();
        app.queue_urls(links.map(str::to_owned));
        app.pump();
        assert!(app.links_wait_on_hooks());
        assert!(app.hold_quit_for_undecided_links());
        drop(stalled);
        for _ in 0..8 {
            wait_for_the_reader(&slot);
            app.poll_parked();
            app.pump();
        }
        assert!(!app.links_wait_on_hooks());
        let state = app.store().snapshot();
        let opened = |link: &str| state.tabs.values().any(|tab| tab.url == link);
        assert!(links.into_iter().all(opened));
    }

    fn hold_the_reader(slot: &RuleSlot) {
        *slot.links.asked.lock() = Some(Vec::new());
    }

    fn let_the_reader_answer(app: &AppCoordinator, slot: &RuleSlot) {
        let (config, data) = app.rule_dirs().expect("folders");
        slot.answer_links(&config, &data);
        for _ in 0..12 {
            wait_for_the_reader(slot);
            app.poll_parked();
            app.pump();
        }
    }

    #[test]
    fn links_waiting_at_launch_open_once_and_in_order_when_the_disk_is_slow() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (_dir, app) = coordinator_waiting(NO_HOOKS, Duration::ZERO);
        app.store()
            .dispatch(ardia_state::Action::SetAirTraffic {
                config: ardia_state::air_traffic::AirTrafficConfig::from_value(
                    &serde_json::json!({
                        "version": 2,
                        "rules": [{
                            "id": "r1",
                            "enabled": true,
                            "from": null,
                            "when": {"kind": "site", "host": "rule.test"},
                            "open": "window",
                            "profileId": null
                        }]
                    }),
                ),
            })
            .expect("the routing rule");
        let sent = [
            "https://one.test/",
            "file:///tmp/two.html",
            "https://three.test/",
            "https://four.test/",
            "https://rule.test/",
        ];
        let opened: Arc<Mutex<Vec<(ardia_state::TabId, String)>>> = Arc::default();
        let _watching =
            app.store()
                .subscribe(ardia_state::Interest::Topics(ardia_state::Topics::ALL), {
                    let opened = Arc::clone(&opened);
                    move |update| {
                        let mut opened = opened.lock();
                        for tab in update.state.tabs.values() {
                            if sent.contains(&tab.url.as_str())
                                && opened.iter().all(|(id, _)| *id != tab.id)
                            {
                                opened.push((tab.id.clone(), tab.url.clone()));
                            }
                        }
                    }
                });
        let slot = slot_of(&app);
        hold_the_reader(&slot);
        app.set_waker(|| {});
        app.queue_urls(sent[..3].iter().map(|link| (*link).to_owned()));
        app.start();
        app.pump();
        app.queue_urls([sent[3].to_owned()]);
        app.pump();
        app.queue_urls([sent[4].to_owned()]);
        app.pump();
        assert!(opened.lock().is_empty(), "the disk hasn't answered yet");
        assert!(app.links_wait_on_hooks());
        let_the_reader_answer(&app, &slot);
        assert!(!app.links_wait_on_hooks());
        let opened: Vec<String> = opened.lock().iter().map(|(_, url)| url.clone()).collect();
        assert_eq!(opened, sent);
    }

    #[test]
    fn a_plugins_new_window_gets_its_real_answer_when_the_disk_is_slow() {
        use crate::plugins::v3::env::{CoordinatorV3Env, V3Env as _};
        let _scope = crate::control_scope::ControlScope::isolated();
        let (_dir, app) = coordinator_waiting(NO_HOOKS, Duration::ZERO);
        app.set_waker(|| {});
        app.start();
        app.pump();
        let slot = slot_of(&app);
        hold_the_reader(&slot);
        let (send, answer) = std::sync::mpsc::channel();
        CoordinatorV3Env::new(app.weak()).control(
            crate::control_protocol::OPEN_WINDOW,
            serde_json::json!({ "urls": ["https://one.test/"] }),
            Box::new(move |reply| send.send(reply).expect("the test listens")),
        );
        app.pump();
        assert!(answer.try_recv().is_err(), "the disk hasn't answered yet");
        let_the_reader_answer(&app, &slot);
        assert_eq!(
            answer.try_recv().expect("an answer"),
            Ok(serde_json::json!({ "opened": true, "links": 1 }))
        );
    }

    #[test]
    fn links_open_after_the_reader_crashed_and_so_do_the_ones_that_came_meanwhile() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (_dir, app) = coordinator_waiting(NO_HOOKS, Duration::ZERO);
        start_with_the_rules_read(&app);
        let slot = slot_of(&app);
        let ends = |ended: &dyn Fn(&Option<Vec<Ask>>) -> bool| {
            let until = Instant::now() + Duration::from_secs(20);
            while !ended(&slot.links.asked.lock()) {
                assert!(Instant::now() < until, "the reader's claim is stuck");
                std::thread::yield_now();
            }
        };
        let open = |link: &str| {
            app.queue_urls([link.to_owned()]);
            app.pump();
        };
        while slot.refreshing.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        slot.crashes.store(true, Ordering::Relaxed);
        let stalled = slot.loaded.lock();
        open("https://one.test/");
        ends(&|asked| asked.as_ref().is_some_and(Vec::is_empty));
        open("https://meanwhile.test/");
        drop(stalled);
        ends(&|asked| asked.is_none());
        assert!(!slot.crashes.load(Ordering::Relaxed), "the reader crashed");
        open("https://next.test/");
        for _ in 0..12 {
            ends(&|asked| asked.is_none());
            app.poll_parked();
            app.pump();
        }
        assert!(!app.links_wait_on_hooks());
        let state = app.store().snapshot();
        for link in ["one", "meanwhile", "next"] {
            let url = format!("https://{link}.test/");
            let opened = state.tabs.values().filter(|tab| tab.url == url).count();
            assert_eq!(opened, 1, "{url}");
        }
    }

    #[test]
    fn a_reader_that_ends_normally_leaves_the_next_readers_links_alone() {
        let links = LinkReads::default();
        let reader = Reader(&links);
        *links.asked.lock() = Some(vec![(oneshot::channel().0, std::thread::current())]);
        drop(reader);
        assert_eq!(links.asked.lock().as_ref().map(Vec::len), Some(1));
    }
}
