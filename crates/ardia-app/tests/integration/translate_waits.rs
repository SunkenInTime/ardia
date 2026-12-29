use std::sync::atomic::Ordering;

use ardia_state::TabId;
use ardia_state::actions::Action;
use ardia_ui::site::SiteAnswer;
use ardia_ui::{HostCommand, UiHost as _};
use futures::channel::oneshot;

use super::{CHECKS, GAP, Harness, Model, Page};

const TARGETS: [&str; 6] = ["en", "de", "es", "it", "pt", "nl"];
const PAGE: &str = "https://lemonde.fr/";
const OTHER: &str = "https://lemonde.fr/autre";
const STEPS: usize = 5;

pub struct Held {
    target: Option<String>,
    release: oneshot::Sender<()>,
}

pub fn held_if_asked(model: &Model, target: Option<&str>) -> Option<oneshot::Receiver<()>> {
    if !model.holds_answers.load(Ordering::SeqCst) {
        return None;
    }
    let (release, released) = oneshot::channel();
    model.held.lock().push(Held {
        target: target.map(str::to_owned),
        release,
    });
    Some(released)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Ask,
    AnswerOldest,
    AnswerNewest,
    Downloaded,
    Pass,
    TimeIsUp,
    Leave,
    Return,
    Reload,
    Never,
    AllowAgain,
    ShowOriginal,
}

const ALL: [Step; 12] = [
    Step::Ask,
    Step::AnswerOldest,
    Step::AnswerNewest,
    Step::Downloaded,
    Step::Pass,
    Step::TimeIsUp,
    Step::Leave,
    Step::Return,
    Step::Reload,
    Step::Never,
    Step::AllowAgain,
    Step::ShowOriginal,
];

#[derive(Clone, Default)]
struct Expected {
    asked: usize,
    wanted: Option<usize>,
    waits_since: Option<u64>,
    now: u64,
    downloaded: bool,
    away: bool,
    never: bool,
    held: Vec<Option<usize>>,
}

impl Expected {
    fn possible(&self, step: Step) -> bool {
        match step {
            Step::AnswerOldest => !self.held.is_empty(),
            Step::AnswerNewest => self.held.len() > 1,
            Step::Downloaded => !self.downloaded,
            Step::Leave => !self.away,
            Step::Return => self.away,
            Step::Never => !self.never,
            Step::AllowAgain => self.never,
            Step::Ask | Step::Pass | Step::TimeIsUp | Step::Reload | Step::ShowOriginal => true,
        }
    }

    fn take(&mut self, step: Step) {
        match step {
            Step::Ask => {
                self.asked += 1;
                self.wanted = Some(self.asked);
                self.waits_since = None;
            }
            Step::AnswerOldest | Step::AnswerNewest => {
                let at = if step == Step::AnswerOldest {
                    0
                } else {
                    self.held.len() - 1
                };
                if self.held[at] == Some(self.asked) {
                    self.waits_since = match self.waits_since {
                        _ if self.downloaded => None,
                        None => Some(self.now),
                        since => since,
                    };
                }
            }
            Step::Downloaded => self.downloaded = true,
            Step::Pass => self.now += GAP,
            Step::TimeIsUp => self.now += GAP * CHECKS,
            Step::Leave => (self.away, self.wanted) = (true, None),
            Step::Return => (self.away, self.wanted) = (false, None),
            Step::Reload => {}
            Step::ShowOriginal => self.wanted = None,
            Step::Never => (self.never, self.wanted) = (true, None),
            Step::AllowAgain => self.never = false,
        }
        if self
            .waits_since
            .is_some_and(|since| self.now >= since + GAP * CHECKS)
        {
            self.wanted = None;
        }
    }
}

struct Run<'a, P: Fn(u64)> {
    h: &'a Harness,
    pass: &'a P,
    tab: TabId,
}

