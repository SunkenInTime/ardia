use super::{EngineEvent, EventBus, OpenPrompts, PromptKey};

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

    pub(super) fn number_quit(&mut self) {
        if self.quit_attempt().is_none() {
            self.quit_series += 1;
        }
    }
}

impl EventBus {
    pub fn open_quit_series(&self) -> Option<(Option<String>, u64)> {
        let ledger = self.inner.ledger.lock();
        Some((ledger.quit_attempt()?, ledger.quit_series))
    }

    pub fn open_quit_of_series(&self, series: u64) -> Option<Option<String>> {
        let (newest, open) = self.open_quit_series()?;
        (open == series).then_some(newest)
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

    fn ask(bus: &EventBus, attempt: &str) -> u64 {
        bus.publish(quit("terminateRequested", attempt));
        let (newest, series) = bus.open_quit_series().expect("a quit is open");
        assert_eq!(newest.as_deref(), Some(attempt));
        series
    }

    #[test]
    fn requests_share_a_number_while_the_quit_they_replace_is_open() {
        let bus = EventBus::new();
        assert_eq!(bus.open_quit_series(), None);
        let first = ask(&bus, "1");
        assert_eq!(ask(&bus, "2"), first);
        assert_eq!(ask(&bus, "3"), first);
        let newest_of = |series: u64| bus.open_quit_of_series(series).flatten();
        assert_eq!(newest_of(first).as_deref(), Some("3"));
        assert_eq!(newest_of(first + 1), None);

        bus.publish(quit("terminateUnanswered", "2"));
        assert_eq!(newest_of(first).as_deref(), Some("3"), "2 was replaced");
        type Ending = fn(&EventBus);
        let endings: [Ending; 4] = [
            |bus| bus.publish(EngineEvent::QuitCancelled),
            |bus| {
                let newest = bus.open_quit_attempt().flatten().unwrap();
                bus.publish(quit("terminateUnanswered", &newest));
            },
            |bus| {
                let (_, request) = bus.open_quit().unwrap();
                assert!(bus.settle_quit(request), "the app answered it");
            },
            |bus| drop(bus.settle_prompt(&PromptKey::Terminate).unwrap()),
        ];
        let mut before = first;
        for ending in endings {
            ending(&bus);
            assert_eq!(bus.open_quit_series(), None);
            assert_eq!(newest_of(before), None);
            let next = ask(&bus, "3");
            assert_ne!(next, before, "a quit of its own, even with the same id");
            assert_eq!(newest_of(before), None);
            assert_eq!(newest_of(next).as_deref(), Some("3"));
            before = next;
        }
    }

    #[test]
    fn a_quit_keeps_its_number_however_often_it_is_repeated() {
        let bus = EventBus::new();
        let series = ask(&bus, "0");
        for attempt in 1..=10_000 {
            assert_eq!(ask(&bus, &attempt.to_string()), series);
        }
        assert_eq!(
            bus.open_quit_of_series(series).flatten().as_deref(),
            Some("10000")
        );
        bus.publish(EngineEvent::QuitCancelled);
        assert_ne!(ask(&bus, "10001"), series);
        assert_eq!(bus.open_quit_of_series(series), None);
    }
}
