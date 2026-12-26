use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

const FIRST_PAUSE: Duration = Duration::from_millis(crate::CYCLE_MS);
const LONGEST_PAUSE: Duration = Duration::from_secs(2 * 60);
const FORGOTTEN_AFTER: Duration = LONGEST_PAUSE.saturating_mul(2);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Request {
    at: Instant,
    pause: Duration,
}

#[derive(Default)]
struct Asked {
    files: HashMap<PathBuf, Request>,
    cleaned: Option<Instant>,
}

impl Asked {
    fn next_request(&mut self, path: &Path, now: Instant) -> Option<(Option<Request>, Request)> {
        let since = |at: Instant| now.saturating_duration_since(at);
        let known = self.files.get(path).copied();
        let before = known.filter(|known| since(known.at) < FORGOTTEN_AFTER);
        let pause = match before {
            Some(known) if since(known.at) < known.pause => return None,
            Some(known) => (known.pause * 2).min(LONGEST_PAUSE),
            None => FIRST_PAUSE,
        };
        if self.cleaned.is_none_or(|at| since(at) >= LONGEST_PAUSE) {
            self.files
                .retain(|_, file| since(file.at) < FORGOTTEN_AFTER);
            self.cleaned = Some(now);
        }
        let request = Request { at: now, pause };
        self.files.insert(path.to_path_buf(), request);
        Some((before, request))
    }

    fn take_back(&mut self, path: &Path, request: Request, before: Option<Request>) {
        if self.files.get(path) != Some(&request) {
            return;
        }
        match before {
            Some(before) => self.files.insert(path.to_path_buf(), before),
            None => self.files.remove(path),
        };
    }
}

#[derive(Default)]
pub(crate) struct Requests(Mutex<Asked>);

impl Requests {
    pub(crate) fn ask(&self, path: &Path, now: Instant, start: impl FnOnce() -> bool) {
        let Some((before, request)) = self.0.lock().next_request(path, now) else {
            return;
        };
        if !start() {
            self.0.lock().take_back(path, request, before);
        }
    }

    pub(crate) fn arrived(&self, path: &Path) {
        self.0.lock().files.remove(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Cloud {
        requests: Requests,
        start: Instant,
        accepts: bool,
        asked: usize,
    }

    impl Cloud {
        fn new() -> Cloud {
            Cloud {
                requests: Requests::default(),
                start: Instant::now(),
                accepts: true,
                asked: 0,
            }
        }

        fn round(&mut self, name: &str, after: Duration) -> usize {
            let before = self.asked;
            self.requests.ask(Path::new(name), self.start + after, || {
                self.asked += 1;
                self.accepts
            });
            self.asked - before
        }
    }

    const ROUND: Duration = FIRST_PAUSE;

    #[test]
    fn a_waiting_file_is_asked_for_less_and_less_often() {
        let mut cloud = Cloud::new();
        let asked: Vec<u32> = (0..=40)
            .filter(|round| cloud.round("a", ROUND * *round) == 1)
            .collect();
        assert_eq!(asked, [0, 1, 3, 7, 15, 23, 31, 39]);
        assert_eq!(cloud.round("b", ROUND * 40), 1, "each file on its own");
        assert_eq!(cloud.round("b", ROUND * 41), 1, "each file on its own");
    }

    #[test]
    fn a_request_the_system_refused_is_made_again_in_the_next_round() {
        let mut cloud = Cloud::new();
        cloud.accepts = false;
        for round in 0..10 {
            assert_eq!(cloud.round("a", ROUND * round), 1);
        }
    }

    #[test]
    fn a_file_that_arrived_and_went_away_again_is_asked_for_at_once() {
        let mut cloud = Cloud::new();
        for round in 0..8 {
            cloud.round("a", ROUND * round);
        }
        assert_eq!(cloud.round("a", ROUND * 8), 0);
        cloud.requests.arrived(Path::new("a"));
        assert_eq!(cloud.round("a", ROUND * 9), 1);
        assert_eq!(cloud.round("a", ROUND * 10), 1);
    }

    #[test]
    fn a_file_that_waits_again_after_a_long_time_starts_over() {
        let mut cloud = Cloud::new();
        for round in 0..8 {
            cloud.round("a", ROUND * round);
        }
        let last = ROUND * 7;
        let asked_at = |cloud: &mut Cloud, after| cloud.round("a", last + after);
        cloud.round("b", last + LONGEST_PAUSE);
        assert_eq!(asked_at(&mut cloud, FORGOTTEN_AFTER), 1);
        assert_eq!(asked_at(&mut cloud, FORGOTTEN_AFTER + ROUND), 1);
    }

    #[test]
    fn a_file_that_arrives_during_its_request_is_not_held_back_later() {
        for accepts in [true, false] {
            let cloud = Cloud::new();
            let (path, requests) = (Path::new("a"), &cloud.requests);
            let mut asked = 0;
            requests.ask(path, cloud.start, || {
                requests.arrived(path);
                accepts
            });
            requests.ask(path, cloud.start + ROUND / 2, || {
                asked += 1;
                true
            });
            assert_eq!(asked, 1, "accepts: {accepts}");
        }
    }

    #[test]
    fn a_refusal_never_takes_back_a_newer_request() {
        let cloud = Cloud::new();
        let (path, requests) = (Path::new("a"), &cloud.requests);
        requests.ask(path, cloud.start, || {
            requests.arrived(path);
            requests.ask(path, cloud.start + ROUND / 2, || true);
            false
        });
        requests.ask(path, cloud.start + ROUND, || panic!("asked too early"));
    }

    #[test]
    fn requests_for_files_that_are_gone_are_forgotten() {
        let mut cloud = Cloud::new();
        for n in 0..1_000 {
            cloud.round(&format!("gone {n}"), Duration::ZERO);
        }
        cloud.round("a", LONGEST_PAUSE * 2);
        assert_eq!(cloud.requests.0.lock().files.len(), 1);
    }
}
