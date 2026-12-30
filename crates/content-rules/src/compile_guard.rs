use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::turns::replace_file;

pub const MARKER_FILE: &str = "compiling.json";
pub const MOST_UNFINISHED_ATTEMPTS: u32 = 2;
pub const GAVE_UP: &str = "WebKit content rules stopped compiling after the last attempts quit Ardia. Turn off some filter lists to try again.";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileMarker {
    pub key: String,
    pub attempts: u32,
}

pub fn next_attempt(earlier: Option<&CompileMarker>, key: &str) -> Option<CompileMarker> {
    let attempts = earlier
        .filter(|marker| marker.key == key)
        .map_or(0, |marker| marker.attempts);
    (attempts < MOST_UNFINISHED_ATTEMPTS).then(|| CompileMarker {
        key: key.to_owned(),
        attempts: attempts + 1,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    Mark(CompileMarker),
    Marked,
    GiveUp,
}

#[derive(Clone, Debug, Default)]
pub struct Guard {
    earlier: Option<CompileMarker>,
    compiling: Option<String>,
}

impl Guard {
    pub fn new(earlier: Option<CompileMarker>) -> Self {
        Self {
            earlier,
            compiling: None,
        }
    }

    pub fn start(&mut self, key: &str) -> Start {
        if self.compiling(key) {
            return Start::Marked;
        }
        let Some(attempt) = next_attempt(self.earlier.as_ref(), key) else {
            return Start::GiveUp;
        };
        self.earlier = Some(attempt.clone());
        self.compiling = Some(key.to_owned());
        Start::Mark(attempt)
    }

    pub fn renamed(&mut self, old: &str, key: &str) {
        if let Some(earlier) = self.earlier.as_mut().filter(|earlier| earlier.key == old) {
            key.clone_into(&mut earlier.key);
        }
    }

    pub fn compiling(&self, key: &str) -> bool {
        self.compiling.as_deref() == Some(key)
    }

    pub fn ended(&mut self, key: &str) -> bool {
        let compiled = self.compiling(key);
        if compiled {
            self.finished(key);
        }
        compiled
    }

    pub fn finished(&mut self, key: &str) -> bool {
        self.compiling.take_if(|compiling| compiling == key);
        self.earlier.take_if(|earlier| earlier.key == key).is_some()
    }
}

pub fn read(base: &Path) -> Option<CompileMarker> {
    std::fs::read(base.join(MARKER_FILE))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
}

pub fn write(base: &Path, marker: Option<&CompileMarker>) -> io::Result<()> {
    let data = marker.map(serde_json::to_vec).transpose()?;
    replace_file(base, MARKER_FILE, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_key_gets_its_first_attempt() {
        let first = next_attempt(None, "k").expect("first attempt");
        assert_eq!(first.attempts, 1);
        let other = CompileMarker {
            key: "old".into(),
            attempts: MOST_UNFINISHED_ATTEMPTS,
        };
        assert_eq!(next_attempt(Some(&other), "k"), Some(first));
    }

    #[test]
    fn attempts_under_the_old_name_count_and_end_under_the_new_one() {
        let earlier = |attempts| {
            Some(CompileMarker {
                key: "old".into(),
                attempts,
            })
        };
        let mut guard = Guard::new(earlier(MOST_UNFINISHED_ATTEMPTS));
        guard.renamed("another", "new");
        assert!(!guard.finished("new"));
        guard.renamed("old", "new");
        assert_eq!(guard.start("new"), Start::GiveUp);
        let mut loaded = Guard::new(earlier(1));
        loaded.renamed("old", "new");
        assert!(loaded.finished("new"));
    }

    #[test]
    fn a_key_that_kept_quitting_mid_compile_is_not_compiled_again() {
        let first = next_attempt(None, "k").expect("first attempt");
        let second = next_attempt(Some(&first), "k").expect("one retry");
        assert_eq!(second.attempts, 2);
        assert_eq!(next_attempt(Some(&second), "k"), None);
    }

    #[test]
    fn one_run_marks_a_key_once_however_many_lists_it_compiles() {
        let first = next_attempt(None, "k").expect("first attempt");
        let mut guard = Guard::default();
        assert_eq!(guard.start("k"), Start::Mark(first.clone()));
        assert_eq!(guard.start("k"), Start::Marked);
        assert!(guard.compiling("k") && !guard.compiling("other"));
        let mut relaunched = Guard::new(Some(first));
        assert!(!relaunched.compiling("k"));
        assert!(matches!(relaunched.start("k"), Start::Mark(again) if again.attempts == 2));
    }

    #[test]
    fn a_key_that_kept_crashing_stays_given_up_until_it_compiles() {
        let crashed = CompileMarker {
            key: "k".into(),
            attempts: MOST_UNFINISHED_ATTEMPTS,
        };
        let mut guard = Guard::new(Some(crashed));
        assert_eq!(guard.start("k"), Start::GiveUp);
        assert_eq!(guard.start("k"), Start::GiveUp);
        guard.finished("other");
        assert_eq!(guard.start("k"), Start::GiveUp);
        guard.finished("k");
        assert!(matches!(guard.start("k"), Start::Mark(fresh) if fresh.attempts == 1));
    }

    #[derive(Clone, Copy, Debug)]
    enum Step {
        AppCompiles(usize),
        RulesLoad(usize),
        RefusedOrHelperEnds(usize),
        QuitsOrCrashes,
    }

    #[derive(Clone)]
    struct Seen {
        guard: Guard,
        disk: Option<CompileMarker>,
        unfinished: [u32; 2],
    }

    impl Seen {
        fn name(&self) -> String {
            format!("{:?} {:?} {:?}", self.guard, self.disk, self.unfinished)
        }

        fn forget(&mut self, key: usize) {
            let name = ["a", "b"][key];
            self.disk.take_if(|marker| marker.key == name);
            self.unfinished[key] = 0;
        }

        fn take(&mut self, step: Step) {
            match step {
                Step::AppCompiles(key) => {
                    let name = ["a", "b"][key];
                    let running = self.guard.compiling(name);
                    match self.guard.start(name) {
                        Start::Marked => assert!(running),
                        Start::GiveUp => {
                            assert!(!running);
                            assert_eq!(self.unfinished[key], MOST_UNFINISHED_ATTEMPTS);
                        }
                        Start::Mark(marker) => {
                            assert!(!running && self.guard.compiling(name));
                            self.unfinished[key] += 1;
                            self.unfinished[1 - key] = 0;
                            assert_eq!(marker.attempts, self.unfinished[key]);
                            assert!(marker.attempts <= MOST_UNFINISHED_ATTEMPTS);
                            self.disk = Some(marker);
                        }
                    }
                }
                Step::RulesLoad(key) => {
                    let name = ["a", "b"][key];
                    let marked = self.disk.as_ref().is_some_and(|marker| marker.key == name);
                    assert_eq!(self.guard.finished(name), marked);
                    self.forget(key);
                }
                Step::RefusedOrHelperEnds(key) => {
                    let name = ["a", "b"][key];
                    let (compiled, before) = (self.guard.compiling(name), self.name());
                    assert_eq!(self.guard.ended(name), compiled);
                    if compiled {
                        self.forget(key);
                    } else {
                        assert_eq!(self.name(), before);
                    }
                }
                Step::QuitsOrCrashes => self.guard = Guard::new(self.disk.clone()),
            }
            assert_eq!(self.guard.earlier, self.disk);
        }
    }

    #[test]
    fn every_order_of_compiles_ends_and_restarts_stays_within_the_limit() {
        let steps = [
            Step::AppCompiles(0),
            Step::AppCompiles(1),
            Step::RulesLoad(0),
            Step::RulesLoad(1),
            Step::RefusedOrHelperEnds(0),
            Step::RefusedOrHelperEnds(1),
            Step::QuitsOrCrashes,
        ];
        let first = Seen {
            guard: Guard::default(),
            disk: None,
            unfinished: [0; 2],
        };
        let mut known = std::collections::BTreeSet::from([first.name()]);
        let mut open = vec![first];
        while let Some(state) = open.pop() {
            for step in steps {
                let mut next = state.clone();
                next.take(step);
                if known.insert(next.name()) {
                    open.push(next);
                }
            }
        }
        assert_eq!(known.len(), 9, "{known:#?}");
    }

    #[test]
    fn markers_survive_a_relaunch_until_they_are_removed() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(read(dir.path()), None);
        let marker = next_attempt(None, "k").expect("first attempt");
        write(dir.path(), Some(&marker)).expect("saved");
        assert_eq!(read(dir.path()), Some(marker));
        write(dir.path(), None).expect("removed");
        assert_eq!(read(dir.path()), None);
        write(dir.path(), None).expect("already gone");
    }
}
