use std::sync::atomic::Ordering;

use serde_json::Value;

use super::{Bridge, BridgeEvent, Client, LocalSink, Outlet, incoming};

impl Bridge {
    pub fn attach_local(&self, label: &str, sink: LocalSink) -> Result<u64, String> {
        if self.is_closed() {
            return Err("the bridge is closed".into());
        }
        let id = self.shared.next.fetch_add(1, Ordering::AcqRel);
        self.shared.clients.lock().insert(
            id,
            Client {
                extension: label.to_owned(),
                outlet: Outlet::Local(sink),
                authed: true,
            },
        );
        (self.shared.events)(BridgeEvent::Connected {
            client: id,
            extension: label.to_owned(),
        });
        Ok(id)
    }

    pub fn local_incoming(&self, client: u64, frame: &Value) -> bool {
        let local = self
            .shared
            .clients
            .lock()
            .get(&client)
            .is_some_and(|known| matches!(known.outlet, Outlet::Local(_)));
        let event = local
            .then(|| incoming(client, &frame.to_string()))
            .flatten();
        match event {
            Some(event) if !self.is_closed() => {
                (self.shared.events)(event);
                true
            }
            _ => false,
        }
    }
}
