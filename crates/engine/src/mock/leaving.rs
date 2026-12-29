use super::{LeaveAsker, MockBrowserEngine, MockState};
use crate::BrowserEngine as _;
use crate::commands::WindowCommand;
use crate::events::EngineEvent;
use crate::reply::Responder;
use crate::types::EngineTabId;

pub(super) struct AskedTab {
    responder: Responder<bool>,
    close_waits: bool,
}

impl LeaveAsker {
    pub(super) fn tab(responder: Responder<bool>) -> Self {
        Self::Tab(AskedTab {
            responder,
            close_waits: false,
        })
    }
}

impl MockState {
    pub(super) fn keep_alive_state(&self) -> &'static str {
        if self.started {
            self.keep_alive.unwrap_or("mock")
        } else {
            ""
        }
    }

    pub(super) fn closes_after_answer(&mut self, tab: EngineTabId) -> bool {
        let Some(LeaveAsker::Tab(asked)) = self.leave_prompts.get_mut(&tab) else {
            return false;
        };
        asked.close_waits = true;
        true
    }
}

impl MockBrowserEngine {
    pub fn refuse_terminate_answers(&self, refuse: bool) {
        self.state.lock().refuses_terminate_answers = refuse;
    }

    pub fn begin_quitting(&self) {
        self.state.lock().keep_alive = Some("trying_to_quit=1");
    }

    pub fn silent_page_requests(&self) -> Vec<(EngineTabId, i32)> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                super::MockCall::Tab(tab, crate::TabCommand::EndSilentPage { document }) => {
                    Some((tab, document))
                }
                _ => None,
            })
            .collect()
    }

    pub fn agreed_closes(&self) -> Vec<(EngineTabId, i32)> {
        self.state.lock().agreed_closes.clone()
    }

    pub fn leave_prompts(&self) -> Vec<EngineTabId> {
        self.state.lock().leave_prompts.keys().copied().collect()
    }

    pub fn fail_leave_prompt(&self, tab: EngineTabId, error: crate::EngineError) {
        let Some(LeaveAsker::Tab(asked)) = self.state.lock().leave_prompts.remove(&tab) else {
            panic!("{tab} has no pending page question");
        };
        asked.responder.send(Err(error));
    }

    pub fn answer_leave_prompt(&self, tab: EngineTabId, leave: bool) -> bool {
        let asker = self.state.lock().leave_prompts.remove(&tab);
        match asker {
            None => false,
            Some(LeaveAsker::Tab(asked)) => {
                asked.responder.send(Ok(leave));
                if asked.close_waits && leave {
                    let _ = self.close_now(tab);
                }
                true
            }
            Some(LeaveAsker::Window(window)) if leave => {
                if let Ok(entry) = self.state.lock().tab(tab) {
                    entry.info.asks_before_leaving = false;
                }
                let _ = self.window_command(window, WindowCommand::Close);
                true
            }
            Some(LeaveAsker::Window(window)) => {
                self.bus
                    .publish(EngineEvent::WindowCloseCancelled { window });
                true
            }
        }
    }
}
