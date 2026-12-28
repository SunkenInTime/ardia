use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use ardia_engine::{EngineEvent, MockBrowserEngine};
use ardia_state::Action;
use ardia_state::settings::SettingsPatch;
use futures::channel::oneshot::Sender;

use crate::close_warnings::{WarningAnswer, WarningCaptureGuard};
use crate::coordinator::tests::{
    plain_app, quitting_app, setup_rejected_update, system_quit_attempt, terminate_attempts,
};
use crate::coordinator::{AppCoordinator, ShellEffect};

const STEPS_IN_AN_ORDER: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    AsksAgain,
    Cancels,
    GivesUp,
    Reads,
    LosesEvents,
    SaysYes,
    SaysNo,
    HoldEnds,
}

const STEPS: [Step; 8] = [
    Step::AsksAgain,
    Step::Cancels,
    Step::GivesUp,
    Step::Reads,
    Step::LosesEvents,
    Step::SaysYes,
    Step::SaysNo,
    Step::HoldEnds,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    AboutDownloads,
    AboutDownloadsWithARejectedUpdate,
    BeforeEveryQuit,
}

struct Question {
    id: u64,
    series: u64,
    reply: Option<Sender<WarningAnswer>>,
}

type Wrong = BTreeMap<&'static str, (usize, String)>;

struct Quits<'a> {
    app: Arc<AppCoordinator>,
    mock: Arc<MockBrowserEngine>,
    warnings: WarningCaptureGuard,
    _update: Option<tempfile::TempDir>,
    newest: u64,
    series: u64,
    open: Option<u64>,
    question: Option<Question>,
    agreed: Option<u64>,
    declined: Option<u64>,
    accepted: bool,
    answered: usize,
    context: String,
    wrong: &'a mut Wrong,
}

impl<'a> Quits<'a> {
    fn asked(asked: Asked, context: String, wrong: &'a mut Wrong) -> Self {
        let rejected = asked == Asked::AboutDownloadsWithARejectedUpdate;
        let warnings = WarningCaptureGuard::new();
        let (app, mock) = if asked == Asked::BeforeEveryQuit {
            let (app, mock) = plain_app();
            app.dispatch_action(Action::UpdateSettings {
                patch: SettingsPatch::new().set("warnBeforeQuitting", true),
                from_sync: false,
            })
            .unwrap();
            app.take_effects();
            (app, mock)
        } else {
            quitting_app()
        };
        let mut quits = Self {
            app,
            mock,
            warnings,
            _update: rejected.then(|| setup_rejected_update(false)),
            newest: 0,
            series: 0,
            open: None,
            question: None,
            agreed: None,
            declined: None,
            accepted: false,
            answered: 0,
            context,
            wrong,
        };
        quits.take(Step::AsksAgain);
        quits.take(Step::Reads);
        assert!(quits.question.is_some(), "the first request asks");
        quits
    }

    fn blame(&mut self, what: &'static str) {
        let found = self.wrong.entry(what);
        found.or_insert_with(|| (0, self.context.clone())).0 += 1;
    }

    fn answer(&mut self, yes: bool) {
        let Some(question) = self.question.take() else {
            return;
        };
        if self.open.is_some() && question.series == self.series {
            let kept = if yes {
                &mut self.agreed
            } else {
                &mut self.declined
            };
            *kept = Some(question.series);
        }
        match question.reply {
            Some(reply) => {
                let answer = WarningAnswer {
                    confirmed: yes,
                    suppressed: false,
                    dismissed: false,
                };
                reply.send(answer).unwrap();
                self.app.poll_parked();
            }
            None if yes => self.app.quit_with_downloads_confirmed(question.id),
            None => self.app.quit_with_downloads_declined(question.id),
        }
    }

