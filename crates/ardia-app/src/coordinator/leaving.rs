use std::sync::{Arc, Weak};
use std::time::Duration;

use ardia_engine::{
    BrowserEngine, EngineError, EngineEvent, EngineResult, EngineTabId, Reply, TabCommand, TabInfo,
};
use ardia_state::TabId;
use futures::future::{Either, select};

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
    Replied(Decision),
    Silent(SilentPage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Leaves,
    Stays,
    Gone,
}

pub(crate) struct SilentPage {
    tab: TabId,
    page: EngineTabId,
    document: Option<i32>,
    reply: Reply<bool>,
}

fn gone(page: EngineTabId, info: &EngineResult<TabInfo>) -> bool {
    match info {
        Ok(info) => info.closed,
        Err(EngineError::UnknownTab(id)) => *id == page,
        Err(_) => false,
    }
}

pub(crate) fn needs_question(engine: &Arc<dyn BrowserEngine>, page: EngineTabId) -> bool {
    match engine.tab_info(page) {
        Ok(info) => !info.closed && info.asks_before_leaving,
        Err(EngineError::UnknownTab(id)) if id == page => false,
        Err(_) => true,
    }
}

fn decision(
    engine: &Arc<dyn BrowserEngine>,
    page: EngineTabId,
    reply: EngineResult<bool>,
) -> Decision {
    match reply {
        Ok(true) => Decision::Leaves,
        Ok(false) => Decision::Stays,
        Err(_) if gone(page, &engine.tab_info(page)) => Decision::Gone,
        Err(_) => Decision::Stays,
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
        return Answer::Replied(Decision::Stays);
    };
    let (document, mut reply) = app
        .take_open_question(page)
        .unwrap_or_else(|| (document_of(engine, page), engine.ask_before_leaving(page)));
    let clock = app.clock();
    drop(app);
    let limit = std::pin::pin!(clock.sleep("page leave answer", ANSWER_LIMIT));
    if let Either::Left((given, _)) = select(&mut reply, limit).await {
        return Answer::Replied(decision(engine, page, given));
    }
    if question_shown(me, page)
        && let Either::Left((given, _)) = select(&mut reply, std::pin::pin!(gone.clone())).await
    {
        return Answer::Replied(decision(engine, page, given));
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
        let answered = answered_late(me, silent, gone).await;
        let Some(app) = me.upgrade() else {
            break;
        };
        if let Some((page, reply)) = answered {
            match decision(engine, page.page, reply) {
                Decision::Leaves => {
                    app.page_leaves(page.page, page.document);
                    leaving.push((page.tab, page.page));
                }
                Decision::Stays => {
                    app.page_stays(&page.tab, page.page);
                    staying.push(page.tab);
                }
                Decision::Gone => app.page_stays(&page.tab, page.page),
            }
            continue;
        }
        let closing = closes(&app, staying);
        let (ending, kept) = std::mem::take(silent)
            .into_iter()
            .partition(|page: &SilentPage| ends(&app, &closing, page));
        *silent = kept;
        for page in &ending {
            if let Some(document) = page.document
                && !app.leave_question_shown(page.page)
            {
                let command = TabCommand::EndSilentPage { document };
                if let Err(error) = engine.tab_command(page.page, command) {
                    log::warn!("Could not end silent page {}: {error}", page.page);
                }
            }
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
) -> Option<(SilentPage, EngineResult<bool>)> {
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
            return Some((silent.remove(index), given));
        }
    }
    None
}

fn question_shown(me: &Weak<AppCoordinator>, page: EngineTabId) -> bool {
    me.upgrade()
        .is_some_and(|app| app.leave_question_shown(page))
}

impl AppCoordinator {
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

    fn take_open_question(&self, page: EngineTabId) -> Option<(Option<i32>, Reply<bool>)> {
        let mut bridge = self.bridge.lock();
        let mut open = bridge.open_questions.remove(&page)?;
        if open.reply.try_take().is_some() {
            return None;
        }
        if open.shown {
            bridge.leave_states.insert(page, LeaveState::Prompting);
        }
        Some((open.document, open.reply))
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
