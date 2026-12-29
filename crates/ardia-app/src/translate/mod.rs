mod detection;
pub mod drain;
pub mod native;
pub mod page;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use ardia_state::omnibox::url::host_of;
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::{Toast, ToastKind};
use ardia_state::{Action, ProfileId, TabId, WindowId};
use ardia_ui::host_data::HostTopics;
use ardia_ui::site::model::{TranslateLanguage, TranslateView};
use futures::channel::oneshot;
use futures::future::LocalBoxFuture;
use serde_json::{Value, json};

use crate::coordinator::AppCoordinator;
use ardia_ui::UiHost as _;
use drain::{DrainPort, DrainStage, PageBatch, Passage, Translated};
use native::{Answered, LANGUAGES_NOT_READY, LanguageStatus, Problem, Translator};
use page::{OTHER_FRAME, PageOp, page_answer, translator_call};

pub const FOLLOW_MS: u64 = 600;
pub const DOCUMENT_POLL_MS: u64 = 250;
pub const PROGRESS_AFTER_MS: u64 = 1200;
pub const LANGUAGE_CHECK_GAP: Duration = Duration::from_secs(2);
pub const LANGUAGE_WAIT: Duration = Duration::from_secs(600);
const NO_ANSWER: &str = "the Mac's translation model didn't answer";
const PAGE_CALL_DEADLINE: Duration = Duration::from_secs(10);
const TOAST_MS: i64 = 4000;
pub const PROGRESS_TOAST_ID: u64 = u64::MAX - 0x7472;
const TRANSLATE_ICON: &str = "translate";
pub const PAGE_MENU_TRANSLATE: &str = "translatePage";
pub const PAGE_MENU_SHOW_ORIGINAL: &str = "showOriginal";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranslateState {
    Idle {
        source: Option<String>,
    },
    Translating {
        source: String,
        target: String,
        token: String,
    },
    Translated {
        source: String,
        target: String,
        token: String,
    },
}

impl Default for TranslateState {
    fn default() -> Self {
        TranslateState::Idle { source: None }
    }
}

impl TranslateState {
    pub fn token(&self) -> Option<&str> {
        match self {
            TranslateState::Idle { .. } => None,
            TranslateState::Translating { token, .. }
            | TranslateState::Translated { token, .. } => Some(token),
        }
    }

    pub fn source(&self) -> Option<&str> {
        match self {
            TranslateState::Idle { source } => source.as_deref(),
            TranslateState::Translating { source, .. }
            | TranslateState::Translated { source, .. } => Some(source),
        }
    }

    pub fn target(&self) -> Option<&str> {
        match self {
            TranslateState::Idle { .. } => None,
            TranslateState::Translating { target, .. }
            | TranslateState::Translated { target, .. } => Some(target),
        }
    }

    pub fn is_idle(&self) -> bool {
        matches!(self, TranslateState::Idle { .. })
    }

