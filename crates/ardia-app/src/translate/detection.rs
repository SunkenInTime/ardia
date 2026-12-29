use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use ardia_engine::EngineEvent;
use ardia_state::TabId;
use serde_json::Value;

use super::native::{LanguageStatus, Translator};
use super::page::PageOp;
use super::{TranslateStage, TranslateState, base_language, translatable_host};
use crate::coordinator::AppCoordinator;

const SAMPLE_CHARS: usize = 3000;
const LEAST_CHARS: usize = 40;
const PLENTY_CHARS: usize = 1000;
const LONGEST_GAP: Duration = Duration::from_secs(30);
const CLOCK_SLACK_MS: f64 = 250.0;

#[derive(Debug, PartialEq)]
struct Sample {
    lang: String,
    parts: Vec<String>,
    active: bool,
    born: Option<f64>,
}

impl Sample {
    fn of(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let mut left = SAMPLE_CHARS;
        let parts = object.get("parts").and_then(Value::as_array);
        Some(Self {
            lang: object
                .get("lang")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .chars()
                .take(20)
                .collect(),
            parts: parts
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|part| {
                    let part: String = part.chars().take(left).collect();
                    left -= part.chars().count();
                    part
                })
                .filter(|part| !part.is_empty())
                .collect(),
            active: object.get("active").and_then(Value::as_bool) == Some(true),
            born: object.get("born").and_then(Value::as_f64),
        })
    }

    fn chars(&self) -> usize {
        self.parts.iter().map(|part| part.chars().count()).sum()
    }

    fn language(&self, translator: &dyn Translator) -> Option<String> {
        (self.chars() >= LEAST_CHARS)
            .then(|| main_language(&self.parts, |text| translator.detect(text)))
            .flatten()
            .or_else(|| (!self.lang.is_empty()).then(|| self.lang.clone()))
    }
}

fn main_language(parts: &[String], detect: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut votes: Vec<(String, usize)> = Vec::new();
    for part in parts {
        let Some(language) = detect(part) else {
            continue;
        };
        let at = votes.iter().position(|(known, _)| *known == language);
        let at = at.unwrap_or_else(|| {
            votes.push((language, 0));
            votes.len() - 1
        });
        votes[at].1 += 1;
        if votes[at].1 * 2 > parts.len() {
            break;
        }
    }
    let most = votes.iter().map(|(_, count)| *count).max();
    votes
        .into_iter()
        .find(|(_, count)| Some(*count) == most)
        .map(|(language, _)| language)
        .or_else(|| (parts.len() > 1).then(|| detect(&parts.concat())).flatten())
}

pub(super) struct PageLanguage {
    pub language: Option<String>,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Load,
    Move,
    SlowLoad,
}

struct Run {
    tab: TabId,
    generation: u64,
    after: After,
    began: f64,
    first: bool,
    seen: Option<Sample>,
}

#[derive(PartialEq, Eq)]
enum Next {
    Ask,
    Stop,
}

struct Checks {
    after: After,
    step: usize,
    again: u32,
}

impl Checks {
    fn new(after: After) -> Self {
        Self {
            after,
            step: 0,
            again: 0,
        }
    }

    fn next(&mut self, seen: usize, moved: impl FnOnce() -> bool) -> Option<Duration> {
        let settled = self.after != After::Move && seen >= PLENTY_CHARS;
        if (settled || self.step == self.gaps().len()) && !self.starts_over(moved) {
            return None;
        }
        let gap = Duration::from_millis(self.gaps()[self.step]) * 2_u32.pow(self.again.min(5));
        self.step += 1;
        Some(gap.min(LONGEST_GAP))
    }

    fn gaps(&self) -> &'static [u64] {
        match self.after {
            After::Load => &[0, 1000, 2000, 5000],
            After::Move => &[1000, 2000],
            After::SlowLoad => &[3000, 5000, 10_000],
        }
    }

    fn starts_over(&mut self, moved: impl FnOnce() -> bool) -> bool {
        if self.after == After::SlowLoad || !moved() {
            return false;
        }
        self.again += u32::from(self.after == After::Move);
        self.after = After::Move;
        self.step = 0;
        true
    }
}

fn shows_another_page(from: &str, to: &str) -> bool {
    let page = |url: &str| {
        let (page, hash) = url.split_once('#').unwrap_or((url, ""));
        let route = hash.starts_with(['/', '!']).then(|| hash.to_owned());
        (page.to_owned(), route)
    };
    page(from) != page(to)
}

impl AppCoordinator {
    pub(super) async fn page_language(self: &Arc<Self>, tab: &TabId) -> Option<PageLanguage> {
        let sample = self.page_sample(tab).await?;
        let translator = self.translator();
        translator.available().then(|| PageLanguage {
            language: sample.language(translator.as_ref()),
            active: sample.active,
        })
    }

