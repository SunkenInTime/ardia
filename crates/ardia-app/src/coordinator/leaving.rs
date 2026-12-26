use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;

use ardia_engine::{BrowserEngine, EngineEvent, EngineTabId, Reply};
use ardia_state::TabId;
use futures::future::{Either, select};
use serde_json::Value;

use super::{AppCoordinator, LeaveState};

#[cfg(test)]
mod tests;

const ANSWER_LIMIT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub struct OpenQuestion {
    document: Option<i32>,
    reply: Reply<bool>,
    pub(crate) shown: bool,
}

pub(crate) enum Answer {
    Leaves,
    Stays,
    Silent(SilentPage),
}

pub(crate) struct SilentPage {
    tab: TabId,
    page: EngineTabId,
    document: Option<i32>,
    reply: Reply<bool>,
}

fn answer(reply: ardia_engine::EngineResult<bool>) -> Answer {
    if reply.unwrap_or(true) {
        Answer::Leaves
    } else {
        Answer::Stays
    }
}

pub(crate) fn document_of(engine: &Arc<dyn BrowserEngine>, page: EngineTabId) -> Option<i32> {
    Some(engine.tab_info(page).ok()?.committed_document_count)
}

pub(crate) async fn ask_page(
    me: &Weak<AppCoordinator>,
    engine: &Arc<dyn BrowserEngine>,
    tab: &TabId,
    page: EngineTabId,
    gone: &(impl Future<Output = ()> + Clone),
) -> Answer {
    let Some(app) = me.upgrade() else {
        return Answer::Leaves;
    };
    let document = document_of(engine, page);
    let mut reply = app
        .take_open_question(page)
        .unwrap_or_else(|| engine.ask_before_leaving(page));
    let clock = app.clock();
    drop(app);
    let limit = std::pin::pin!(clock.sleep("page leave answer", ANSWER_LIMIT));
    if let Either::Left((given, _)) = select(&mut reply, limit).await {
        return answer(given);
    }
    if question_shown(me, page)
        && let Either::Left((given, _)) = select(&mut reply, std::pin::pin!(gone.clone())).await
    {
        return answer(given);
    }
    let tab = tab.clone();
    Answer::Silent(SilentPage {
        tab,
        page,
        document,
        reply,
    })
}

pub(crate) async fn end_silent_pages(
    me: &Weak<AppCoordinator>,
    engine: &Arc<dyn BrowserEngine>,
    silent: &mut Vec<SilentPage>,
    staying: &mut Vec<TabId>,
    gone: &(impl Future<Output = ()> + Clone),
    closes: impl Fn(&AppCoordinator, &[TabId]) -> Vec<TabId>,
) -> Vec<(TabId, EngineTabId)> {
    let ends = |app: &AppCoordinator, closing: &[TabId], page: &SilentPage| {
        closing.contains(&page.tab) || app.store().read(|s| s.tab(page.tab.as_str()).is_none())
    };
    let mut leaving = Vec::new();
    while let Some(app) = me.upgrade() {
        let closing = closes(&app, staying);
        if !silent.iter().any(|page| ends(&app, &closing, page)) {
            break;
        }
        drop(app);
        let tasks = engine.call_service("ac_tasks_list", "", "{}").await;
        let answered = answered_late(me, silent, gone).await;
        let Some(app) = me.upgrade() else {
            break;
        };
        if let Some((page, leaves)) = answered {
            if leaves {
                app.page_leaves(page.page, page.document);
                leaving.push((page.tab, page.page));
            } else {
                app.page_stays(&page.tab, page.page);
                staying.push(page.tab);
            }
            continue;
        }
        let closing = closes(&app, staying);
        let (ending, kept) = std::mem::take(silent)
            .into_iter()
            .partition(|page: &SilentPage| ends(&app, &closing, page));
        *silent = kept;
        if !ending.is_empty() {
            app.end_processes(engine, &tasks.unwrap_or_default(), &ending, &closing);
        }
        leaving.extend(ending.into_iter().map(|silent| (silent.tab, silent.page)));
        break;
    }
    leaving
}

async fn answered_late(
    me: &Weak<AppCoordinator>,
    silent: &mut Vec<SilentPage>,
    gone: &(impl Future<Output = ()> + Clone),
) -> Option<(SilentPage, bool)> {
    for index in 0..silent.len() {
        let page = &mut silent[index];
        let mut given = page.reply.try_take();
        if given.is_none() && question_shown(me, page.page) {
            let gone = std::pin::pin!(gone.clone());
            given = match select(&mut page.reply, gone).await {
                Either::Left((given, _)) => Some(given),
                Either::Right(_) => None,
            };
        }
        if let Some(given) = given {
            return Some((silent.remove(index), given.unwrap_or(true)));
        }
    }
    None
}

