use std::cell::{Cell, RefCell};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use ardia_ui::host_data::ImportPlan;
use ardia_ui::import::QuietPart;

use crate::import_readers::pulse::Pulse;

const NAMED_AFTER: Duration = Duration::from_secs(10);
const GIVE_UP_AFTER: Duration = Duration::from_secs(60);
const LEAST_PATIENCE: Duration = Duration::from_secs(2);
const A_PERSON_ANSWERS: Duration = Duration::from_secs(5 * 60);
const LOOK_EVERY: Duration = Duration::from_millis(50);
const MOST_BETWEEN_LOOKS: Duration = Duration::from_secs(1);

pub(crate) const NO_ANSWER: &str = "It didn't answer in time";

pub(crate) struct Part {
    title: &'static str,
    kinds: &'static [&'static str],
    limit: Duration,
    shrinks: bool,
}

pub(crate) const fn data(title: &'static str, kinds: &'static [&'static str]) -> Part {
    Part {
        title,
        kinds,
        limit: GIVE_UP_AFTER,
        shrinks: true,
    }
}

const fn asked(title: &'static str, kinds: &'static [&'static str], limit: Duration) -> Part {
    Part {
        title,
        kinds,
        limit,
        shrinks: false,
    }
}

pub(crate) const BOOKMARKS: Part = data("Bookmarks", &["bookmarks"]);
pub(crate) const HISTORY: Part = data("History", &["history"]);
pub(crate) const TABS: Part = data("Tabs", &["tabs"]);
pub(crate) const PASSWORDS: Part = data("Passwords", &["passwords"]);
pub(crate) const COOKIES: Part = data("Cookies", &["cookies"]);
pub(crate) const AUTOFILL: Part = data("Addresses and cards", &["autofill"]);
pub(crate) const EXTENSIONS: Part = data("Extensions", &["extensions"]);
pub(crate) const LINK_RULES: Part = data("Air Traffic Control", &["linkRules"]);
pub(crate) const ARCHIVE: Part = data("Archived tabs", &["archive"]);
pub(crate) const SIDEBAR: Part = data("Sidebar", &["tabs", "spaces", "pinnedTabs", "favorites"]);
pub(crate) const ICONS: Part = data("Site icons", &[]);
pub(crate) const SEARCH_ENGINE: Part = data("Search engine", &[]);
pub(crate) const PROFILES: Part = data("Profiles", &[]);
const NEEDS_ARC_SPACES: [&str; 6] = [
    "tabs",
    "spaces",
    "pinnedTabs",
    "favorites",
    "linkRules",
    "archive",
];
pub(crate) const ARC_FOLDER: Part = data("Profiles", &NEEDS_ARC_SPACES);
pub(crate) const ARC_SIDEBAR: Part = data("Sidebar", &NEEDS_ARC_SPACES);
pub(crate) const DIA_PROFILES: Part = data("Profiles", &["tabs", "pinnedTabs"]);
pub(crate) const DIA_APP: Part = asked("Tabs", &["tabs", "pinnedTabs"], GIVE_UP_AFTER);
pub(crate) const KEY: Part = asked("Encryption key", &[], A_PERSON_ANSWERS);

impl Part {
    fn patience(&self, misses: u32) -> Duration {
        if self.shrinks {
            (self.limit / 2u32.saturating_pow(misses)).max(LEAST_PATIENCE)
        } else {
            self.limit
        }
    }
}

#[derive(Clone)]
pub(crate) enum Waits {
    Real,
    #[cfg(test)]
    ByHand(Arc<Hand>),
}

impl Waits {
    fn look_every(&self) -> Duration {
        match self {
            Waits::Real => LOOK_EVERY,
            #[cfg(test)]
            Waits::ByHand(_) => Duration::from_millis(1),
        }
    }

    fn passed(&self, looked: &mut Instant) -> Duration {
        match self {
            Waits::Real => {
                let now = Instant::now();
                let passed = now.duration_since(std::mem::replace(looked, now));
                passed.min(MOST_BETWEEN_LOOKS)
            }
            #[cfg(test)]
            Waits::ByHand(hand) => hand.look(),
        }
    }
}

pub(crate) struct Patience<'a> {
    cancel: &'a AtomicBool,
    waits: Waits,
    tell: &'a dyn Fn(Option<QuietPart>),
    named: Cell<Option<&'static str>>,
    misses: Cell<u32>,
    gave_up: Cell<bool>,
    unanswered: RefCell<Vec<&'static str>>,
}

impl<'a> Patience<'a> {
    pub(crate) fn new(
        cancel: &'a AtomicBool,
        waits: Waits,
        tell: &'a dyn Fn(Option<QuietPart>),
    ) -> Self {
        Patience {
            cancel,
            waits,
            tell,
            named: Cell::new(None),
            misses: Cell::new(0),
            gave_up: Cell::new(false),
            unanswered: RefCell::default(),
        }
    }

    pub(crate) fn unheard(cancel: &'a AtomicBool) -> Self {
        Patience::new(cancel, Waits::Real, &|_| {})
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub(crate) fn gave_up(&self) -> bool {
        self.gave_up.get()
    }

    pub(super) fn take_unanswered(&self, plan: &ImportPlan) -> Vec<&'static str> {
        let mut kinds = self.unanswered.take();
        kinds.retain(|kind| plan.file.is_some() || super::wants(plan, kind));
        if !kinds.is_empty() {
            self.gave_up.set(true);
        }
        kinds
    }

    pub(super) fn stop_naming(&self) {
        if self.named.take().is_some() {
            (self.tell)(None);
        }
    }

    fn name(&self, part: &Part) {
        if self.named.replace(Some(part.title)) != Some(part.title) {
            (self.tell)(Some(QuietPart {
                title: part.title,
                key: part.title == KEY.title,
            }));
        }
    }

    pub(crate) fn if_there<T: Send + 'static>(
        &self,
        part: &Part,
        at: &Path,
        there: impl Fn(&Path, &str) -> bool + Send + 'static,
        read: impl FnOnce(&Path, &AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Option<Result<T, String>> {
        let at = at.to_path_buf();
        let kind = part.kinds.first().copied().unwrap_or_default();
        self.part(part, move |stop| {
            super::if_present(|| there(&at, kind), || read(&at, stop))
        })
        .flatten()
    }

    pub(crate) fn part<T: Send + 'static>(
        &self,
        part: &Part,
        read: impl FnOnce(&AtomicBool) -> T + Send + 'static,
    ) -> Option<T> {
        if self.cancelled() {
            return None;
        }
        let found = self.wait_for(part, read);
        if found.is_none() && !self.cancelled() {
            ardia_telemetry::counts::count("import_parts_unanswered");
            if part.kinds.is_empty() {
                self.gave_up.set(true);
            }
            self.unanswered.borrow_mut().extend(part.kinds);
        }
        found
    }

    fn wait_for<T: Send + 'static>(
        &self,
        part: &Part,
        read: impl FnOnce(&AtomicBool) -> T + Send + 'static,
    ) -> Option<T> {
        #[cfg(test)]
        let read = stood_in(self.waits.clone(), part.title, read);
        let pulse = Arc::new(Pulse::default());
        let own = Arc::clone(&pulse);
        let (answer, answers) = channel();
        let carried = crate::counted::carried();
        let spawned = std::thread::Builder::new()
            .name("ardia-import-part".into())
            .spawn(move || {
                let _counting = carried.enter();
                let found = own.during(|| read(own.stop_flag()));
                let _ = answer.send(found);
            });
        if let Err(problem) = spawned {
            log::warn!("a part of the import couldn't start: {problem}");
            return None;
        }
        let limit = part.patience(self.misses.get());
        let named_after = NAMED_AFTER.min(limit / 2);
        let mut quiet = Duration::ZERO;
        let mut looked = Instant::now();
        let mut heard = pulse.beats();
        loop {
            match answers.recv_timeout(self.waits.look_every()) {
                Ok(found) => {
                    self.misses.set(0);
                    self.stop_naming();
                    return Some(found);
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.stop_naming();
                    return None;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.cancelled() {
                pulse.stop();
                return None;
            }
            quiet += self.waits.passed(&mut looked);
            let beats = pulse.beats();
            if std::mem::replace(&mut heard, beats) != beats {
                quiet = Duration::ZERO;
                self.stop_naming();
            }
            if quiet >= named_after {
                self.name(part);
            }
            if quiet >= limit {
                pulse.stop();
                self.stop_naming();
                self.misses.set(self.misses.get() + u32::from(part.shrinks));
                return None;
            }
        }
    }
}

#[cfg(test)]
type StandIn = Box<dyn Fn(&Hand, &'static str, &mut dyn FnMut()) + Send + Sync>;

#[cfg(test)]
pub(crate) struct Hand {
    passing: parking_lot::Mutex<Duration>,
    looks: parking_lot::Mutex<usize>,
    looked: parking_lot::Condvar,
    stand_in: StandIn,
}

#[cfg(test)]
impl Hand {
    pub(crate) fn waits(
        stand_in: impl Fn(&Hand, &'static str, &mut dyn FnMut()) + Send + Sync + 'static,
    ) -> Waits {
        Waits::ByHand(Arc::new(Hand {
            passing: parking_lot::Mutex::default(),
            looks: parking_lot::Mutex::new(0),
            looked: parking_lot::Condvar::new(),
            stand_in: Box::new(stand_in),
        }))
    }

    fn look(&self) -> Duration {
        let passed = std::mem::take(&mut *self.passing.lock());
        *self.looks.lock() += 1;
        self.looked.notify_all();
        passed
    }

    pub(crate) fn pass(&self, time: Duration) {
        *self.passing.lock() += time;
        let mut looks = self.looks.lock();
        let seen = *looks + 2;
        while *looks < seen && !crate::import_readers::pulse::stopped() {
            self.looked.wait_for(&mut looks, Duration::from_millis(1));
        }
    }

    pub(crate) fn never_answer(&self) {
        while !crate::import_readers::pulse::stopped() {
            self.pass(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
fn stood_in<T: Send + 'static>(
    waits: Waits,
    title: &'static str,
    read: impl FnOnce(&AtomicBool) -> T + Send + 'static,
) -> impl FnOnce(&AtomicBool) -> T + Send + 'static {
    use crate::import_readers::sqlite::{staging_root, with_staging_root};
    let staging = staging_root();
    move |stop: &AtomicBool| {
        let read = move || match waits {
            Waits::Real => read(stop),
            Waits::ByHand(hand) => {
                let (mut read, mut found) = (Some(read), None);
                (hand.stand_in)(&hand, title, &mut || {
                    found = read.take().map(|read| read(stop));
                });
                found.unwrap_or_else(|| std::panic::resume_unwind(Box::new("never read")))
            }
        };
        match staging {
            Some(root) => with_staging_root(&root, read),
            None => read(),
        }
    }
}
