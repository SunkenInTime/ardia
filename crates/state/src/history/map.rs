use super::History;
use indexmap::IndexMap;
use std::collections::HashSet;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryMap {
    seen: IndexMap<String, Arc<History>>,
    recalled: IndexMap<String, Arc<History>>,
    settled: HashSet<String>,
    since_wipe: IndexMap<String, Arc<History>>,
}

impl Deref for HistoryMap {
    type Target = IndexMap<String, Arc<History>>;

    fn deref(&self) -> &Self::Target {
        &self.seen
    }
}

impl DerefMut for HistoryMap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.seen
    }
}

impl HistoryMap {
    pub fn suggested(&self, engine: &str) -> Option<&Arc<History>> {
        self.recalled.get(engine).or_else(|| self.seen.get(engine))
    }

    pub fn settled(&self, engine: &str) -> Option<&Arc<History>> {
        self.settled.get(engine)?;
        let since_wipe = self.since_wipe.get(engine);
        since_wipe.or_else(|| self.suggested(engine))
    }

    pub fn wiped(&mut self, engine: String) {
        self.recalled.shift_remove(&engine);
        self.settled.insert(engine.clone());
        self.since_wipe.insert(engine, Arc::default());
    }

    pub fn load(&mut self, engine: String, history: Arc<History>) {
        self.recalled.shift_remove(&engine);
        self.settled.insert(engine.clone());
        self.seen.insert(engine, history);
    }

    pub fn recall(&mut self, engine: &str, mut recalled: History) {
        if !self.settled.insert(engine.to_owned()) {
            return;
        }
        let seen = self.seen.get(engine).cloned().unwrap_or_default();
        for entry in seen.entries().filter(|e| e.visits > 0) {
            recalled.record_visits(
                &entry.url,
                &entry.title,
                entry.favicon.as_deref(),
                entry.last_visit,
                |row| {
                    row.visits = row.visits.saturating_add(entry.visits);
                    row.earlier_visit = super::earliest([row.earlier_visit, entry.earlier_visit]);
                    if entry.visit_times.is_empty() {
                        row.visit_times.push(entry.last_visit);
                    } else {
                        row.visit_times.extend_from_slice(&entry.visit_times);
                    }
                },
            );
        }
        self.recalled.insert(engine.to_owned(), Arc::new(recalled));
    }

    pub fn edit<T>(&mut self, engine: String, change: impl Fn(&mut History) -> T) {
        for copies in [&mut self.recalled, &mut self.since_wipe] {
            if let Some(copy) = copies.get_mut(&engine) {
                change(Arc::make_mut(copy));
            }
        }
        change(Arc::make_mut(self.seen.entry(engine).or_default()));
    }

    pub fn forget<T>(&mut self, engine: String, change: impl Fn(&mut History) -> T) {
        self.settled.insert(engine.clone());
        self.edit(engine, change);
    }

    pub fn drop_engine(&mut self, engine: &str) {
        self.seen.shift_remove(engine);
        self.recalled.shift_remove(engine);
        self.since_wipe.shift_remove(engine);
        self.settled.remove(engine);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGES: [&str; 2] = ["https://a.example/", "https://b.example/"];
    const STEPS: [Step; 7] = [
        Step::Visit(0),
        Step::Visit(1),
        Step::Delete(0),
        Step::Delete(1),
        Step::Clear,
        Step::Recall,
        Step::EngineAnswers,
    ];

    #[derive(Clone, Copy, Debug)]
    enum Step {
        Visit(usize),
        Delete(usize),
        Clear,
        Recall,
        EngineAnswers,
    }

    fn history_of(pages: impl IntoIterator<Item = usize>) -> History {
        let mut history = History::default();
        for page in pages {
            history.record_visit(PAGES[page], "", None, 1);
        }
        history
    }

    fn walk(steps: &[Step]) {
        let mut map = HistoryMap::default();
        let mut touched = [None; 2];
        let (mut recalled, mut answered, mut settled) = (false, false, false);
        for step in steps {
            match *step {
                Step::Visit(page) => {
                    map.edit(String::new(), |h| h.record_visit(PAGES[page], "", None, 2));
                    touched[page] = Some(true);
                }
                Step::Delete(page) => {
                    map.forget(String::new(), |h| h.remove(PAGES[page]));
                    touched[page] = Some(false);
                    settled = true;
                }
                Step::Clear => {
                    map.forget(String::new(), History::clear);
                    touched = [Some(false); 2];
                    settled = true;
                }
                Step::Recall => {
                    map.recall("", history_of([0, 1]));
                    recalled |= !settled;
                    settled = true;
                }
                Step::EngineAnswers => {
                    let known = |page: &usize| touched[*page].unwrap_or(*page == 0);
                    let history = history_of((0..2).filter(known));
                    map.load(String::new(), Arc::new(history));
                    answered = true;
                    settled = true;
                }
            }
            for (page, url) in PAGES.into_iter().enumerate() {
                let untouched = if answered { page == 0 } else { recalled };
                let shown = map.suggested("").is_some_and(|h| h.get(url).is_some());
                assert_eq!(shown, touched[page].unwrap_or(untouched), "{url} {steps:?}");
            }
            assert_eq!(map.settled("").is_some(), settled, "{steps:?}");
        }
    }

    #[test]
    fn no_order_of_steps_suggests_a_deleted_page_or_loses_a_visited_one() {
        let count = STEPS.len();
        for pick in 0..count.pow(5) {
            let steps =
                std::array::from_fn::<_, 5, _>(|at| STEPS[pick / count.pow(at as u32) % count]);
            walk(&steps);
        }
    }

    #[test]
    fn after_chromium_wipes_its_history_only_later_visits_are_settled() {
        for pick in 0..7_usize.pow(4) {
            let steps = std::array::from_fn::<_, 4, _>(|at| pick / 7_usize.pow(at as u32) % 7);
            let mut map = HistoryMap::default();
            map.recall("", history_of([0, 1]));
            map.wiped(String::new());
            let mut kept = [false; 2];
            for step in steps {
                match step {
                    0 | 1 => {
                        map.edit(String::new(), |h| h.record_visit(PAGES[step], "", None, 2));
                        kept[step] = true;
                    }
                    2 | 3 => {
                        map.forget(String::new(), |h| h.remove(PAGES[step - 2]));
                        kept[step - 2] = false;
                    }
                    4 => map.recall("", history_of([0, 1])),
                    5 => map.load(String::new(), Arc::new(history_of([0, 1]))),
                    _ => {
                        map.wiped(String::new());
                        kept = [false; 2];
                    }
                }
                let settled = map.settled("").unwrap();
                let settled = PAGES.map(|url| settled.get(url).is_some());
                assert_eq!(settled, kept, "{steps:?}");
            }
        }
    }

    #[test]
    fn visits_from_before_the_recall_add_to_the_last_launchs() {
        let mut map = HistoryMap::default();
        let mut last = history_of([0, 0]);
        last.set_title(PAGES[0], "Kept");
        map.edit(String::new(), |h| h.record_visit(PAGES[0], "", None, 9));
        map.recall("", last);
        let shown = map.suggested("").and_then(|h| h.get(PAGES[0])).unwrap();
        assert_eq!((shown.visits, shown.last_visit), (3, 9));
        assert_eq!(shown.title, "Kept");
        assert_eq!(map.get("").unwrap().get(PAGES[0]).unwrap().visits, 1);
        map.drop_engine("");
        assert_eq!(map, HistoryMap::default());
    }
}