fn question_shown(me: &Weak<AppCoordinator>, page: EngineTabId) -> bool {
    me.upgrade()
        .is_some_and(|app| app.leave_question_shown(page))
}

impl AppCoordinator {
    fn end_processes(
        &self,
        engine: &Arc<dyn BrowserEngine>,
        tasks: &Value,
        ending: &[SilentPage],
        closing: &[TabId],
    ) {
        let (closed, together) = {
            let bridge = self.bridge.lock();
            let together: Vec<(EngineTabId, bool)> = closing
                .iter()
                .filter_map(|tab| bridge.tabs.by_left(tab))
                .map(|page| {
                    let agreed =
                        (bridge.leave_states.get(page)).is_some_and(|state| state.may_close());
                    (*page, agreed)
                })
                .collect();
            (bridge.closing_tabs.clone(), together)
        };
        let session = |page: EngineTabId| Some(i64::from(engine.tab_info(page).ok()?.tab_id));
        let hung: Vec<i64> = ending
            .iter()
            .filter_map(|silent| session(silent.page))
            .collect();
        let sure_to_close = together.into_iter().filter_map(|(page, agreed)| {
            let info = engine.tab_info(page).ok()?;
            (agreed || !info.asks_before_leaving).then(|| i64::from(info.tab_id))
        });
        let going: Vec<i64> = closed
            .into_iter()
            .filter_map(session)
            .chain(sure_to_close)
            .chain(hung.iter().copied())
            .collect();
        let own = processes_of_only(tasks, &hung, &going);
        let tabs: Vec<&TabId> = ending.iter().map(|silent| &silent.tab).collect();
        log::warn!("{tabs:?} don't answer, so their processes end: {own:?}");
        for process in own {
            end_process(process);
        }
    }

    pub(crate) fn keep_open_questions(&self, pages: Vec<SilentPage>) {
        for silent in pages {
            let SilentPage {
                tab,
                page,
                document,
                reply,
            } = silent;
            let shown = self.leave_question_shown(page);
            self.page_stays(&tab, page);
            let question = OpenQuestion {
                document,
                reply,
                shown,
            };
            self.bridge.lock().open_questions.insert(page, question);
        }
    }

    pub(crate) fn take_silent_page(&self, tab: &TabId, page: EngineTabId) -> Option<SilentPage> {
        let mut bridge = self.bridge.lock();
        let question = bridge.open_questions.remove(&page)?;
        let OpenQuestion {
            document,
            reply,
            shown,
        } = question;
        if shown {
            bridge.leave_states.insert(page, LeaveState::Prompting);
        }
        let tab = tab.clone();
        Some(SilentPage {
            tab,
            page,
            document,
            reply,
        })
    }

    fn take_open_question(&self, page: EngineTabId) -> Option<Reply<bool>> {
        let mut bridge = self.bridge.lock();
        let mut open = bridge.open_questions.remove(&page)?;
        if open.reply.try_take().is_some() {
            return None;
        }
        if open.shown {
            bridge.leave_states.insert(page, LeaveState::Prompting);
        }
        Some(open.reply)
    }

    pub(crate) fn leave_question_shown(&self, page: EngineTabId) -> bool {
        let coming = self.event_in_flight(&EngineEvent::ActivationRequested {
            tab: page,
            reason: "page".into(),
            from_other_app: false,
        });
        coming || self.bridge.lock().leave_states.get(&page) == Some(&LeaveState::Prompting)
    }
}

fn processes_of_only(tasks: &Value, hung: &[i64], going: &[i64]) -> Vec<u32> {
    let mut processes: HashMap<u32, (bool, bool)> = HashMap::new();
    for task in tasks["tasks"].as_array().into_iter().flatten() {
        let Some(process) = task["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok()) else {
            continue;
        };
        let (own, shared) = processes.entry(process).or_default();
        for tab in task["tabIds"].as_array().into_iter().flatten() {
            let Some(tab) = tab.as_i64() else {
                continue;
            };
            *own |= hung.contains(&tab) && task["type"] == "renderer";
            *shared |= !going.contains(&tab);
        }
    }
    let mut own: Vec<u32> = processes
        .into_iter()
        .filter(|(process, (own, shared))| {
            *own && !shared && *process > 1 && *process != std::process::id()
        })
        .map(|(process, _)| process)
        .collect();
    own.sort_unstable();
    own
}

#[cfg(not(test))]
use crate::platform::ending::end_child as end_process;

#[cfg(test)]
thread_local! {
    static ENDED: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn ended() -> Vec<u32> {
    ENDED.with_borrow(Clone::clone)
}

#[cfg(test)]
fn end_process(pid: u32) -> bool {
    ENDED.with_borrow_mut(|ended| ended.push(pid));
    true
}
