use super::bridge_read::{ReadEnd, read_end};
use super::*;
use crate::webkit::content_rules;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Source {
    profile: EngineProfileId,
    generation: u64,
}

pub(super) struct FilterTicket {
    source: Source,
    revision: u64,
}

impl FilterTicket {
    pub(super) fn current(&self, book: &BlockerBook, quitting: bool) -> bool {
        !quitting
            && book.read_source() == Some(self.source)
            && book.filter_revision == self.revision
    }
}

pub(super) struct Update {
    end: ReadEnd,
    changed: bool,
    pub(super) settings: Option<Value>,
    pub(super) filters: Option<(String, FilterTicket)>,
}

impl Update {
    fn skipped(end: ReadEnd) -> Self {
        Self {
            end,
            changed: false,
            settings: None,
            filters: None,
        }
    }
}

impl BlockerBook {
    pub(super) fn set_default(&mut self, profile: Option<EngineProfileId>) {
        if self.default_profile != profile {
            self.source_generation += 1;
            self.default_profile = profile;
        }
    }

    pub(super) fn read_source(&self) -> Option<Source> {
        Some(Source {
            profile: self.default_profile?,
            generation: self.source_generation,
        })
    }

    fn filters(&mut self, source: Source, text: String) -> (String, FilterTicket) {
        self.filter_revision += 1;
        (
            text,
            FilterTicket {
                source,
                revision: self.filter_revision,
            },
        )
    }

    pub(super) fn finish_read(
        &mut self,
        source: Source,
        quitting: bool,
        result: Result<Value, String>,
        launch: bool,
    ) -> Update {
        if quitting {
            return Update::skipped(ReadEnd::Failed);
        }
        if self.read_source() != Some(source) {
            return Update::skipped(ReadEnd::Moved);
        }
        let (mut view, filters) = match result {
            Ok(read) => match parse_state(&read) {
                Some(view) => (
                    view,
                    read.get("userFilters")
                        .and_then(Value::as_str)
                        .map(|text| self.filters(source, text.to_owned())),
                ),
                None => (unavailable(String::new(), "unavailable".into()), None),
            },
            Err(error) => (unavailable(String::new(), error), None),
        };
        let answered = view.stats.error.is_none();
        if launch
            && !answered
            && self
                .view
                .as_ref()
                .is_some_and(|view| view.stats.error.is_none())
        {
            return Update::skipped(ReadEnd::Answered);
        }
        keep_known_version(&mut view, self.view.as_ref());
        let settings = answered.then(|| webkit_settings(&view));
        let changed = self.view.as_ref() != Some(&view);
        self.view = Some(view);
        Update {
            end: read_end(source, self.read_source(), answered),
            changed,
            settings,
            filters,
        }
    }
}

impl AppCoordinator {
    pub(super) fn read_content_blocker(
        &self,
        deadline: Option<Instant>,
    ) -> Option<impl std::future::Future<Output = ReadEnd> + 'static> {
        if self.is_shutting_down() {
            return None;
        }
        self.blocker_default_profile()?;
        let source = self.bridge.lock().blocker.read_source()?;
        let user_filters = scripts::with_hiding_rules(content_rules::user_filters::READ_SCRIPT);
        let state = if deadline.is_some() {
            format!(
                "Promise.all([{}, {user_filters}]).then(([state, text]) => ({{ ...state, userFilters: text }}))",
                scripts::STATE
            )
        } else {
            scripts::STATE.into()
        };
        let read = self.blocker_call_with_submission(source.profile, state, true, None, deadline);
        let me = self.weak();
        Some(async move {
            let result = read.await;
            let Some(app) = me.upgrade() else {
                return ReadEnd::Failed;
            };
            let update = app.bridge.lock().blocker.finish_read(
                source,
                app.is_shutting_down(),
                result,
                deadline.is_some(),
            );
            if let Some(settings) = update.settings {
                content_rules::settings_changed(settings);
            }
            if update.changed {
                app.signal.emit(HostTopics::SITE);
            }
            let filters = if update.end == ReadEnd::Answered && deadline.is_none() {
                let read = app.blocker_call(source.profile, user_filters, true);
                drop(app);
                let result = read.await;
                let Some(app) = me.upgrade().filter(|app| !app.is_shutting_down()) else {
                    return ReadEnd::Failed;
                };
                let mut bridge = app.bridge.lock();
                if bridge.blocker.read_source() != Some(source) {
                    return ReadEnd::Moved;
                }
                match result {
                    Ok(Value::String(text)) => Some(bridge.blocker.filters(source, text)),
                    _ => None,
                }
            } else {
                update.filters
            };
            if let Some((text, ticket)) = filters {
                content_rules::user_filters_text_if(text, move || {
                    me.upgrade().is_some_and(|app| {
                        ticket.current(&app.bridge.lock().blocker, app.is_shutting_down())
                    })
                });
            }
            update.end
        })
    }
}
