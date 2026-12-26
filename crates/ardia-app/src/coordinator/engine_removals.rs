use ardia_engine::{DownloadCommand, Services};
use ardia_state::actions::{Action, Outcome};
use futures::StreamExt;
use futures::stream::FuturesUnordered;

use super::AppCoordinator;

impl AppCoordinator {
    pub(super) fn remove_engine_downloads(&self, outcome: &Outcome) {
        let engine_rows = outcome.removed_downloads.iter().filter(|d| {
            ardia_state::downloads::is_engine_download_id(d.id.as_str())
                && !crate::webkit::downloads::handles(d.id.as_str())
        });
        self.remove_from_engine(
            engine_rows.map(|d| (d.profile.as_deref().unwrap_or_default(), d.id.as_str())),
        );
    }

    pub(crate) fn remove_from_engine<'a>(
        &self,
        rows: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) {
        let Some(engine) = self.engine() else { return };
        let mut sent = Vec::new();
        let replies: FuturesUnordered<_> = rows
            .into_iter()
            .map(|(profile, id)| {
                sent.push(id.to_owned());
                let reply = Services::new(engine.as_ref(), profile)
                    .downloads()
                    .command(id, DownloadCommand::Remove);
                let id = id.to_owned();
                async move { (id, reply.await) }
            })
            .collect();
        if replies.is_empty() {
            return;
        }
        self.dispatch_quietly(Action::SettleDownloadAddresses(sent));
        let asked = replies.len();
        let me = self.weak();
        self.spawn(async move {
            let mut answered = replies.ready_chunks(asked);
            while let Some(answers) = answered.next().await {
                let ids: Vec<String> = answers
                    .into_iter()
                    .filter_map(|(id, answer)| match answer {
                        Ok(_) => Some(id),
                        Err(problem) => {
                            log::debug!("the engine kept a download the list let go of: {problem}");
                            None
                        }
                    })
                    .collect();
                if ids.is_empty() {
                    continue;
                }
                ardia_telemetry::counts::add(
                    "downloads_removed_from_engine_history",
                    ids.len() as u64,
                );
                if let Some(me) = me.upgrade() {
                    me.dispatch_quietly(Action::ForgetEngineRemovals { ids });
                }
            }
        });
    }
}
