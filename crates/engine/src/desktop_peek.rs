use super::*;

const LINK_KEYS: &str = "set the link peek keys";
const OTHER_SITES: &str = "peek links to other sites";

impl<T: DesktopTransport> DesktopEngine<T> {
    pub(super) fn send_link_keys(&self, peek: &str, split: &str) -> EngineResult<()> {
        self.send_peek_config(LINK_KEYS, json!({ "peek": peek, "split": split }))
    }

    pub(super) fn send_pages_peeking_other_sites(&self, pages: &[EngineTabId]) -> EngineResult<()> {
        let payload = {
            let state = self.shared.state.lock();
            let keys: Vec<&str> = pages
                .iter()
                .filter_map(|page| state.tab(*page).ok())
                .map(|entry| entry.key.as_str())
                .collect();
            json!({ "otherSitePages": keys })
        };
        self.send_peek_config(OTHER_SITES, payload)
    }

    fn send_peek_config(&self, what: &'static str, config: Value) -> EngineResult<()> {
        self.require_host(what)?;
        self.sync("peek.config", config, 0).map(|_| ())
    }
}