    fn idle(&self) -> TranslateState {
        TranslateState::Idle {
            source: self.source().map(str::to_owned),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslateStage {
    Detect,
    Start,
    Collect,
    Model,
    Apply,
    Follow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslateOrigin {
    Button,
    ButtonMenu,
    SiteControls,
    PageMenu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    request: u64,
    on_excluded_site: bool,
}

pub struct TranslateBook {
    translator: Arc<dyn Translator>,
    tabs: HashMap<TabId, TranslateState>,
    stages: HashMap<TabId, TranslateStage>,
    watching: HashMap<TabId, u64>,
    waiting: HashMap<TabId, Asked>,
    detections: HashMap<TabId, u64>,
    generations: u64,
    tokens: u64,
    user_languages: Option<Vec<String>>,
    supported: Option<Vec<String>>,
    loading_supported: bool,
    worlds: HashMap<TabId, i64>,
    loading: HashSet<TabId>,
    moved: HashMap<TabId, u32>,
    progress_owners: HashMap<WindowId, TabId>,
}

impl Default for TranslateBook {
    fn default() -> Self {
        TranslateBook::with(native::system_translator())
    }
}

impl TranslateBook {
    pub fn with(translator: Arc<dyn Translator>) -> Self {
        TranslateBook {
            translator,
            tabs: HashMap::new(),
            stages: HashMap::new(),
            watching: HashMap::new(),
            waiting: HashMap::new(),
            detections: HashMap::new(),
            generations: 0,
            tokens: 0,
            user_languages: None,
            supported: None,
            loading_supported: false,
            worlds: HashMap::new(),
            loading: HashSet::new(),
            moved: HashMap::new(),
            progress_owners: HashMap::new(),
        }
    }

    fn note_progress(&mut self, window: WindowId, tab: TabId) {
        self.progress_owners.insert(window, tab);
    }

    fn take_progress(&mut self, tab: &TabId) -> Vec<WindowId> {
        let mut windows: Vec<WindowId> = self
            .progress_owners
            .iter()
            .filter(|(_, owner)| *owner == tab)
            .map(|(window, _)| window.clone())
            .collect();
        self.progress_owners.retain(|_, owner| owner != tab);
        windows.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        windows
    }

    pub fn state(&self, tab: &TabId) -> TranslateState {
        self.tabs.get(tab).cloned().unwrap_or_default()
    }

    pub fn holds(&self, tab: &TabId, token: &str) -> bool {
        self.tabs.get(tab).and_then(TranslateState::token) == Some(token)
    }

    pub fn crash_context(&self, tab: Option<&TabId>) -> serde_json::Map<String, Value> {
        let state = tab.map(|tab| self.state(tab)).unwrap_or_default();
        let status = match state {
            TranslateState::Idle { .. } => "idle",
            TranslateState::Translating { .. } => "translating",
            TranslateState::Translated { .. } => "translated",
        };
        let stage = (!state.is_idle())
            .then(|| {
                tab.and_then(|tab| self.stages.get(tab))
                    .copied()
                    .map(stage_name)
            })
            .flatten();
        let count =
            |wanted: fn(&TranslateState) -> bool| self.tabs.values().filter(|s| wanted(s)).count();
        serde_json::Map::from_iter([
            ("translate".to_owned(), json!(status)),
            ("translate_stage".to_owned(), json!(stage)),
            (
                "translating_tabs".to_owned(),
                json!(count(|s| matches!(s, TranslateState::Translating { .. }))),
            ),
            (
                "translated_tabs".to_owned(),
                json!(count(|s| matches!(s, TranslateState::Translated { .. }))),
            ),
        ])
    }

    fn set(&mut self, tab: &TabId, next: TranslateState) -> Option<String> {
        let ended = self
            .tabs
            .get(tab)
            .and_then(TranslateState::token)
            .filter(|token| next.token() != Some(*token))
            .map(str::to_owned);
        self.tabs.insert(tab.clone(), next);
        ended
    }

    pub fn forget(&mut self, tab: &TabId) -> Option<String> {
        self.stages.remove(tab);
        self.worlds.remove(tab);
        self.loading.remove(tab);
        self.moved.remove(tab);
        self.watching.remove(tab);
        self.waiting.remove(tab);
        self.detections.remove(tab);
        self.tabs
            .remove(tab)
            .and_then(|state| state.token().map(str::to_owned))
    }

    pub fn forget_missing(&mut self, exists: impl Fn(&TabId) -> bool) -> Vec<String> {
        let gone: HashSet<TabId> = self
            .tabs
            .keys()
            .chain(self.detections.keys())
            .chain(&self.loading)
            .chain(self.waiting.keys())
            .filter(|tab| !exists(tab))
            .cloned()
            .collect();
        gone.iter().filter_map(|tab| self.forget(tab)).collect()
    }

    fn languages(&mut self) -> Vec<String> {
        self.user_languages
            .get_or_insert_with(|| self.translator.user_languages())
            .clone()
    }

    pub fn default_target(&mut self) -> String {
        base_language(self.languages().first().map(String::as_str).unwrap_or("en"))
    }

    fn new_token(&mut self) -> String {
        self.tokens += 1;
        format!(
            "{}-{}",
            ardia_state::ids::to_base36(ardia_state::store::now_ms().max(0) as u64),
            self.tokens
        )
    }
}

pub fn base_language(language: &str) -> String {
    let mut parts = language.split(['-', '_']);
    let lang = parts.next().unwrap_or_default().to_ascii_lowercase();
    if lang == "zh" {
        let second = parts.next().unwrap_or_default().to_ascii_lowercase();
        return if matches!(second.as_str(), "hant" | "tw" | "hk" | "mo") {
            "zh-Hant".to_owned()
        } else {
            "zh-Hans".to_owned()
        };
    }
    lang
}

pub fn translatable_host(url: &str) -> String {
    let lower = url
        .trim_start()
        .get(..8)
        .unwrap_or(url)
        .to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        host_of(url)
    } else {
        String::new()
    }
}

fn list_owner(profile: &ProfileId) -> ProfileId {
    if profile.is_incognito() {
        profile.incognito_original()
    } else {
        profile.clone()
    }
}

pub fn never_translated(
    settings: &ardia_state::settings::Settings,
    profile: &ProfileId,
    url: &str,
) -> bool {
    let host = translatable_host(url);
    !host.is_empty()
        && settings
            .never_translate_sites
            .get(list_owner(profile).as_str())
            .is_some_and(|list| list.contains(&host))
}

pub fn other_languages(
    supported: &[String],
    name: impl Fn(&str) -> String,
    current: Option<&str>,
) -> Vec<TranslateLanguage> {
    let mut best: Vec<(String, String)> = Vec::new();
    for id in supported {
        let key = base_language(id);
        match best.iter_mut().find(|(known, _)| *known == key) {
            Some((_, kept)) if id.len() < kept.len() => *kept = id.clone(),
            Some(_) => {}
            None => best.push((key, id.clone())),
        }
    }
    let mut out: Vec<TranslateLanguage> = best
        .into_iter()
        .map(|(_, id)| TranslateLanguage {
            name: name(&id),
            current: current == Some(id.as_str()),
            id,
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub const TRANSLATE_WORLD: &str = "Ardia Translate";

async fn open_world(
    engine: &dyn ardia_engine::BrowserEngine,
    engine_tab: ardia_engine::EngineTabId,
) -> Option<i64> {
    let tree = engine
        .devtools_call(
            engine_tab,
            "Page.getFrameTree",
            Some(json!({})),
            PAGE_CALL_DEADLINE,
        )
        .await
        .ok()?;
    let frame = tree.pointer("/frameTree/frame/id")?.as_str()?.to_owned();
    let world = engine
        .devtools_call(
            engine_tab,
            "Page.createIsolatedWorld",
            Some(json!({ "frameId": frame, "worldName": TRANSLATE_WORLD, "grantUniveralAccess": false })),
            PAGE_CALL_DEADLINE,
        )
        .await
        .ok()?;
    world.get("executionContextId")?.as_i64()
}

pub fn sleep(duration: Duration) -> oneshot::Receiver<()> {
    crate::counted::sleep_under("translate", duration)
}

pub fn error_text(error: &str) -> String {
    error.trim_end_matches(['.', ' ', '\n']).to_owned()
}

#[derive(Default)]
struct Progress {
    applied: usize,
    unlinked: usize,
    failed: usize,
    packs: usize,
    first_applied_at: Option<Instant>,
    failed_stage: Option<TranslateStage>,
}

pub const TRANSLATE_FINISHED_EVENT: &str = "translate_finished";

#[derive(Clone, Default)]
struct FirstPassWatch {
    progress: Rc<RefCell<Progress>>,
    started: Rc<Cell<Option<Instant>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstPass {
    Done,
    Stopped,
    Failed,
}

pub fn stage_name(stage: TranslateStage) -> &'static str {
    match stage {
        TranslateStage::Detect => "detect",
        TranslateStage::Start => "start",
        TranslateStage::Collect => "collect",
        TranslateStage::Model => "model",
        TranslateStage::Apply => "apply",
        TranslateStage::Follow => "follow",
    }
}

pub fn origin_name(origin: TranslateOrigin) -> &'static str {
    match origin {
        TranslateOrigin::Button => "button",
        TranslateOrigin::ButtonMenu => "button_menu",
        TranslateOrigin::SiteControls => "site_controls",
        TranslateOrigin::PageMenu => "page_menu",
    }
}

fn first_pass_properties(
    outcome: FirstPass,
    started: Instant,
    progress: &Progress,
    origin: TranslateOrigin,
    failed_stage: Option<TranslateStage>,
) -> serde_json::Map<String, Value> {
    let since =
        |at: Instant| u64::try_from(at.duration_since(started).as_millis()).unwrap_or(u64::MAX);
    let mut props = serde_json::Map::new();
    props.insert(
        "outcome".into(),
        json!(match outcome {
            FirstPass::Done => "done",
            FirstPass::Stopped => "stopped",
            FirstPass::Failed => "failed",
        }),
    );
    props.insert("first_pass_ms".into(), json!(since(Instant::now())));
    props.insert(
        "first_text_ms".into(),
        json!(progress.first_applied_at.map(since)),
    );
    props.insert("passages".into(), json!(progress.applied));
    props.insert("unlinked_passages".into(), json!(progress.unlinked));
    props.insert("failed_passages".into(), json!(progress.failed));
    props.insert("packs".into(), json!(progress.packs));
    props.insert("failed_stage".into(), json!(failed_stage.map(stage_name)));
    props.insert("from".into(), json!(origin_name(origin)));
    props
}

fn on_last_try(passages: &[Passage]) -> usize {
    passages
        .iter()
        .filter(|passage| passage.attempt >= drain::PASSAGE_RETRIES)
        .count()
}

pub async fn translate_pack(
    model: Arc<dyn Translator>,
    source: String,
    target: String,
    pack: Vec<Passage>,
    token: String,
    live: impl Fn() -> bool,
) -> Result<(Vec<Translated>, usize, usize), String> {
    let mut failed = 0;
    let blocks: Vec<Vec<String>> = pack
        .iter()
        .map(|passage| {
            passage
                .pieces
                .iter()
                .map(|(_, text)| text.clone())
                .collect()
        })
        .collect();
    let Answered {
        blocks: answers,
        mut problem,
    } = model
        .translate_blocks(&source, &target, blocks, &token)
        .await?;
    if problem == Some(Problem::NotInstalled) && answers.iter().all(Option::is_none) && live() {
        return Err(LANGUAGES_NOT_READY.to_owned());
    }
    let mut out: Vec<Translated> = Vec::new();
    let mut unlinked: Vec<&Passage> = Vec::new();
    for (i, passage) in pack.iter().enumerate() {
        match answers.get(i).cloned().flatten() {
            Some(parts) if parts.len() == passage.pieces.len() => out.extend(
                passage
                    .pieces
                    .iter()
                    .zip(parts)
                    .map(|((id, _), text)| (*id, Some(text))),
            ),
            _ if passage.pieces.len() > 1 && live() => unlinked.push(passage),
            _ => out.extend(passage.pieces.iter().map(|(id, _)| (*id, None))),
        }
    }
    let unlinked_count = unlinked.len();
    if !unlinked.is_empty() {
        let pieces: Vec<&(i64, String)> = unlinked.iter().flat_map(|p| p.pieces.iter()).collect();
        let single = model
            .translate_blocks(
                &source,
                &target,
                pieces.iter().map(|(_, text)| vec![text.clone()]).collect(),
                &token,
            )
            .await;
        let single = match single {
            Ok(single) => {
                problem = single.problem.or(problem);
                single.blocks
            }
            Err(error) => {
                if !out.iter().any(|(_, text)| text.is_some()) {
                    return Err(error);
                }
                pieces.iter().map(|_| None).collect()
            }
        };
        out.extend(pieces.iter().enumerate().map(|(i, (id, _))| {
            (
                *id,
                single
                    .get(i)
                    .cloned()
                    .flatten()
                    .and_then(|parts| parts.into_iter().next()),
            )
        }));
    }
    let answered: HashSet<i64> = out
        .iter()
        .filter(|(_, text)| text.is_some())
        .map(|(id, _)| *id)
        .collect();
    let unanswered: Vec<Passage> = pack
        .iter()
        .filter(|passage| !passage.pieces.iter().any(|(id, _)| answered.contains(id)))
        .cloned()
        .collect();
    if live() {
        failed += on_last_try(&unanswered);
    }
    if live() && unanswered.len() == pack.len() {
        return Err(problem.map_or_else(|| NO_ANSWER.to_owned(), Problem::text));
    }
    Ok((out, unlinked_count, failed))
}

struct PageDrain {
    app: Weak<AppCoordinator>,
    tab: TabId,
    token: String,
    source: String,
    target: String,
    progress: Rc<RefCell<Progress>>,
    on_progress: Option<Box<dyn Fn(usize, usize)>>,
    screen: bool,
}

impl PageDrain {
    fn app(&self) -> Option<Arc<AppCoordinator>> {
        self.app.upgrade()
    }
}

impl DrainPort for PageDrain {
    fn holds(&self) -> bool {
        self.app().is_some_and(|app| {
            app.engine_tab(&self.tab).is_some()
                && app.bridge.lock().translate.holds(&self.tab, &self.token)
        })
    }

    fn next(&self, max_chars: usize) -> LocalBoxFuture<'static, Option<PageBatch>> {
        let call = self.app().map(|app| {
            app.page_call(
                &self.tab,
                PageOp::Next,
                &[
                    json!(self.token),
                    json!(drain::PACK_PASSAGES),
                    json!(max_chars),
                    json!(self.screen),
                ],
            )
        });
        Box::pin(async move {
            let value = call?.await.ok()??;
            PageBatch::parse(&value)
        })
    }

    fn translate(
        &self,
        pack: Vec<Passage>,
    ) -> LocalBoxFuture<'static, Result<Vec<Translated>, String>> {
        self.progress.borrow_mut().packs += 1;
        let Some(app) = self.app() else {
            return Box::pin(async { Err("the window closed".to_owned()) });
        };
        let model = Arc::clone(&app.bridge.lock().translate.translator);
        let weak = self.app.clone();
        let (tab, token) = (self.tab.clone(), self.token.clone());
        let (source, target) = (self.source.clone(), self.target.clone());
        let progress = Rc::clone(&self.progress);
        Box::pin(async move {
            let live = || {
                weak.upgrade()
                    .is_some_and(|app| app.bridge.lock().translate.holds(&tab, &token))
            };
            let outcome =
                translate_pack(model, source, target, pack.clone(), token.clone(), live).await;
            match outcome {
                Ok((out, unlinked, failed)) => {
                    let mut progress = progress.borrow_mut();
                    progress.unlinked += unlinked;
                    progress.failed += failed;
                    Ok(out)
                }
                Err(error) => {
                    if live() {
                        progress.borrow_mut().failed += on_last_try(&pack);
                    }
                    Err(error)
                }
            }
        })
    }

    fn apply(&self, results: Vec<Translated>) -> LocalBoxFuture<'static, Result<(), String>> {
        let call = self.app().map(|app| {
            app.page_call(
                &self.tab,
                PageOp::Apply,
                &[json!(self.token), drain::results_json(&results)],
            )
        });
        Box::pin(async move {
            match call {
                Some(call) => call.await.map(|_| ()),
                None => Err("the tab closed".to_owned()),
            }
        })
    }

    fn on_stage(&self, stage: DrainStage) {
        if let Some(app) = self.app() {
            app.bridge.lock().translate.stages.insert(
                self.tab.clone(),
                match stage {
                    DrainStage::Collect => TranslateStage::Collect,
                    DrainStage::Model => TranslateStage::Model,
                    DrainStage::Apply => TranslateStage::Apply,
                },
            );
        }
    }

    fn on_applied(&self, passages: usize, total: usize) {
        let applied = {
            let mut progress = self.progress.borrow_mut();
            progress.first_applied_at.get_or_insert_with(Instant::now);
            progress.applied += passages;
            progress.applied
        };
        if let Some(report) = &self.on_progress {
            report(applied, total);
        }
    }

    fn on_abandoned(&self, passages: usize) {
        self.progress.borrow_mut().failed += passages;
    }

    fn on_outage(&self) {
        let stage = self
            .app()
            .and_then(|app| app.bridge.lock().translate.stages.get(&self.tab).copied());
        let mut progress = self.progress.borrow_mut();
        if progress.failed_stage.is_none() {
            progress.failed_stage = stage;
        }
    }
}

impl AppCoordinator {
    pub fn set_translator(&self, translator: Arc<dyn Translator>) {
        self.bridge.lock().translate = TranslateBook::with(translator);
    }

    fn translator(&self) -> Arc<dyn Translator> {
        Arc::clone(&self.bridge.lock().translate.translator)
    }

    fn translate_state(&self, tab: &TabId) -> TranslateState {
        self.bridge.lock().translate.state(tab)
    }

    fn set_translate_state(&self, tab: &TabId, next: TranslateState) {
        let ended = self.bridge.lock().translate.set(tab, next);
        if let Some(token) = ended {
            self.translator().cancel(&token);
        }
        self.signal.emit(HostTopics::SITE);
    }

    fn translate_to_idle(&self, tab: &TabId) {
        let idle = self.translate_state(tab).idle();
        self.set_translate_state(tab, idle);
    }

    fn set_translate_source(&self, tab: &TabId, source: Option<String>) {
        let next = TranslateState::Idle { source };
        let current = self.translate_state(tab);
        if current.is_idle() && current != next {
            self.set_translate_state(tab, next);
        }
    }

    fn begin_detection(&self, tab: &TabId) -> u64 {
        let mut bridge = self.bridge.lock();
        bridge.translate.generations += 1;
        let generation = bridge.translate.generations;
        bridge.translate.detections.insert(tab.clone(), generation);
        generation
    }

    fn detection_current(&self, tab: &TabId, generation: u64) -> bool {
        self.bridge.lock().translate.detections.get(tab) == Some(&generation)
    }

    fn forget_detected_language(&self, tab: &TabId) {
        self.bridge.lock().translate.detections.remove(tab);
        let current = self.translate_state(tab);
        if current.is_idle() && current.source().is_some() {
            self.set_translate_state(tab, TranslateState::Idle { source: None });
        }
    }

    fn translate_holds(&self, tab: &TabId, token: &str) -> bool {
        self.bridge.lock().translate.holds(tab, token)
    }

    fn translate_stage(&self, tab: &TabId, stage: TranslateStage) {
        self.bridge
            .lock()
            .translate
            .stages
            .insert(tab.clone(), stage);
    }

    pub(crate) fn page_call(
        &self,
        tab: &TabId,
        op: PageOp,
        args: &[Value],
    ) -> LocalBoxFuture<'static, Result<Option<Value>, String>> {
        let (Some(engine), Some(engine_tab)) = (self.engine(), self.engine_tab(tab)) else {
            return Box::pin(async { Err("the tab closed".to_owned()) });
        };
        let expression = translator_call(op, args);
        let cached = self.bridge.lock().translate.worlds.get(tab).copied();
        let me = self.weak();
        let tab = tab.clone();
        Box::pin(async move {
            let mut world = cached;
            let mut last = "the page isn't ready".to_owned();
            for _ in 0..2 {
                let context = match world.take() {
                    Some(context) => context,
                    None => match open_world(engine.as_ref(), engine_tab).await {
                        Some(context) => {
                            if let Some(me) = me.upgrade() {
                                me.bridge
                                    .lock()
                                    .translate
                                    .worlds
                                    .insert(tab.clone(), context);
                            }
                            context
                        }
                        None => return Err(last),
                    },
                };
                let answer = engine
                    .devtools_call(
                        engine_tab,
                        "Runtime.evaluate",
                        Some(json!({
                            "expression": expression,
                            "contextId": context,
                            "returnByValue": true,
                        })),
                        PAGE_CALL_DEADLINE,
                    )
                    .await;
                match answer {
                    Ok(answer) => {
                        if let Some(details) = answer.get("exceptionDetails") {
                            let text = details
                                .pointer("/exception/description")
                                .or_else(|| details.get("text"))
                                .and_then(Value::as_str)
                                .unwrap_or("the page script failed");
                            return Err(text.lines().next().unwrap_or_default().to_owned());
                        }
                        let value = answer.pointer("/result/value").cloned();
                        if value.as_ref().and_then(Value::as_str) != Some(OTHER_FRAME) {
                            return Ok(page_answer(value));
                        }
                        if let Some(me) = me.upgrade() {
                            me.bridge.lock().translate.worlds.remove(&tab);
                        }
                    }
                    Err(problem) => {
                        last = problem.to_string();
                        if let Some(me) = me.upgrade() {
                            me.bridge.lock().translate.worlds.remove(&tab);
                        }
                    }
                }
            }
            Err(last)
        })
    }

    fn translate_toast(&self, tab: &TabId, title: &str, detail: Option<&str>, progress: bool) {
        let Some(window) = self.window_of(tab) else {
            return;
        };
        let now = ardia_state::store::now_ms();
        let id = if progress {
            self.bridge
                .lock()
                .translate
                .note_progress(window.clone(), tab.clone());
            PROGRESS_TOAST_ID
        } else {
            now.max(0) as u64
        };
        self.dispatch_quietly(Action::PushToast {
            window,
            toast: Toast {
                id,
                kind: ToastKind::Info,
                message: match detail {
                    Some(detail) => format!("{title}\n{detail}"),
                    None => title.to_owned(),
                },
                action: None,
                icon: Some(TRANSLATE_ICON.to_owned()),
                created_at: now,
                expires_at: (!progress).then_some(now + TOAST_MS),
            },
        });
    }

    fn hide_progress_toast(&self, tab: &TabId) {
        let windows = self.bridge.lock().translate.take_progress(tab);
        for window in windows {
            self.dispatch_quietly(Action::DismissToast {
                window,
                id: PROGRESS_TOAST_ID,
            });
        }
    }

    pub(crate) fn language_name(&self, language: &str) -> String {
        self.translator().language_name(language)
    }

    pub(crate) fn default_target(&self) -> String {
        self.bridge.lock().translate.default_target()
    }

    pub(crate) fn tab_never_translated(&self, tab: &TabId) -> bool {
        let state = self.store.snapshot();
        state
            .tab(tab.as_str())
            .is_some_and(|t| never_translated(&state.settings, &t.profile_id, &t.url))
    }

    pub(crate) fn translate_view_for(&self, tab: &TabId) -> TranslateView {
        let translator = self.translator();
        if !translator.available() {
            return TranslateView::default();
        }
        let current = self.translate_state(tab);
        let target = self.default_target();
        TranslateView {
            available: true,
            source: current.source().map(str::to_owned),
            translated: !current.is_idle(),
            never: self.tab_never_translated(tab),
            source_name: current
                .source()
                .map(|source| translator.language_name(source))
                .unwrap_or_default(),
            target_name: translator.language_name(&target),
        }
    }

    pub(crate) fn translate_page_menu_item(&self, tab: &TabId) -> Option<(&'static str, String)> {
        let translator = self.translator();
        if !translator.available() {
            return None;
        }
        let current = self.translate_state(tab);
        if !current.is_idle() {
            return Some((PAGE_MENU_SHOW_ORIGINAL, "Show Original".to_owned()));
        }
        current.source()?;
        let target = translator.language_name(&self.default_target());
        Some((PAGE_MENU_TRANSLATE, format!("Translate to {target}")))
    }

    pub(crate) fn translate_page_menu_command(self: &Arc<Self>, tab: TabId, item: &str) -> bool {
        match item {
            PAGE_MENU_TRANSLATE => self.translate_page_to(tab, None, TranslateOrigin::PageMenu),
            PAGE_MENU_SHOW_ORIGINAL => self.show_original(tab),
            _ => return false,
        }
        true
    }

    pub(crate) fn translate_languages_for(&self, tab: &TabId) -> Vec<TranslateLanguage> {
        let (supported, loading) = {
            let book = &self.bridge.lock().translate;
            (book.supported.clone(), book.loading_supported)
        };
        let translator = self.translator();
        let Some(supported) = supported else {
            if !loading && translator.available() {
                self.bridge.lock().translate.loading_supported = true;
                let reply = translator.supported_languages();
                let me = self.weak();
                self.spawn(async move {
                    let list = reply.await.unwrap_or_default();
                    if let Some(me) = me.upgrade() {
                        let mut bridge = me.bridge.lock();
                        bridge.translate.supported = Some(list);
                        bridge.translate.loading_supported = false;
                        drop(bridge);
                        me.signal.emit(HostTopics::SITE);
                    }
                });
            }
            return Vec::new();
        };
        let current = self.translate_state(tab);
        other_languages(
            &supported,
            |id| translator.language_name(id),
            current.target(),
        )
    }

    pub(crate) fn translate_page_to(
        self: &Arc<Self>,
        tab: TabId,
        target: Option<String>,
        origin: TranslateOrigin,
    ) {
        let asked = self.ask_to_translate(&tab);
        let me = Arc::clone(self);
        self.spawn(async move {
            let target = target.unwrap_or_else(|| me.default_target());
            me.translate_page(&tab, asked, target, origin).await;
        });
    }

    fn ask_to_translate(&self, tab: &TabId) -> Asked {
        let on_excluded_site = self.tab_never_translated(tab);
        let book = &mut self.bridge.lock().translate;
        book.generations += 1;
        let asked = Asked {
            request: book.generations,
            on_excluded_site,
        };
        book.waiting.insert(tab.clone(), asked);
        asked
    }

    fn still_asked(&self, tab: &TabId, asked: Asked) -> bool {
        self.bridge.lock().translate.waiting.get(tab) == Some(&asked)
            && (asked.on_excluded_site || !self.tab_never_translated(tab))
    }

    async fn translate_page(
        self: &Arc<Self>,
        tab: &TabId,
        asked: Asked,
        target: String,
        origin: TranslateOrigin,
    ) {
        let consent = crate::counted::token();
        let translator = self.translator();
        let window = self.window_of(tab);
        let (Some(_), true, Some(_)) = (window, translator.available(), self.engine_tab(tab))
        else {
            return;
        };
        self.revert_page(tab, true).await;
        let known = self.translate_state(tab).source().map(str::to_owned);
        let source = self
            .page_language(tab)
            .await
            .and_then(|page| page.language)
            .or(known);
        if !self.still_asked(tab, asked) {
            return;
        }
        let Some(source) = source else {
            return self.translate_toast(
                tab,
                "Translation error (can't tell the page's language)",
                None,
                false,
            );
        };
        if base_language(&source) == base_language(&target) {
            let name = translator.language_name(&target);
            return self.translate_toast(
                tab,
                &format!("Translation error (the page is already in {name})"),
                None,
                false,
            );
        }
        let mut token: Option<String> = None;
        let watch = FirstPassWatch::default();
        let ready = self.languages_ready(&source, &target).await;
        if !self.still_asked(tab, asked) {
            return;
        }
        let outcome = match ready {
            Ok(true) => {
                self.run_translation(tab, asked, &source, &target, &mut token, watch.clone())
                    .await
            }
            Ok(false) => return self.wait_for_languages(tab, asked, source, target, origin),
            Err(error) => Err(error),
        };
        let progress = &watch.progress;
        if let Some(started) = watch.started.get() {
            let pass = match &outcome {
                Ok(true) => FirstPass::Done,
                Ok(false) => FirstPass::Stopped,
                Err(_) => FirstPass::Failed,
            };
            let failed_stage = (pass == FirstPass::Failed)
                .then(|| {
                    progress
                        .borrow()
                        .failed_stage
                        .or_else(|| self.bridge.lock().translate.stages.get(tab).copied())
                })
                .flatten();
            ardia_telemetry::capture_for(
                TRANSLATE_FINISHED_EVENT,
                first_pass_properties(pass, started, &progress.borrow(), origin, failed_stage),
                consent.as_ref(),
            );
        }
        let held = token.as_ref().is_some_and(|t| self.translate_holds(tab, t));
        match outcome {
            Ok(true) => {
                let mine = token.unwrap_or_default();
                if self.translate_holds(tab, &mine) {
                    self.hide_progress_toast(tab);
                    self.set_translate_state(
                        tab,
                        TranslateState::Translated {
                            source: source.clone(),
                            target: target.clone(),
                            token: mine.clone(),
                        },
                    );
                }
                let name = translator.language_name(&target);
                self.translate_toast(tab, &format!("Translated to {name}"), None, false);
                self.spawn(Self::follow(self.weak(), tab.clone(), mine));
            }
            Ok(false) => {
                if held || self.translate_state(tab).is_idle() {
                    self.hide_progress_toast(tab);
                }
                if held {
                    self.revert_page(tab, true).await;
                    if self.translate_state(tab).is_idle() {
                        self.detect_page_language(tab.clone());
                    }
                }
            }
            Err(error) => {
                let replaced = token.is_some() && !held;
                if !replaced || self.translate_state(tab).is_idle() {
                    self.hide_progress_toast(tab);
                }
                if replaced {
                    return;
                }
                if token.is_some() {
                    self.revert_page(tab, true).await;
                }
                self.translate_toast(
                    tab,
                    &format!("Translation error ({})", error_text(&error)),
                    None,
                    false,
                );
            }
        }
    }

    async fn languages_ready(&self, source: &str, target: &str) -> Result<bool, String> {
        let translator = self.translator();
        match translator.status(source, target).await? {
            LanguageStatus::Installed => return Ok(true),
            LanguageStatus::Supported => translator.prepare(source, target).await?,
            LanguageStatus::Unsupported => {
                return Err(format!(
                    "{} to {} isn't available",
                    translator.language_name(source),
                    translator.language_name(target)
                ));
            }
        }
        translator.ready(source, target).await
    }

    fn wait_for_languages(
        self: &Arc<Self>,
        tab: &TabId,
        asked: Asked,
        source: String,
        target: String,
        origin: TranslateOrigin,
    ) {
        self.translate_toast(
            tab,
            &format!("Translating to {}…", self.language_name(&target)),
            Some("Starts once the languages have downloaded"),
            false,
        );
        let (me, clock, tab) = (self.weak(), self.clock(), tab.clone());
        self.spawn(async move {
            let until = clock.now() + LANGUAGE_WAIT;
            while clock.now() < until {
                if clock.sleep("translate", LANGUAGE_CHECK_GAP).await.is_err() {
                    return;
                }
                let Some(ready) = me
                    .upgrade()
                    .filter(|app| app.still_asked(&tab, asked))
                    .map(|app| app.translator().ready(&source, &target))
                else {
                    return;
                };
                if ready.await != Ok(true) {
                    continue;
                }
                if let Some(app) = me
                    .upgrade()
                    .filter(|app| app.still_asked(&tab, asked) && clock.now() < until)
                {
                    app.translate_page_to(tab, Some(target), origin);
                }
                return;
            }
        });
    }

    async fn run_translation(
        self: &Arc<Self>,
        tab: &TabId,
        asked: Asked,
        source: &str,
        target: &str,
        token: &mut Option<String>,
        watch: FirstPassWatch,
    ) -> Result<bool, String> {
        let translator = self.translator();
        let mine = self.bridge.lock().translate.new_token();
        *token = Some(mine.clone());
        translator.open(&mine).await?;
        if !self.still_asked(tab, asked) {
            translator.cancel(&mine);
            return Ok(false);
        }
        ardia_telemetry::capture("translate_used", serde_json::Map::new());
        self.set_translate_state(
            tab,
            TranslateState::Translating {
                source: source.to_owned(),
                target: target.to_owned(),
                token: mine.clone(),
            },
        );
        self.translate_stage(tab, TranslateStage::Start);
        let started = self
            .page_call(tab, PageOp::Start, &[json!(mine)])
            .await?
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if !started {
            return Err("the page isn't ready".to_owned());
        }
        let started_at = Instant::now();
        watch.started.set(Some(started_at));
        let weak = self.weak();
        let progress_tab = tab.clone();
        let target_name = translator.language_name(target);
        let reporter: Box<dyn Fn(usize, usize)> = Box::new(move |done, total| {
            if started_at.elapsed() < Duration::from_millis(PROGRESS_AFTER_MS) || total == 0 {
                return;
            }
            if let Some(app) = weak.upgrade() {
                let percent = ((done as f64 / total as f64) * 100.0).round().min(99.0) as u32;
                app.translate_toast(
                    &progress_tab,
                    &format!("Translating to {target_name}…"),
                    Some(&format!("{percent}%")),
                    true,
                );
            }
        });
        let port = Rc::new(PageDrain {
            app: self.weak(),
            tab: tab.clone(),
            token: mine,
            source: source.to_owned(),
            target: target.to_owned(),
            progress: watch.progress,
            on_progress: Some(reporter),
            screen: true,
        });
        drain::drain_passages(port).await
    }

    async fn follow(me: Weak<Self>, tab: TabId, token: String) {
        loop {
            if sleep(Duration::from_millis(FOLLOW_MS)).await.is_err() {
                return;
            }
            let Some(port) = me.upgrade().and_then(|app| app.follow_port(&tab, &token)) else {
                return;
            };
            if drain::drain_passages(port).await == Ok(true) {
                continue;
            }
            let Some(app) = me.upgrade().filter(|app| app.translate_holds(&tab, &token)) else {
                return;
            };
            if app
                .page_language(&tab)
                .await
                .is_some_and(|page| page.active)
            {
                continue;
            }
            if app.translate_holds(&tab, &token) {
                app.set_translate_state(&tab, TranslateState::default());
                app.detect_page_language(tab);
            }
            return;
        }
    }

    fn follow_port(&self, tab: &TabId, token: &str) -> Option<Rc<PageDrain>> {
        let TranslateState::Translated {
            source,
            target,
            token: current,
        } = self.translate_state(tab)
        else {
            return None;
        };
        if current != token {
            return None;
        }
        self.translate_stage(tab, TranslateStage::Follow);
        Some(Rc::new(PageDrain {
            app: self.weak(),
            tab: tab.clone(),
            token: current,
            source,
            target,
            progress: Rc::new(RefCell::new(Progress::default())),
            on_progress: None,
            screen: false,
        }))
    }

    async fn revert_page(self: &Arc<Self>, tab: &TabId, quiet: bool) {
        self.bridge.lock().translate.detections.remove(tab);
        let before = self.translate_state(tab);
        let loading = self
            .store
            .snapshot()
            .tab(tab.as_str())
            .is_some_and(|tab| tab.live.loading);
        if loading || self.tab_never_translated(tab) {
            self.set_translate_state(tab, TranslateState::default());
        } else {
            self.translate_to_idle(tab);
        }
        let token = before.token();
        let _ = self.page_call(tab, PageOp::Revert, &[json!(token)]).await;
        if !quiet && let Some(source) = token.and(before.source()) {
            let name = self.language_name(source);
            self.translate_toast(tab, &format!("Translated back to {name}"), None, false);
        }
    }

    pub(crate) fn show_original(self: &Arc<Self>, tab: TabId) {
        self.bridge.lock().translate.waiting.remove(&tab);
        let me = Arc::clone(self);
        self.spawn(async move { me.revert_page(&tab, false).await });
    }

    pub(crate) fn toggle_translation(self: &Arc<Self>, tab: TabId, origin: TranslateOrigin) {
        if self.translate_state(&tab).is_idle() {
            self.translate_page_to(tab, None, origin);
        } else {
            self.show_original(tab);
        }
    }

    pub(crate) fn set_never_translate(self: &Arc<Self>, tab: &TabId, never: bool) {
        let state = self.store.snapshot();
        let Some(current) = state.tab(tab.as_str()) else {
            return;
        };
        let host = translatable_host(&current.url);
        if host.is_empty() || current.profile_id.is_incognito() {
            return;
        }
        let mut all = state.settings.never_translate_sites.clone();
        let list = all.entry(current.profile_id.to_string()).or_default();
        list.retain(|known| *known != host);
        if never {
            list.push(host.clone());
        }
        self.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set(
                "neverTranslateSites",
                serde_json::to_value(all).unwrap_or_default(),
            ),
            from_sync: false,
        });
        let others = state.tabs.values().filter(|other| {
            other.id != *tab
                && list_owner(&other.profile_id) == current.profile_id
                && translatable_host(&other.url) == host
        });
        if !never {
            for other in others.filter(|other| !other.live.loading) {
                self.detect_page_language(other.id.clone());
            }
            if !current.live.loading {
                self.detect_page_language(tab.clone());
            }
            return;
        }
        for affected in others.map(|other| &other.id).chain([tab]) {
            self.forget_detected_language(affected);
            self.bridge.lock().translate.waiting.remove(affected);
        }
        if !self.translate_state(tab).is_idle() {
            let me = Arc::clone(self);
            let tab = tab.clone();
            self.spawn(async move {
                me.revert_page(&tab, true).await;
                if me.tab_never_translated(&tab) {
                    me.set_translate_source(&tab, None);
                }
            });
        } else {
            self.set_translate_source(tab, None);
        }
    }

    fn watch_translated_document(self: &Arc<Self>, tab: TabId) {
        let Some(token) = self.translate_state(&tab).token().map(str::to_owned) else {
            self.bridge.lock().translate.watching.remove(&tab);
            return;
        };
        let generation = {
            let mut bridge = self.bridge.lock();
            bridge.translate.generations += 1;
            let generation = bridge.translate.generations;
            bridge.translate.watching.insert(tab.clone(), generation);
            generation
        };
        let weak = self.weak();
        self.spawn(async move {
            let current = |me: &AppCoordinator| {
                me.bridge.lock().translate.watching.get(&tab) == Some(&generation)
            };
            let loading = |me: &AppCoordinator| {
                me.store
                    .snapshot()
                    .tab(tab.as_str())
                    .is_some_and(|t| t.live.loading)
            };
            while let Some(me) = weak
                .upgrade()
                .filter(|me| current(me) && me.translate_holds(&tab, &token) && loading(me))
            {
                let same = me
                    .page_call(&tab, PageOp::Holds, &[json!(token)])
                    .await
                    .ok()
                    .flatten()
                    .and_then(|value| value.as_bool());
                if !current(&me) {
                    return;
                }
                if same == Some(false) && me.translate_holds(&tab, &token) {
                    me.set_translate_state(&tab, TranslateState::default());
                    break;
                }
                drop(me);
                if sleep(Duration::from_millis(DOCUMENT_POLL_MS))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            if let Some(me) = weak.upgrade().filter(|me| current(me)) {
                me.bridge.lock().translate.watching.remove(&tab);
            }
        });
    }

    pub(crate) fn cancel_translations(&self, tokens: Vec<String>) {
        let translator = self.translator();
        for token in tokens {
            translator.cancel(&token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_tab_that_showed_a_window_s_progress_toast_takes_it_away() {
        let mut book = TranslateBook::with(Arc::new(native::NoTranslator));
        let window = WindowId::new("w1");
        let (a, b) = (TabId::new("a"), TabId::new("b"));
        book.note_progress(window.clone(), a.clone());
        assert_eq!(
            book.take_progress(&b),
            Vec::<WindowId>::new(),
            "B failing before its first progress leaves A's toast up"
        );
        assert_eq!(
            book.take_progress(&a),
            vec![window.clone()],
            "a run on A, even a restarted one, takes A's toast away"
        );
        assert_eq!(book.take_progress(&a), Vec::<WindowId>::new());
        book.note_progress(window.clone(), a.clone());
        book.note_progress(window.clone(), b.clone());
        assert_eq!(
            book.take_progress(&a),
            Vec::<WindowId>::new(),
            "once B's progress took the window's toast over, A ending leaves it"
        );
        assert_eq!(book.take_progress(&b), vec![window.clone()]);
        let other = WindowId::new("w2");
        book.note_progress(window.clone(), a.clone());
        book.note_progress(other.clone(), a.clone());
        assert_eq!(
            book.take_progress(&a),
            vec![window, other],
            "a tab moved to another window mid-run takes its toast away from both"
        );
        assert!(book.progress_owners.is_empty());
    }

    #[test]
    fn base_languages_fold_regions_and_chinese_scripts() {
        assert_eq!(base_language("en-GB"), "en");
        assert_eq!(base_language("zh-Hant-TW"), "zh-Hant");
        assert_eq!(base_language("zh_TW"), "zh-Hant");
        assert_eq!(base_language("zh-CN"), "zh-Hans");
        assert_eq!(base_language("pt_BR"), "pt");
    }

    #[test]
    fn never_translate_lists_follow_the_original_profile() {
        let sites = ardia_state::settings::Settings {
            never_translate_sites: serde_json::from_value(json!({"default": ["lemonde.fr"]}))
                .expect("sites"),
            ..ardia_state::settings::Settings::default()
        };
        let window = WindowId::new("w1");
        let private = ProfileId::incognito(&window, &ProfileId::default_profile());
        assert!(never_translated(
            &sites,
            &ProfileId::default_profile(),
            "https://lemonde.fr/a"
        ));
        assert!(never_translated(&sites, &private, "https://lemonde.fr/b"));
        assert!(!never_translated(
            &sites,
            &ProfileId::default_profile(),
            "ardia://settings"
        ));
    }

    #[test]
    fn other_languages_keep_the_shortest_id_per_language_sorted_by_name() {
        let supported = vec![
            "fr-CA".to_owned(),
            "fr".to_owned(),
            "de".to_owned(),
            "zh-Hant".to_owned(),
        ];
        let names = |id: &str| match id {
            "fr" => "French".to_owned(),
            "de" => "German".to_owned(),
            "zh-Hant" => "Chinese, Traditional".to_owned(),
            other => other.to_owned(),
        };
        let list = other_languages(&supported, names, Some("de"));
        assert_eq!(
            list.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
            vec!["zh-Hant", "fr", "de"]
        );
        assert!(list[2].current);
    }

    #[test]
    fn a_page_process_crash_reports_the_tabs_translation_like_the_old_app() {
        let mut book = TranslateBook::with(Arc::new(native::NoTranslator));
        let (busy, done) = (TabId::new("busy"), TabId::new("done"));
        book.set(
            &busy,
            TranslateState::Translating {
                source: "fr".into(),
                target: "en".into(),
                token: "a".into(),
            },
        );
        book.stages.insert(busy.clone(), TranslateStage::Model);
        book.set(
            &done,
            TranslateState::Translated {
                source: "de".into(),
                target: "en".into(),
                token: "b".into(),
            },
        );
        let context = book.crash_context(Some(&busy));
        assert_eq!(context["translate"], json!("translating"));
        assert_eq!(context["translate_stage"], json!("model"));
        assert_eq!(context["translating_tabs"], json!(1));
        assert_eq!(context["translated_tabs"], json!(1));
        let unknown = book.crash_context(None);
        assert_eq!(unknown["translate"], json!("idle"));
        assert_eq!(unknown["translate_stage"], Value::Null);
    }

    #[test]
    fn a_first_pass_reports_the_old_apps_fields() {
        let started = Instant::now();
        let progress = Progress {
            applied: 5,
            unlinked: 1,
            failed: 2,
            packs: 3,
            first_applied_at: Some(started),
            failed_stage: None,
        };
        let props = first_pass_properties(
            FirstPass::Failed,
            started,
            &progress,
            TranslateOrigin::SiteControls,
            Some(TranslateStage::Apply),
        );
        assert_eq!(props["outcome"], json!("failed"));
        assert_eq!(props["passages"], json!(5));
        assert_eq!(props["failed_stage"], json!("apply"));
        assert_eq!(props["from"], json!("site_controls"));
        assert_eq!(props["first_text_ms"], json!(0));
        let mut keys: Vec<String> = props.keys().cloned().collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ardia_telemetry::schema::old_events()[TRANSLATE_FINISHED_EVENT].fields
        );
    }

    #[test]
    fn book_cancels_tokens_that_end() {
        let mut book = TranslateBook::with(Arc::new(native::NoTranslator));
        let tab = TabId::new("t");
        assert_eq!(
            book.set(
                &tab,
                TranslateState::Translating {
                    source: "fr".into(),
                    target: "en".into(),
                    token: "a".into()
                }
            ),
            None
        );
        assert!(book.holds(&tab, "a"));
        assert_eq!(
            book.set(
                &tab,
                TranslateState::Idle {
                    source: Some("fr".into())
                }
            ),
            Some("a".to_owned())
        );
        assert_eq!(book.state(&tab).source(), Some("fr"));
        assert_eq!(error_text("the page isn't ready. "), "the page isn't ready");
    }
}
