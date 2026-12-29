use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Settle {
    quiet: Duration,
    longest: Duration,
    seen: BTreeMap<String, (Instant, Instant)>,
}

impl Settle {
    pub fn new(quiet: Duration, longest: Duration) -> Settle {
        Settle {
            quiet,
            longest: longest.max(quiet),
            seen: BTreeMap::new(),
        }
    }

    pub fn note(&mut self, id: &str, now: Instant) {
        self.seen
            .entry(id.to_owned())
            .and_modify(|(_, last)| *last = now)
            .or_insert((now, now));
    }

    fn ready(&self, first: Instant, last: Instant, now: Instant) -> bool {
        now.saturating_duration_since(last) >= self.quiet
            || now.saturating_duration_since(first) >= self.longest
    }

    pub fn due(&mut self, now: Instant) -> Vec<String> {
        let due: Vec<String> = self
            .seen
            .iter()
            .filter(|(_, (first, last))| self.ready(*first, *last, now))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &due {
            self.seen.remove(id);
        }
        due
    }

    pub fn next_check(&self, now: Instant) -> Option<Duration> {
        self.seen
            .values()
            .map(|(first, last)| {
                let quiet_at = *last + self.quiet;
                let forced_at = *first + self.longest;
                quiet_at.min(forced_at).saturating_duration_since(now)
            })
            .min()
    }

    pub fn forget(&mut self, id: &str) {
        self.seen.remove(id);
    }

    pub fn waiting(&self) -> usize {
        self.seen.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: Duration = Duration::from_millis(20);
    const LONGEST: Duration = Duration::from_millis(120);

    #[test]
    fn a_burst_settles_once_after_the_quiet_window() {
        let start = Instant::now();
        let mut settle = Settle::new(QUIET, LONGEST);
        settle.note("p", start);
        settle.note("p", start + Duration::from_millis(5));
        settle.note("p", start + Duration::from_millis(12));
        assert!(settle.due(start + Duration::from_millis(25)).is_empty());
        assert_eq!(
            settle.next_check(start + Duration::from_millis(25)),
            Some(Duration::from_millis(7))
        );
        assert_eq!(settle.due(start + Duration::from_millis(32)), vec!["p"]);
        assert!(settle.due(start + Duration::from_millis(200)).is_empty());
        assert_eq!(settle.next_check(start), None);
    }

    #[test]
    fn a_plugin_saved_continuously_still_reloads_within_the_longest_wait() {
        let start = Instant::now();
        let mut settle = Settle::new(QUIET, LONGEST);
        let mut at = start;
        while at < start + LONGEST {
            settle.note("p", at);
            at += Duration::from_millis(10);
        }
        assert_eq!(settle.due(start + LONGEST), vec!["p"]);
    }

    #[test]
    fn plugins_settle_independently_and_can_be_forgotten() {
        let start = Instant::now();
        let mut settle = Settle::new(QUIET, LONGEST);
        settle.note("a", start);
        settle.note("b", start + Duration::from_millis(15));
        settle.note("c", start);
        settle.forget("c");
        assert_eq!(settle.waiting(), 2);
        assert_eq!(settle.due(start + Duration::from_millis(21)), vec!["a"]);
        assert_eq!(settle.due(start + Duration::from_millis(36)), vec!["b"]);
    }
}
