use super::super::*;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const NOW: Millis = 1_795_624_452_665;

thread_local! {
    static MONOTONIC: Cell<f64> = const { Cell::new(0.0) };
}

#[derive(Default)]
struct Folder {
    files: RefCell<Vec<(String, String)>>,
    fails: Cell<bool>,
}

impl Transport for Folder {
    fn write(&self, _: &str, payload: &str) -> Result<String, TransportError> {
        if self.fails.get() {
            return Err(TransportError::Failed("disk full".into()));
        }
        let mut files = self.files.borrow_mut();
        let id = format!("f{}", files.len());
        files.push((id.clone(), payload.to_owned()));
        Ok(id)
    }

    fn read(&self, _: &str, known: &[String]) -> Result<Listing, TransportError> {
        let files = self.files.borrow();
        let new = files.iter().filter(|(id, _)| !known.contains(id));
        Ok(Listing {
            files: new.cloned().collect(),
            present: files.iter().map(|(id, _)| id.clone()).collect(),
            ..Listing::default()
        })
    }

    fn remove(&self, _: &str, _: &[String]) -> Result<(), TransportError> {
        Ok(())
    }
}

#[derive(Default)]
struct Browser {
    revision: Cell<u64>,
    title: Cell<u8>,
    refuses: Cell<bool>,
    memory: Cell<u64>,
    extracts: Cell<usize>,
}

struct Tabs {
    browser: Rc<Browser>,
    settles: bool,
}

impl Adapter for Tabs {
    fn prefix(&self) -> &str {
        "tab:"
    }

    fn session_backed(&self) -> bool {
        true
    }

    fn settles_from(&self, _: &ExtractContext) -> Option<String> {
        let inputs = (self.browser.revision.get(), self.browser.memory.get());
        self.settles.then(|| format!("{inputs:?}"))
    }

    fn extract(&mut self, cx: &ExtractContext) -> Option<Extraction> {
        self.browser.extracts.set(self.browser.extracts.get() + 1);
        let folder = cx.remote("folder:1").cloned().unwrap_or_default();
        let seen = cx.state().records_with("folder:").len();
        let title = self.browser.title.get();
        if cx.base("tab:1") != Some(json!([title, folder, seen])) {
            self.browser.memory.set(self.browser.memory.get() + 1);
        }
        let values = [("tab:1".to_owned(), json!([title, folder, seen]))];
        Some(Extraction::of(values.into_iter().collect()))
    }