impl<P: Fn(u64)> Run<'_, P> {
    fn answer(&self, answer: SiteAnswer) {
        self.h
            .app
            .send(HostCommand::SiteAnswer(self.tab.clone(), answer));
        self.h.pump();
    }

    fn release(&self, newest: bool) {
        let held = {
            let mut all = self.h.model.held.lock();
            let at = if newest { all.len() - 1 } else { 0 };
            all.remove(at)
        };
        let _ = held.release.send(());
        self.h.pump();
    }

    fn take(&self, step: Step, asked: usize) {
        let model = &self.h.model;
        match step {
            Step::Ask => self.answer(SiteAnswer::TranslateTo(TARGETS[asked - 1].to_owned())),
            Step::AnswerOldest => self.release(false),
            Step::AnswerNewest => self.release(true),
            Step::Downloaded => model.downloading.store(false, Ordering::SeqCst),
            Step::Pass => (self.pass)(GAP),
            Step::TimeIsUp => (self.pass)(GAP * CHECKS),
            Step::Leave => self.h.moved_to(&self.tab, OTHER),
            Step::Return => self.h.moved_to(&self.tab, PAGE),
            Step::Reload => {
                self.h.loading(&self.tab, true);
                self.h.loaded(&self.tab);
            }
            Step::Never => self.answer(SiteAnswer::NeverTranslate(true)),
            Step::AllowAgain => self.answer(SiteAnswer::NeverTranslate(false)),
            Step::ShowOriginal => self.answer(SiteAnswer::ShowOriginal),
        }
    }

    fn waiting_answers(&self) -> Vec<Option<usize>> {
        let held = self.h.model.held.lock();
        let number = |target: &str| TARGETS.iter().position(|known| *known == target).unwrap() + 1;
        held.iter()
            .map(|held| held.target.as_deref().map(number))
            .collect()
    }

    fn started(&self) -> bool {
        !self.h.page.lock().applied.is_empty()
    }

    fn started_for(&self) -> Option<String> {
        let applied = self.h.page.lock().applied.clone();
        let text = applied.first()?.1.clone()?;
        Some(text[1..text.find(']')?].to_owned())
    }
}

fn follow<P: Fn(u64)>(h: &Harness, pass: &P, steps: &[Step]) -> Option<Expected> {
    h.model.held.lock().clear();
    h.model.opened.lock().clear();
    h.model.downloading.store(true, Ordering::SeqCst);
    *h.page.lock() = Page {
        lang: "fr",
        parts: vec![super::FRENCH.repeat(30)],
        ..Page::default()
    };
    let tab = h.open(PAGE);
    h.loaded(&tab);
    let run = Run { h, pass, tab };
    let mut expected = Expected::default();
    let mut over = false;
    let check = |expected: &mut Expected, step: Step, over: &mut bool| {
        expected.take(step);
        run.take(step, expected.asked);
        expected.held = run.waiting_answers();
        if !*over && run.started() {
            assert!(
                expected.wanted.is_some() && expected.downloaded,
                "{steps:?}: {step:?} started a translation nobody waits for"
            );
            assert_eq!(
                run.started_for().as_deref(),
                expected.wanted.map(|asked| TARGETS[asked - 1]),
                "{steps:?}: {step:?} started an older request"
            );
            *over = true;
        }
    };
    for step in steps {
        check(&mut expected, *step, &mut over);
        if over {
            break;
        }
    }
    let reached = (!over).then(|| expected.clone());
    if let Some(reached) = &reached {
        if !expected.downloaded {
            check(&mut expected, Step::Downloaded, &mut over);
        }
        for _ in 0..2 {
            while !over && !expected.held.is_empty() {
                check(&mut expected, Step::AnswerOldest, &mut over);
            }
            if !over {
                check(&mut expected, Step::Pass, &mut over);
            }
        }
        while !over && !expected.held.is_empty() {
            check(&mut expected, Step::AnswerOldest, &mut over);
        }
        assert_eq!(
            over,
            reached.wanted.is_some(),
            "{steps:?}: {}",
            if over { "started" } else { "never started" }
        );
    }
    if expected.never {
        run.answer(SiteAnswer::NeverTranslate(false));
    }
    h.app
        .dispatch_action(Action::CloseTabs {
            tabs: vec![run.tab.clone()],
            last_closes_window: false,
        })
        .unwrap();
    h.pump();
    reached
}

fn explore<P: Fn(u64)>(h: &Harness, pass: &P, steps: &mut Vec<Step>, tried: &mut usize) {
    let reached = follow(h, pass, steps);
    *tried += 1;
    let Some(reached) = reached.filter(|_| steps.len() < STEPS) else {
        return;
    };
    for next in ALL.into_iter().filter(|next| reached.possible(*next)) {
        steps.push(next);
        explore(h, pass, steps, tried);
        steps.pop();
    }
}

#[test]
fn no_order_of_events_starts_a_translation_nobody_waits_for_or_loses_one_somebody_does() {
    let mut tried = 0;
    std::thread::scope(|scope| {
        let parts: Vec<_> = ALL
            .into_iter()
            .map(|second| {
                scope.spawn(move || {
                    let h = Harness::new(false);
                    let pass = h.hold_clock();
                    h.model.holds_answers.store(true, Ordering::SeqCst);
                    let first = follow(&h, &pass, &[Step::Ask]).expect("it waits");
                    let mut tried = 1;
                    if first.possible(second) {
                        explore(&h, &pass, &mut vec![Step::Ask, second], &mut tried);
                    }
                    tried
                })
            })
            .collect();
        for part in parts {
            tried += part.join().unwrap();
        }
    });
    eprintln!("{tried} orders tried");
    assert!(tried > 3000, "only {tried} orders were tried");
}
