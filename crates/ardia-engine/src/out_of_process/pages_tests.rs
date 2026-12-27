use std::collections::BTreeMap;

use ardia_engine_ipc::MAX_PAYLOAD_LEN;

use super::*;

type Shown = BTreeMap<u64, (String, Option<u32>)>;

#[derive(Default)]
struct FakeEngine {
    shown: Shown,
    queue: Vec<Command>,
    room: usize,
    seq: u64,
    taken: Vec<Command>,
}

impl FakeEngine {
    fn submit(&mut self, command: Command) -> Result<CommandSeq, BackpressureError> {
        if self.room == 0 {
            return Err(BackpressureError::Full(command));
        }
        self.room -= 1;
        self.seq += 1;
        self.queue.push(command.clone());
        self.taken.push(command);
        Ok(CommandSeq(self.seq))
    }

    fn work(&mut self) {
        for command in self.queue.drain(..) {
            match command {
                Command::Navigate { tab, url } => self.shown.entry(tab).or_default().0 = url,
                Command::Resize { tab, width, .. } => {
                    if let Some(shown) = self.shown.get_mut(&tab) {
                        shown.1 = Some(width);
                    }
                }
                Command::Close { tab } => {
                    self.shown.remove(&tab);
                }
            }
        }
    }
}

fn tab(raw: u64) -> EngineTabId {
    EngineTabId::from_raw(raw).unwrap_or_else(|| unreachable!("tab ids start at 1"))
}

fn resize(raw: u64, width: u32) -> Command {
    Command::Resize {
        tab: raw,
        width,
        height: 480,
        scale_bits: 2.0f32.to_bits(),
    }
}

fn flush(pages: &mut Pages, engine: &mut FakeEngine, room: usize) -> bool {
    engine.room = room;
    pages.flush(|command| engine.submit(command)).is_ok()
}

