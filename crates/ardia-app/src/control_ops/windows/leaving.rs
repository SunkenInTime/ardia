use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use ardia_engine::{BrowserEngine, EngineTabId};
use ardia_state::actions::Action;
use ardia_state::{TabId, WindowId};
use futures::FutureExt as _;
use futures::future::pending;
use serde_json::json;

use super::{POLL, ask_and_close, nobody_waits};
use crate::close_warnings::{Warning, without_warnings};
use crate::control_ops::kit::refused;
use crate::control_ops::table::Done;
use crate::control_ops::targets::{Serving, timer};
use crate::coordinator::leaving::{
    Answer, Decision, ask_page, document_of, end_silent_pages, needs_question,
};
use crate::coordinator::{AppCoordinator, LeaveState};
use crate::ipc::ControlError;

const PAGE_CLOSE_POLLS: usize = 120;
const CLOSE_WAIT: Duration = Duration::from_secs(100);

enum Next {
    Ask(TabId, EngineTabId),
    End(Vec<(TabId, EngineTabId)>),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Asked {
    page: EngineTabId,
    document: i32,
    said_yes: bool,
}

#[derive(Clone, Default)]
pub(super) struct Leaving {
    agreed: Vec<Asked>,
    silent: Vec<Asked>,
    gone: Vec<TabId>,
}

impl Leaving {
    fn forget_left_documents(&mut self, engine: &Arc<dyn BrowserEngine>) {
        for asked in [&mut self.agreed, &mut self.silent] {
            asked.retain(|asked| document_of(engine, asked.page) == Some(asked.document));
        }
    }
}

impl Asked {
    fn leave_state(&self) -> LeaveState {
        let document = self.document;
        if self.said_yes {
            LeaveState::Agreed { document }
        } else {
            LeaveState::Confirmed
        }
    }
}

fn holds_page(pages: &[(TabId, EngineTabId)], asked: &Asked) -> bool {
    pages.iter().any(|(_, page)| *page == asked.page)
}

fn holds(asked: &[Asked], page: EngineTabId) -> bool {
    asked.iter().any(|asked| asked.page == page)
}

pub(super) fn leave_and_close(
    c: &AppCoordinator,
    w: WindowId,
    serving: Serving,
    warned: Option<Warning>,
    mut leaving: Leaving,
    finish: Done,
) {
    if serving.still().is_err() {
        return finish(Err(nobody_waits(&w, false)));
    }
    let next = next_step(c, &w, &mut leaving);
    if matches!(next, Next::Close) {
        return close_pages_then_window(c, w, serving, warned, leaving, finish);
    }
    let me = c.weak();
    c.spawn(async move {
        let left = caller_left(serving.clone()).shared();
        let stayed = match next {
            Next::Ask(tab, page) => asked_to_leave(&me, tab, page, &left, &mut leaving).await,
            Next::End(pages) => {
                let asked = leaving.clone();
                let closes = |c: &AppCoordinator| {
                    let action = Action::CloseWindow { window: w.clone() };
                    let unwarned = c.begin_warning(&action, warned.as_ref(), true);
                    let still_ends = serving.serving()
                        && matches!(unwarned, Ok(None))
                        && matches!(next_step(c, &w, &mut asked.clone()), Next::End(_));
                    if still_ends {
                        tabs_of(c, &w)
                    } else {
                        Vec::new()
                    }
                };
                end_silent(&me, pages, &left, closes, &mut leaving).await
            }
            Next::Close => false,
        };
        let Some(c) = me.upgrade() else {
            return finish(Err(ControlError::new("failed", "Ardia is shutting down.")));
        };
        if c.store().snapshot().window(w.as_str()).is_none() {
            return finish(Ok(json!({ "ok": true })));
        }
        if serving.still().is_err() {
            return finish(Err(nobody_waits(&w, false)));
        }
        if stayed {
            return finish(Err(refused(format!(
                "Window {w} stayed open: closing it was canceled."
            ))));
        }
        ask_and_close(&c, w, serving, warned.as_ref(), leaving, finish);
    });
}

fn close_pages_then_window(
    c: &AppCoordinator,
    w: WindowId,
    serving: Serving,
    warned: Option<Warning>,
    mut leaving: Leaving,
    finish: Done,
) {
    let engine = c.engine().filter(|_| !leaving.agreed.is_empty());
    let closed = engine.map(|engine| (close_agreed_pages(c, &w, &engine, &leaving.agreed), engine));
    let Some((pages, engine)) = closed.filter(|(pages, _)| !pages.is_empty()) else {
        let action = Action::CloseWindow { window: w.clone() };
        let _ = without_warnings(|| c.dispatch_action(action));
        return watch_close(c, w, leaving.gone, serving, finish);
    };
    let (tabs, pages): (Vec<_>, Vec<_>) = pages.into_iter().unzip();
    leaving.gone.extend(tabs.iter().cloned());
    let me = c.weak();
    c.spawn(async move {
        log::info!("{w}: {tabs:?} agreed to close, so they go first");
        for _ in 0..PAGE_CLOSE_POLLS {
            let here = me
                .upgrade()
                .is_some_and(|c| holds_any(&c, &engine, &w, &pages));
            if !here || timer(POLL).await.is_err() {
                break;
            }
        }
        let Some(c) = me.upgrade() else {
            return finish(Err(ControlError::new("failed", "Ardia is shutting down.")));
        };
        let answered: Done = Box::new(move |answer| {
            if let Some(c) = me.upgrade() {
                for tab in &tabs {
                    if let Some(runtime) = c.bridge.lock().tab_runtime.get_mut(tab) {
                        runtime.closing = false;
                    }
                }
                c.mark_dirty();
            }
            finish(answer);
        });
        if c.store().snapshot().window(w.as_str()).is_none() {
            return answered(Ok(json!({ "ok": true })));
        }
        ask_and_close(&c, w, serving, warned.as_ref(), leaving, answered);
    });
}

fn holds_any(
    c: &AppCoordinator,
    engine: &Arc<dyn BrowserEngine>,
    window: &WindowId,
    pages: &[EngineTabId],
) -> bool {
    let Some(window) = c.engine_window(window) else {
        return false;
    };
    let profiles = c.bridge.lock().profiles.engine_profiles();
    profiles.into_iter().any(|profile| {
        engine
            .tabs_for_profile(window, profile)
            .is_ok_and(|held| held.iter().any(|page| pages.contains(page)))
    })
}

fn close_agreed_pages(
    c: &AppCoordinator,
    window: &WindowId,
    engine: &Arc<dyn BrowserEngine>,
    left: &[Asked],
) -> Vec<(TabId, EngineTabId)> {
    let here = tabs_of(c, window);
    let pages: Vec<(TabId, EngineTabId)> = {
        let mut guard = c.bridge.lock();
        let bridge = &mut *guard;
        let pages = left.iter().filter_map(|Asked { page, .. }| {
            let tab = bridge
                .tabs
                .by_right(page)
                .filter(|tab| here.contains(tab))?;
            Some((tab.clone(), *page))
        });
        let pages: Vec<_> = pages.collect();
        for (tab, _) in &pages {
            bridge.runtime_mut(tab).closing = true;
        }
        for asked in left.iter().filter(|asked| holds_page(&pages, asked)) {
            bridge.leave_states.insert(asked.page, asked.leave_state());
        }
        pages
    };
    for (tab, page) in &pages {
        c.retire_engine_tab(tab, *page, engine);
    }
    pages
}

async fn caller_left(serving: Serving) {
    while serving.serving() {
        if timer(POLL).await.is_err() {
            return pending().await;
        }
    }
}

async fn asked_to_leave(
    me: &Weak<AppCoordinator>,
    tab: TabId,
    page: EngineTabId,
    left: &(impl Future<Output = ()> + Clone),
    leaving: &mut Leaving,
) -> bool {
    let Some(engine) = me.upgrade().and_then(|c| {
        c.bridge
            .lock()
            .leave_states
            .insert(page, LeaveState::Asking);
        c.engine()
    }) else {
        return true;
    };
    leaving.silent.retain(|silent| silent.page != page);
    let document = document_of(&engine, page).unwrap_or_default();
    let said_yes = false;
    let asked = Asked {
        page,
        document,
        said_yes,
    };
    let answer = ask_page(me, &engine, &tab, page, left).await;
    let stays = matches!(answer, Answer::Replied(Decision::Stays));
    let Some(c) = me.upgrade() else {
        return true;
    };
    match answer {
        Answer::Replied(Decision::Leaves) => leaving.agreed.push(Asked {
            said_yes: true,
            ..asked
        }),
        Answer::Replied(Decision::Stays | Decision::Gone) => {}
        Answer::Silent(silent) => {
            leaving.silent.push(asked);
            c.keep_open_questions(vec![silent]);
        }
    }
    c.page_stays(&tab, page);
    stays
}

async fn end_silent(
    me: &Weak<AppCoordinator>,
    pages: Vec<(TabId, EngineTabId)>,
    left: &(impl Future<Output = ()> + Clone),
    closes: impl Fn(&AppCoordinator) -> Vec<TabId>,
    leaving: &mut Leaving,
) -> bool {
    let Some((c, engine)) = me.upgrade().and_then(|c| c.engine().map(|e| (c, e))) else {
        return true;
    };
    let (kept, mut silent): (Vec<_>, Vec<_>) = pages
        .into_iter()
        .filter_map(|(tab, page)| c.take_silent_page(&tab, page).map(|silent| (page, silent)))
        .unzip();
    drop(c);
    leaving.silent.retain(|asked| kept.contains(&asked.page));
    let mut staying = Vec::new();
    let closes = |c: &AppCoordinator, staying: &[TabId]| {
        if staying.is_empty() {
            closes(c)
        } else {
            Vec::new()
        }
    };
    let ended = end_silent_pages(me, &engine, &mut silent, &mut staying, left, closes).await;
    let Some(c) = me.upgrade() else {
        return true;
    };
    let (tabs, ended): (Vec<_>, Vec<_>) = ended.into_iter().unzip();
    let said_yes: Vec<_> = {
        let states = &c.bridge.lock().leave_states;
        let agreed =
            |page: &&EngineTabId| matches!(states.get(page), Some(LeaveState::Agreed { .. }));
        ended.iter().filter(agreed).copied().collect()
    };
    for (tab, page) in tabs.iter().zip(&ended) {
        c.page_stays(tab, *page);
    }
    c.keep_open_questions(silent);
    let asked = std::mem::take(&mut leaving.silent);
    let (agreed, silent): (Vec<_>, Vec<_>) = asked
        .into_iter()
        .partition(|asked| ended.contains(&asked.page));
    leaving.agreed.extend(agreed.into_iter().map(|asked| Asked {
        said_yes: said_yes.contains(&asked.page),
        ..asked
    }));
    leaving.silent = silent;
    !staying.is_empty()
}

fn tabs_of(c: &AppCoordinator, window: &WindowId) -> Vec<TabId> {
    let state = c.store().snapshot();
    state
        .window(window.as_str())
        .map(|w| w.tab_ids.clone())
        .unwrap_or_default()
}

fn next_step(c: &AppCoordinator, window: &WindowId, leaving: &mut Leaving) -> Next {
    let Some(engine) = c.engine().filter(|engine| engine.is_started()) else {
        return Next::Close;
    };
    leaving.forget_left_documents(&engine);
    let tabs = tabs_of(c, window);
    let pages: Vec<_> = {
        let bridge = c.bridge.lock();
        tabs.into_iter()
            .filter_map(|tab| bridge.tabs.by_left(&tab).map(|page| (tab.clone(), *page)))
            .collect()
    };
    let asks = |page: EngineTabId| !holds(&leaving.agreed, page) && needs_question(&engine, page);
    let (silent, asking): (Vec<_>, Vec<_>) = pages
        .into_iter()
        .filter(|(_, page)| asks(*page))
        .partition(|(_, page)| holds(&leaving.silent, *page) && !c.leave_question_shown(*page));
    match asking.into_iter().next() {
        Some((tab, page)) => Next::Ask(tab, page),
        None if silent.is_empty() => Next::Close,
        None => Next::End(silent),
    }
}

fn closing_tabs(c: &AppCoordinator, window: &WindowId, gone: &[TabId]) -> bool {
    let state = c.store().snapshot();
    let Some(w) = state.window(window.as_str()) else {
        return false;
    };
    let engine_window = c.engine_window(window);
    let bridge = c.bridge.lock();
    engine_window.is_some_and(|e| bridge.closing_windows.contains_key(&e))
        || w.tab_ids
            .iter()
            .any(|t| bridge.runtime(t).closing && !gone.contains(t))
}

pub(super) fn watch_close(
    c: &AppCoordinator,
    window: WindowId,
    gone: Vec<TabId>,
    serving: Serving,
    done: Done,
) {
    let started = Instant::now();
    c.spawn(async move {
        loop {
            let Some(coordinator) = serving.coordinator() else {
                return done(Err(ControlError::new("failed", "Ardia is shutting down.")));
            };
            if coordinator
                .store()
                .snapshot()
                .window(window.as_str())
                .is_none()
            {
                return done(Ok(json!({ "ok": true })));
            }
            if !closing_tabs(&coordinator, &window, &gone) {
                return done(Err(refused(format!(
                    "Window {window} stayed open: closing it was canceled."
                ))));
            }
            if !serving.serving() {
                return done(Err(ControlError::new(
                    "failed",
                    crate::control_ops::targets::STOPPED,
                )));
            }
            drop(coordinator);
            if started.elapsed() > CLOSE_WAIT {
                return done(Err(ControlError::new(
                    "failed",
                    format!("Window {window} is still asking whether to close."),
                )));
            }
            let _ = timer(POLL).await;
        }
    });
}