    fn apply(
        &mut self,
        visible: &IndexMap<String, Value>,
        _: &IndexSet<String>,
        _: &ApplyRecords,
    ) -> bool {
        if self.browser.refuses.get() {
            return false;
        }
        if let Some(title) = visible.get("tab:1").and_then(|v| v[0].as_u64()) {
            self.browser.title.set(title as u8);
            self.browser.revision.set(self.browser.revision.get() + 1);
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Nothing,
    Retitle,
    TabArrives,
    FolderArrives,
    VisitArrives,
    FolderGoes,
    Refuses,
    WriteFails,
    Restart,
    Rebase,
}

const STEPS: [Step; 10] = [
    Step::Nothing,
    Step::Retitle,
    Step::TabArrives,
    Step::FolderArrives,
    Step::VisitArrives,
    Step::FolderGoes,
    Step::Refuses,
    Step::WriteFails,
    Step::Restart,
    Step::Rebase,
];

struct World {
    folder: Folder,
    browser: Rc<Browser>,
    state: ScopeState,
    clock: Clock,
    settles: bool,
    arrived: u64,
    cycles: u32,
}

impl World {
    fn new(settles: bool) -> World {
        World {
            folder: Folder::default(),
            browser: Rc::default(),
            state: ScopeState::default(),
            clock: Clock::with_now("here", None, || NOW),
            settles,
            arrived: 0,
            cycles: 0,
        }
    }

    fn arrives(&mut self, key: &str, v: Value) {
        self.arrived += 1;
        let log = LogFile {
            v: 1,
            kind: "log".into(),
            device: "there".into(),
            seq: self.arrived,
            at: NOW,
            ops: vec![Op {
                k: key.into(),
                h: crate::format_hlc(NOW + self.arrived as i64, 0, "there"),
                v,
            }],
        };
        let id = format!("there{}", self.arrived);
        let mut files = self.folder.files.borrow_mut();
        files.push((id, log_payload(&log)));
    }

    fn take(&mut self, step: Step) -> String {
        self.cycles += 1;
        MONOTONIC.set(f64::from(self.cycles) * 15_000.0);
        self.folder.fails.set(step == Step::WriteFails);
        self.browser.refuses.set(step == Step::Refuses);
        match step {
            Step::Retitle | Step::WriteFails => {
                let browser = &self.browser;
                browser.title.set(browser.title.get().wrapping_add(1));
                browser.revision.set(browser.revision.get() + 1);
            }
            Step::TabArrives | Step::Refuses => self.arrives("tab:1", json!([99, null, 0])),
            Step::FolderArrives => self.arrives("folder:1", json!(self.arrived)),
            Step::FolderGoes => self.arrives("folder:1", Value::Null),
            Step::VisitArrives => self.arrives("h:1", json!(self.arrived)),
            Step::Restart => {
                self.state = ScopeState::from_value(&self.state.to_value()).unwrap();
            }
            Step::Rebase => start_rebase(&mut self.state, None),
            Step::Nothing => {}
        }
        let tabs = Tabs {
            browser: self.browser.clone(),
            settles: self.settles,
        };
        let result = sync_scope(SyncScopeArgs {
            scope: "s",
            state: &mut self.state,
            transport: &self.folder,
            adapters: &mut [Box::new(tabs) as Box<dyn Adapter>],
            clock: &mut self.clock,
            device: "here",
            now: &|| NOW,
            options: ScopeOptions {
                launch: "one".into(),
                monotonic: || MONOTONIC.get(),
                through_sleep: &|| 0,
                ..ScopeOptions::default()
            },
        });
        let title = self.browser.title.get();
        let files = self.folder.files.borrow();
        format!("{result:?} {title} {} {files:?}", self.state.to_value())
    }
}

#[test]
fn every_order_of_steps_ends_as_if_nothing_was_skipped() {
    let mut skipped = 0;
    for number in 0..STEPS.len().pow(4) {
        let order = (0..4).map(|i| STEPS[number / STEPS.len().pow(i) % STEPS.len()]);
        let (mut settles, mut always) = (World::new(true), World::new(false));
        let mut taken = vec![Step::Nothing, Step::Nothing];
        for _ in 0..2 {
            settles.take(Step::Nothing);
            always.take(Step::Nothing);
        }
        for step in order.chain([Step::Nothing]) {
            taken.push(step);
            assert_eq!(settles.take(step), always.take(step), "{taken:?}");
        }
        skipped += always.browser.extracts.get() - settles.browser.extracts.get();
    }
    assert!(skipped > 0);
}

#[test]
fn a_settled_adapter_extracts_again_only_after_a_change() {
    let mut world = World::new(true);
    let mut extracts = |step| {
        let before = world.browser.extracts.get();
        world.take(step);
        world.browser.extracts.get() - before
    };
    for _ in 0..3 {
        extracts(Step::Nothing);
    }
    assert_eq!([(); 3].map(|()| extracts(Step::Nothing)), [0, 0, 0]);
    for step in [
        Step::Retitle,
        Step::FolderArrives,
        Step::VisitArrives,
        Step::Rebase,
    ] {
        assert!(extracts(step) > 0, "{step:?}");
        extracts(Step::Nothing);
        extracts(Step::Nothing);
        assert_eq!(extracts(Step::Nothing), 0, "after {step:?}");
    }
}

#[test]
fn whatever_waits_keeps_an_adapter_from_being_skipped() {
    let settled = || {
        let mut world = World::new(true);
        for _ in 0..4 {
            world.take(Step::Nothing);
        }
        world
    };
    let op = Op {
        k: "x:1".into(),
        h: crate::format_hlc(NOW, 0, "here"),
        v: json!(1),
    };
    let queued = op.clone();
    let log = LogFile {
        v: 1,
        kind: "log".into(),
        device: "here".into(),
        seq: 9,
        at: NOW,
        ops: vec![op],
    };
    type Wait = Box<dyn Fn(&mut ScopeState)>;
    let waits: [Wait; 7] = [
        Box::new(move |state| state.outbox.push(queued.clone())),
        Box::new(move |state| state.journal = Some(vec![log.clone()])),
        Box::new(|state| state.unapplied.push("tab:1".into())),
        Box::new(|state| start_rebase(state, None)),
        Box::new(|state| state.joined = false),
        Box::new(|state| {
            let refused = json!({
                "id": 1, "p": "tab:", "l": "one", "at": NOW, "f": 1, "done": 60_000.0, "k": {"tab:1": [null, "[9]"]},
            });
            state.applying = crate::apply_batches::batch_of(&refused).map(|batch| vec![batch]);
            assert!(state.applying.is_some());
        }),
        Box::new(|state| state.put_base("x:1", "1".into())),
    ];
    for (i, wait) in waits.iter().enumerate() {
        let mut world = settled();
        let before = world.browser.extracts.get();
        wait(&mut world.state);
        world.take(Step::Nothing);
        assert!(world.browser.extracts.get() > before, "waiting case {i}");
        for _ in 0..4 {
            world.take(Step::Nothing);
        }
        let before = world.browser.extracts.get();
        world.take(Step::Nothing);
        assert_eq!(world.browser.extracts.get(), before, "after case {i}");
    }
}