    async fn page_sample(self: &Arc<Self>, tab: &TabId) -> Option<Sample> {
        if !self.translate_state(tab).is_idle() {
            self.translate_stage(tab, TranslateStage::Detect);
        }
        let value = self.page_call(tab, PageOp::Sample, &[]).await.ok()??;
        Sample::of(&value)
    }

    pub(crate) fn detect_page_language(self: &Arc<Self>, tab: TabId) {
        self.check_language(tab, After::Load);
    }

    fn check_language(self: &Arc<Self>, tab: TabId, after: After) {
        let mut run = Run {
            generation: self.begin_detection(&tab),
            tab,
            after,
            began: ardia_state::store::now_ms() as f64 - CLOCK_SLACK_MS,
            first: after == After::Load,
            seen: None,
        };
        let (weak, clock) = (Arc::downgrade(self), self.clock());
        self.spawn(async move {
            let mut checks = Checks::new(after);
            while let Some(gap) = weak
                .upgrade()
                .and_then(|me| me.next_check(&run, &mut checks))
            {
                if !gap.is_zero() && clock.sleep("translate", gap).await.is_err() {
                    break;
                }
                let Some(me) = weak.upgrade() else {
                    return;
                };
                if me.check_once(&mut run).await == Next::Stop {
                    break;
                }
            }
            if let Some(me) = weak.upgrade()
                && me.detection_current(&run.tab, run.generation)
            {
                me.bridge.lock().translate.detections.remove(&run.tab);
            }
        });
    }

    fn next_check(&self, run: &Run, checks: &mut Checks) -> Option<Duration> {
        if !self.detection_current(&run.tab, run.generation) {
            return None;
        }
        let chars = run.seen.as_ref().map_or(0, Sample::chars);
        checks.next(chars, || {
            self.bridge
                .lock()
                .translate
                .moved
                .remove(&run.tab)
                .is_some()
        })
    }

    async fn check_once(self: &Arc<Self>, run: &mut Run) -> Next {
        let tab = &run.tab;
        let first = std::mem::take(&mut run.first);
        let current = || self.detection_current(tab, run.generation);
        if !current() || !(first || self.translate_state(tab).is_idle()) {
            return Next::Stop;
        }
        let shown = self.store.snapshot();
        let can = shown
            .tab(tab.as_str())
            .is_some_and(|listed| !translatable_host(&listed.url).is_empty())
            && self.translator().available();
        if !can {
            self.set_translate_state(tab, TranslateState::default());
            return Next::Stop;
        }
        let moves = || self.bridge.lock().translate.moved.get(tab).copied();
        let (before, moves_before) = (self.translate_state(tab), moves());
        let Some(sample) = self.page_sample(tab).await else {
            return Next::Ask;
        };
        if !current() || sample.active {
            return Next::Stop;
        }
        let earlier_page = sample.born.is_none_or(|born| born < run.began);
        if (run.after == After::SlowLoad && earlier_page) || run.seen.as_ref() == Some(&sample) {
            return Next::Ask;
        }
        if let Some(token) = before.token()
            && self.translate_holds(tab, token)
        {
            self.set_translate_state(tab, TranslateState::default());
        }
        let source = self.offered_source(tab, &sample).await;
        if !current() {
            return Next::Stop;
        }
        if moves() != moves_before {
            return Next::Ask;
        }
        self.set_translate_source(tab, source);
        run.seen = Some(sample);
        Next::Ask
    }

    async fn offered_source(&self, tab: &TabId, sample: &Sample) -> Option<String> {
        if self.tab_never_translated(tab) {
            return None;
        }
        let translator = self.translator();
        let source = sample.language(translator.as_ref())?;
        let mine: HashSet<String> = self
            .bridge
            .lock()
            .translate
            .languages()
            .iter()
            .map(|language| base_language(language))
            .collect();
        if mine.contains(&base_language(&source)) {
            return None;
        }
        let status = translator.status(&source, &self.default_target()).await;
        matches!(
            status,
            Ok(LanguageStatus::Installed | LanguageStatus::Supported)
        )
        .then_some(source)
    }

    pub(crate) fn note_translate_event(&self, event: &EngineEvent) {
        let (EngineEvent::LoadingChanged { tab, .. } | EngineEvent::UrlChanged { tab, .. }) = event
        else {
            return;
        };
        let (Some(tab), Some(me)) = (self.state_tab(*tab), self.weak().upgrade()) else {
            return;
        };
        match event {
            EngineEvent::LoadingChanged { loading, .. } => {
                me.translate_loading_changed(&tab, *loading);
            }
            EngineEvent::UrlChanged { url, .. } => me.translate_url_changed(&tab, url),
            _ => {}
        }
    }

