use std::collections::{BTreeMap, VecDeque};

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

type LastPage = Option<(CommandSeq, String)>;

#[derive(Clone, Debug)]
enum Told {
    Started(LastPage),
    Acked(CommandSeq),
    Committed(String),
    Resynced(CommandSeq, LastPage),
}

#[derive(Clone, Copy, Debug)]
enum Turn {
    Load,
    FollowLink,
    Work,
    Overflow,
    Crash,
    Poll,
}

#[derive(Default)]
struct World {
    pages: Pages,
    engine: u64,
    known_engine: u64,
    seq: u64,
    acked: u64,
    names: u32,
    queue: VecDeque<(u64, String)>,
    told: Vec<Told>,
    last_page: LastPage,
    open: Option<String>,
    on_newest_load: bool,
    wanted: String,
    seen: String,
}

impl World {
    fn settled() -> Self {
        let mut world = Self::default();
        world.take(Turn::Load);
        world.settle();
        world
    }

    fn name(&mut self, kind: &str) -> String {
        self.names += 1;
        format!("https://a/{kind}/{}", self.names)
    }

    fn flush(&mut self) {
        let reaches_the_engine = self.engine == self.known_engine;
        let (seq, queue) = (&mut self.seq, &mut self.queue);
        let flushed = self.pages.flush(|command| {
            *seq += 1;
            if reaches_the_engine && let Command::Navigate { url, .. } = command {
                queue.push_back((*seq, url));
            }
            Ok(CommandSeq(*seq))
        });
        assert!(flushed.is_ok());
    }

    fn commit(&mut self, url: String) {
        self.open = Some(url.clone());
        self.last_page = Some((CommandSeq(self.acked), url.clone()));
        self.told.push(Told::Committed(url));
    }

    fn recover(&mut self, page: LastPage) -> Option<String> {
        let (acked, url) = page?;
        assert!(self.pages.committed_after(Some(acked), tab(1), &url));
        Some(url)
    }

    fn take(&mut self, turn: Turn) {
        match turn {
            Turn::Load => {
                self.wanted = self.name("load");
                self.on_newest_load = false;
                assert_eq!(self.pages.load(tab(1), self.wanted.clone()), Ok(()));
                self.flush();
            }
            Turn::FollowLink => {
                if self.open.is_some() {
                    let url = self.name("link");
                    if self.on_newest_load {
                        self.wanted = url.clone();
                    }
                    self.commit(url);
                }
            }
            Turn::Work => {
                if let Some((seq, url)) = self.queue.pop_front() {
                    self.acked = seq;
                    self.told.push(Told::Acked(CommandSeq(seq)));
                    self.on_newest_load = url == self.wanted;
                    self.commit(url);
                }
            }
            Turn::Overflow => {
                if self
                    .told
                    .pop_if(|told| !matches!(told, Told::Started(_)))
                    .is_some()
                {
                    let resync = Told::Resynced(CommandSeq(self.acked), self.last_page.clone());
                    self.told.push(resync);
                }
            }
            Turn::Crash => {
                self.engine += 1;
                self.acked = 0;
                self.queue.clear();
                self.open = None;
                self.on_newest_load = false;
                self.told = vec![Told::Started(self.last_page.clone())];
            }
            Turn::Poll => {
                for told in std::mem::take(&mut self.told) {
                    match told {
                        Told::Started(page) => {
                            self.known_engine = self.engine;
                            self.recover(page);
                            self.pages.replay();
                        }
                        Told::Acked(seq) => self.pages.acknowledged(seq),
                        Told::Committed(url) => {
                            assert!(self.pages.committed(tab(1), &url));
                            self.seen = url;
                        }
                        Told::Resynced(acked, page) => {
                            self.pages.acknowledged(acked);
                            if let Some(url) = self.recover(page) {
                                self.seen = url;
                            }
                        }
                    }
                }
                self.flush();
            }
        }
    }

    fn settle(&mut self) {
        self.take(Turn::Poll);
        while !self.queue.is_empty() {
            self.take(Turn::Work);
        }
        self.take(Turn::Poll);
    }
}

#[test]
fn every_six_turn_sequence_ends_on_the_page_the_user_was_last_on() {
    let turns = [
        Turn::Load,
        Turn::FollowLink,
        Turn::Work,
        Turn::Overflow,
        Turn::Crash,
        Turn::Poll,
    ];
    for walk in 0..turns.len().pow(6) {
        let mut world = World::settled();
        let mut taken = Vec::new();
        let mut rest = walk;
        for _ in 0..6 {
            let turn = turns[rest % turns.len()];
            rest /= turns.len();
            taken.push(turn);
            world.take(turn);
        }
        world.settle();
        assert_eq!(world.open.as_ref(), Some(&world.wanted), "after {taken:?}");
        assert_eq!(world.seen, world.wanted, "after {taken:?}");

        world.take(Turn::Crash);
        world.settle();
        assert_eq!(
            world.open.as_ref(),
            Some(&world.wanted),
            "a crash went back after {taken:?}"
        );
    }
}
