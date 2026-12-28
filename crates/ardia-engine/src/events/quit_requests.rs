use super::{EngineEvent, EventBus, OpenPrompts, PromptKey};

const REPLACED_QUITS_KEPT: usize = 64;

impl OpenPrompts {
    pub(super) fn quit_attempt(&self) -> Option<Option<String>> {
        self.open
            .iter()
            .find_map(|(key, event, _, _)| match (key, event) {
                (PromptKey::Terminate, EngineEvent::MenuCommand { arg, .. }) => Some(arg.clone()),
                _ => None,
            })
    }

    pub(super) fn end_quit(&mut self, attempt: Option<&str>) {
        let Some(open) = self.quit_attempt() else {
            return;
        };
        if attempt.is_none() || open.as_deref() == attempt {
            self.settle(&PromptKey::Terminate);
        }
    }

    pub(super) fn note_replaced_quit(&mut self) {
        match self.quit_attempt() {
            Some(replaced) => {
                if self.quits_replaced.len() == REPLACED_QUITS_KEPT {
                    self.quits_replaced.pop_front();
                }
                self.quits_replaced.push_back(replaced);
            }
            None => self.quits_replaced.clear(),
        }
    }
}

impl EventBus {
    pub fn open_quit_repeating(&self, attempt: Option<&str>) -> Option<Option<String>> {
        let ledger = self.inner.ledger.lock();
        let open = ledger.quit_attempt()?;
        let repeats = |earlier: &Option<String>| earlier.as_deref() == attempt;
        (repeats(&open) || ledger.quits_replaced.iter().any(repeats)).then_some(open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quit(command: &str, attempt: &str) -> EngineEvent {
        EngineEvent::MenuCommand {
            command: command.into(),
            arg: Some(attempt.into()),
        }
    }

    #[test]
    fn a_request_repeats_only_the_ones_it_replaced_while_they_were_open() {
        let bus = EventBus::new();
        let ask = |attempt: &str| bus.publish(quit("terminateRequested", attempt));
        let newest_for = |attempt: &str| bus.open_quit_repeating(Some(attempt)).flatten();
        assert_eq!(newest_for("1"), None);
        ask("1");
        assert_eq!(newest_for("1").as_deref(), Some("1"));
        ask("2");
        ask("3");
        for attempt in ["1", "2", "3"] {
            assert_eq!(newest_for(attempt).as_deref(), Some("3"), "{attempt}");
        }
        assert_eq!(newest_for("4"), None);

        let endings = [EngineEvent::QuitCancelled, quit("terminateUnanswered", "3")];
        for (ending, next) in endings.into_iter().zip(["4", "5"]) {
            let before = bus.open_quit_attempt().flatten().unwrap();
            let ending = match ending {
                EngineEvent::MenuCommand { .. } => quit("terminateUnanswered", &before),
                cancelled => cancelled,
            };
            bus.publish(ending);
            assert_eq!(newest_for(&before), None);
            ask(next);
            assert_eq!(newest_for(&before), None, "{next} is a quit of its own");
            assert_eq!(newest_for(next).as_deref(), Some(next));
        }
        let (_, request) = bus.open_quit().unwrap();
        assert!(bus.settle_quit(request), "the app answered it");
        ask("6");
        assert_eq!(newest_for("5"), None);
    }

    #[test]
    fn a_flood_of_requests_keeps_only_the_latest_it_replaced() {
        let bus = EventBus::new();
        let last = REPLACED_QUITS_KEPT + 5;
        for attempt in 0..=last {
            bus.publish(quit("terminateRequested", &attempt.to_string()));
        }
        let repeats = |attempt: usize| {
            bus.open_quit_repeating(Some(&attempt.to_string()))
                .is_some()
        };
        assert!(!repeats(last - REPLACED_QUITS_KEPT - 1));
        assert!((last - REPLACED_QUITS_KEPT..=last).all(repeats));
    }
}