    fn translate_loading_changed(self: &Arc<Self>, tab: &TabId, loading: bool) {
        {
            let book = &mut self.bridge.lock().translate;
            book.moved.remove(tab);
            book.worlds.remove(tab);
            if loading {
                book.loading.insert(tab.clone());
            } else {
                book.loading.remove(tab);
                book.watching.remove(tab);
            }
        }
        if !loading {
            self.detect_page_language(tab.clone());
            return;
        }
        self.forget_detected_language(tab);
        self.watch_translated_document(tab.clone());
        if self.translate_state(tab).is_idle() {
            self.check_language(tab.clone(), After::SlowLoad);
        }
    }

    fn translate_url_changed(self: &Arc<Self>, tab: &TabId, url: &str) {
        let shown = self.store.snapshot();
        let elsewhere = shown
            .tab(tab.as_str())
            .is_some_and(|listed| shows_another_page(&listed.url, url));
        let checking = {
            let book = &mut self.bridge.lock().translate;
            if elsewhere {
                book.waiting.remove(tab);
            }
            if !elsewhere || book.loading.contains(tab) {
                return;
            }
            *book.moved.entry(tab.clone()).or_default() += 1;
            book.detections.contains_key(tab)
        };
        if !checking && self.translate_state(tab).is_idle() {
            self.bridge.lock().translate.moved.remove(tab);
            self.check_language(tab.clone(), After::Move);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn waits(after: After, seen: &[usize], mut moved: impl FnMut(usize) -> bool) -> Vec<u64> {
        let mut checks = Checks::new(after);
        let mut out = Vec::new();
        for turn in 0..40 {
            let chars = seen.get(turn).or(seen.last()).copied().unwrap_or(0);
            match checks.next(chars, || moved(turn)) {
                Some(gap) => out.push(gap.as_millis() as u64),
                None => return out,
            }
        }
        out
    }

    #[test]
    fn a_page_is_asked_again_only_until_it_has_enough_text() {
        assert_eq!(waits(After::Load, &[0], |_| false), [0, 1000, 2000, 5000]);
        assert_eq!(waits(After::Load, &[0, 5000], |_| false), [0]);
        assert_eq!(waits(After::Load, &[0, 0, 5000], |_| false), [0, 1000]);
        assert_eq!(waits(After::Move, &[5000], |_| false), [1000, 2000]);
        assert_eq!(waits(After::SlowLoad, &[0], |_| true), [3000, 5000, 10_000]);
    }

    #[test]
    fn a_page_that_keeps_moving_is_asked_less_and_less_often() {
        assert_eq!(
            waits(After::Load, &[0, 5000], |turn| turn == 1),
            [0, 1000, 2000]
        );
        let busy = waits(After::Move, &[5000], |_| true);
        assert_eq!(busy.len(), 40);
        assert_eq!(busy[..6], [1000, 2000, 2000, 4000, 4000, 8000]);
        assert_eq!(busy[12..].iter().min(), Some(&30_000));
    }

    #[test]
    fn most_of_the_page_decides_its_language() {
        let detect = |text: &str| match text {
            "?" => None,
            other => Some(other[..2].to_owned()),
        };
        let main = |parts: &[&str]| {
            let parts: Vec<String> = parts.iter().map(|part| (*part).to_owned()).collect();
            main_language(&parts, detect)
        };
        assert_eq!(main(&["en", "de", "de", "de", "de"]).as_deref(), Some("de"));
        assert_eq!(main(&["de", "en", "en", "en", "de"]).as_deref(), Some("en"));
        assert_eq!(main(&["en", "de"]).as_deref(), Some("en"));
        assert_eq!(main(&["?", "?", "de"]).as_deref(), Some("de"));
        assert_eq!(main(&["fr"]).as_deref(), Some("fr"));
        assert_eq!(main(&["?"]), None);
        assert_eq!(main(&[]), None);
    }

    #[test]
    fn a_sample_is_read_within_its_limit() {
        let long = "ä".repeat(SAMPLE_CHARS);
        let sample = Sample::of(&json!({
            "lang": "de", "parts": ["ab", long, "never read"], "active": false, "born": 5.5
        }))
        .expect("a sample");
        assert_eq!(sample.chars(), SAMPLE_CHARS);
        assert_eq!(sample.parts.len(), 2);
        assert_eq!(sample.born, Some(5.5));
        assert!(Sample::of(&json!("no")).is_none());
    }

    #[test]
    fn only_a_link_within_the_page_stays_on_it() {
        let from = "https://a.example/one";
        assert!(!shows_another_page(from, "https://a.example/one#part"));
        assert!(shows_another_page(from, "https://a.example/two"));
        assert!(shows_another_page(from, "https://a.example/one?page=2"));
        assert!(shows_another_page(from, "https://a.example/one#/two"));
        assert!(shows_another_page(from, "https://a.example/one#!two"));
    }
}