fn settle(pages: &mut Pages, engine: &mut FakeEngine) {
    assert!(flush(pages, engine, usize::MAX));
    engine.work();
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Load(u64, &'static str),
    Resize(u64, u32),
    Close(u64),
    Crash,
    Flush(usize),
    Work,
}

#[test]
fn every_five_step_sequence_ends_with_the_engine_showing_what_the_shell_wants() {
    let steps = [
        Step::Load(1, "a"),
        Step::Load(1, "b"),
        Step::Load(2, "c"),
        Step::Resize(1, 640),
        Step::Resize(1, 1280),
        Step::Close(1),
        Step::Crash,
        Step::Flush(1),
        Step::Flush(usize::MAX),
        Step::Work,
    ];
    for walk in 0..steps.len().pow(5) {
        let mut pages = Pages::default();
        let mut engine = FakeEngine::default();
        let mut wanted = Shown::from([(1, ("start".to_owned(), None))]);
        assert_eq!(pages.load(tab(1), "start".into()), Ok(()));
        let mut taken = Vec::new();
        let mut rest = walk;
        for _ in 0..5 {
            let step = steps[rest % steps.len()];
            rest /= steps.len();
            taken.push(step);
            match step {
                Step::Load(1, _) if !wanted.contains_key(&1) => {}
                Step::Load(raw, url) => {
                    wanted.entry(raw).or_default().0 = url.into();
                    assert_eq!(pages.load(tab(raw), url.into()), Ok(()));
                }
                Step::Resize(raw, width) => {
                    if let Some(shown) = wanted.get_mut(&raw) {
                        shown.1 = Some(width);
                    }
                    pages.resize(tab(raw), resize(raw, width));
                }
                Step::Close(raw) => {
                    wanted.remove(&raw);
                    pages.close(tab(raw));
                }
                Step::Crash => {
                    engine.shown.clear();
                    pages.replay();
                }
                Step::Flush(room) => {
                    flush(&mut pages, &mut engine, room);
                }
                Step::Work => engine.work(),
            }
        }
        settle(&mut pages, &mut engine);
        assert_eq!(engine.shown, wanted, "after {taken:?}");
        let sent = engine.taken.len();
        settle(&mut pages, &mut engine);
        assert_eq!(engine.taken.len(), sent, "sent twice after {taken:?}");
    }
}

#[test]
fn a_full_queue_keeps_only_the_newest_url_and_size() {
    let mut pages = Pages::default();
    let mut engine = FakeEngine::default();
    for step in 0..100 {
        assert_eq!(pages.load(tab(1), format!("https://a/{step}")), Ok(()));
        pages.resize(tab(1), resize(1, step));
        assert!(!flush(&mut pages, &mut engine, 0));
    }
    settle(&mut pages, &mut engine);
    assert_eq!(engine.taken.len(), 2);
    assert_eq!(engine.shown[&1].0, "https://a/99");
    assert_eq!(engine.shown[&1].1, Some(99));
}

#[test]
fn a_url_too_long_for_a_frame_is_refused_and_the_page_keeps_its_own() {
    let mut pages = Pages::default();
    let mut engine = FakeEngine::default();
    assert_eq!(pages.load(tab(1), "https://a/".into()), Ok(()));
    let endless = "x".repeat(MAX_PAYLOAD_LEN);
    assert!(matches!(
        pages.load(tab(1), endless.clone()),
        Err(EngineError::BadArgument(_))
    ));
    assert!(pages.load(tab(2), endless.clone()).is_err());
    assert!(pages.load(tab(2), " ".into()).is_err());
    assert!(!pages.contains(tab(2)));
    settle(&mut pages, &mut engine);
    pages.acknowledged(CommandSeq(1));
    assert!(pages.committed(tab(1), &endless));
    pages.replay();
    settle(&mut pages, &mut engine);
    assert_eq!(engine.shown[&1].0, "https://a/");
}

#[test]
fn a_replacement_engine_opens_the_page_the_user_was_on() {
    let mut pages = Pages::default();
    let mut engine = FakeEngine::default();
    assert_eq!(pages.load(tab(1), "https://a/".into()), Ok(()));
    settle(&mut pages, &mut engine);
    assert_eq!(pages.load(tab(1), "https://b/".into()), Ok(()));
    settle(&mut pages, &mut engine);

    pages.acknowledged(CommandSeq(1));
    assert!(pages.committed(tab(1), "https://a/"));
    pages.replay();
    settle(&mut pages, &mut engine);
    assert_eq!(engine.shown[&1].0, "https://b/");

    pages.acknowledged(CommandSeq(3));
    assert!(pages.committed(tab(1), "https://b/followed-link"));
    pages.replay();
    settle(&mut pages, &mut engine);
    assert_eq!(engine.shown[&1].0, "https://b/followed-link");
    assert!(!pages.committed(tab(9), "https://a/"));
}

#[test]
fn an_overflow_neither_loses_the_newest_load_nor_stops_following_the_page() {
    let mut pages = Pages::default();
    let mut engine = FakeEngine::default();
    assert_eq!(pages.load(tab(1), "https://a/".into()), Ok(()));
    settle(&mut pages, &mut engine);
    assert_eq!(pages.load(tab(1), "https://b/".into()), Ok(()));
    pages.resize(tab(1), resize(1, 640));
    settle(&mut pages, &mut engine);

    pages.resurface();
    pages.acknowledged(CommandSeq(1));
    assert!(pages.committed(tab(1), "https://a/"));
    pages.replay();
    settle(&mut pages, &mut engine);
    assert_eq!(engine.shown[&1].0, "https://b/");

    pages.resurface();
    settle(&mut pages, &mut engine);
    pages.acknowledged(CommandSeq(engine.seq));
    assert!(pages.committed(tab(1), "https://b/followed-link"));
    pages.replay();
    settle(&mut pages, &mut engine);
    assert_eq!(engine.shown[&1].0, "https://b/followed-link");
}