    fn take(&mut self, step: Step) {
        match step {
            Step::AsksAgain => {
                self.newest += 1;
                self.series += u64::from(self.open.is_none());
                self.open = Some(self.newest);
                let newest = self.newest.to_string();
                self.mock
                    .emit(system_quit_attempt("terminateRequested", &newest));
            }
            Step::Cancels => {
                self.open = None;
                self.accepted = false;
                self.mock.emit(EngineEvent::QuitCancelled);
            }
            Step::GivesUp => {
                if let Some(open) = self.open.take() {
                    let open = open.to_string();
                    self.mock
                        .emit(system_quit_attempt("terminateUnanswered", &open));
                }
            }
            Step::Reads => {
                self.app.pump();
            }
            Step::LosesEvents => {
                drop(self.app.feed.take_counted());
                self.app.resync();
            }
            Step::SaysYes => self.answer(true),
            Step::SaysNo => self.answer(false),
            Step::HoldEnds => {
                let held = self.app.quit_attempt.lock().map(|open| open.id);
                if let Some(id) = held {
                    let past = Instant::now() + crate::updater::REJECTED_UPDATE_HOLD;
                    self.app.check_update_hold(id, past);
                }
            }
        }
        self.app.poll_parked();
        self.see_answers();
        self.see_questions();
    }

    fn see_answers(&mut self) {
        let answers = terminate_attempts(&self.mock);
        for (yes, attempt) in &answers[self.answered..] {
            let open = self.open.take().map(|open| open.to_string());
            if *attempt != open {
                self.blame("an answer named a request that wasn't open");
            }
            let given = if *yes { self.agreed } else { self.declined };
            if given != Some(self.series) && !(*yes && self.accepted) {
                self.blame("an answer nobody gave");
            }
            self.accepted |= *yes;
        }
        self.answered = answers.len();
    }

    fn see_questions(&mut self) {
        let mut asked = Vec::new();
        for effect in self.app.take_effects() {
            match effect {
                ShellEffect::ConfirmQuitWithDownloads { attempt, .. } => {
                    asked.push((attempt, None))
                }
                ShellEffect::DismissQuitQuestion { attempt } => {
                    asked.retain(|(id, _)| *id != attempt);
                    self.question.take_if(|question| question.id == attempt);
                }
                _ => {}
            }
        }
        while let Some(reply) = self.warnings.take_reply() {
            let id = self.app.quit_attempt.lock().map_or(0, |open| open.id);
            asked.push((id, Some(reply)));
        }
        for (id, reply) in asked {
            if self.question.is_some() {
                self.blame("two questions at once");
            }
            if self.open.is_none() {
                self.blame("a question about a quit that was over");
            } else if self.agreed == Some(self.series) || self.accepted {
                self.blame("asked again after a yes");
            } else if self.declined == Some(self.series) {
                self.blame("asked again after a no");
            }
            self.question = Some(Question {
                id,
                series: self.series,
                reply,
            });
        }
    }

    fn ends(&mut self) {
        for step in [Step::HoldEnds, Step::Reads, Step::Reads, Step::HoldEnds] {
            self.take(step);
        }
        if self.open.is_some() != self.question.is_some() {
            self.blame("an open request was neither asked about nor answered");
        }
        if self.app.holds_system_quit() != self.question.is_some() {
            self.blame("the app held a quit it didn't ask about");
        }
        if self.app.is_shutting_down() != self.accepted {
            self.blame("the app quit without a yes or stayed after one");
        }
    }
}

fn every_order_asked(asked: Asked) {
    let orders = STEPS.len().pow(STEPS_IN_AN_ORDER);
    let mut wrong = Wrong::new();
    for number in 0..orders {
        let order: Vec<Step> = (0..STEPS_IN_AN_ORDER)
            .map(|nth| STEPS[number / STEPS.len().pow(nth) % STEPS.len()])
            .collect();
        let mut quits = Quits::asked(asked, format!("{order:?}"), &mut wrong);
        for step in order {
            quits.take(step);
        }
        quits.ends();
    }
    let found: Vec<String> = wrong
        .iter()
        .map(|(what, (count, first))| format!("  {what}: {count}, such as {first}"))
        .collect();
    let report = format!("{asked:?}, {orders} orders:\n{}", found.join("\n"));
    println!("{report}");
    assert!(wrong.is_empty(), "{report}");
}

#[test]
fn an_answer_about_downloads_counts_for_every_repeat_in_every_order() {
    every_order_asked(Asked::AboutDownloads);
}

#[test]
fn a_yes_that_waits_for_a_rejected_update_counts_for_every_repeat_in_every_order() {
    every_order_asked(Asked::AboutDownloadsWithARejectedUpdate);
}

#[test]
fn an_answer_to_the_quit_warning_counts_for_every_repeat_in_every_order() {
    every_order_asked(Asked::BeforeEveryQuit);
}
