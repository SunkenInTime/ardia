use std::collections::BTreeMap;

use ardia_engine_ipc::{BackpressureError, Command, CommandSeq};

use crate::{EngineError, EngineResult, EngineTabId};

#[derive(Debug, Default)]
struct Page {
    url: String,
    resize: Option<Command>,
    url_waits: bool,
    resize_waits: bool,
    load: Option<CommandSeq>,
}

#[derive(Debug, Default)]
pub(super) struct Pages {
    open: BTreeMap<EngineTabId, Page>,
    closing: Vec<EngineTabId>,
    acked: Option<CommandSeq>,
}

fn navigate(tab: EngineTabId, url: &str) -> Command {
    Command::Navigate {
        tab: tab.get(),
        url: url.to_owned(),
    }
}

impl Pages {
    pub(super) fn contains(&self, tab: EngineTabId) -> bool {
        self.open.contains_key(&tab)
    }

    pub(super) fn load(&mut self, tab: EngineTabId, url: String) -> EngineResult<()> {
        if url.trim().is_empty() {
            return Err(EngineError::bad_argument("an empty URL can't load"));
        }
        if !navigate(tab, &url).fits_in_a_frame() {
            return Err(EngineError::bad_argument(
                "the URL is too long for the engine process",
            ));
        }
        let page = self.open.entry(tab).or_default();
        page.url = url;
        page.url_waits = true;
        Ok(())
    }

    pub(super) fn resize(&mut self, tab: EngineTabId, resize: Command) {
        if let Some(page) = self.open.get_mut(&tab)
            && page.resize.as_ref() != Some(&resize)
        {
            page.resize = Some(resize);
            page.resize_waits = true;
        }
    }

    pub(super) fn close(&mut self, tab: EngineTabId) {
        if self.open.remove(&tab).is_some() {
            self.closing.push(tab);
        }
    }

    pub(super) fn replay(&mut self) {
        self.acked = None;
        for page in self.open.values_mut() {
            page.url_waits = true;
        }
        self.resurface();
    }

    pub(super) fn resurface(&mut self) {
        for page in self.open.values_mut() {
            page.resize_waits = page.resize.is_some();
        }
    }

    pub(super) fn acknowledged(&mut self, seq: CommandSeq) {
        self.acked = self.acked.max(Some(seq));
    }

    pub(super) fn committed(&mut self, tab: EngineTabId, url: &str) -> bool {
        self.committed_after(self.acked, tab, url)
    }

    pub(super) fn committed_after(
        &mut self,
        acked: Option<CommandSeq>,
        tab: EngineTabId,
        url: &str,
    ) -> bool {
        let Some(page) = self.open.get_mut(&tab) else {
            return false;
        };
        if !page.url_waits && page.load <= acked && navigate(tab, url).fits_in_a_frame() {
            page.url = url.to_owned();
        }
        true
    }

    pub(super) fn flush(
        &mut self,
        mut submit: impl FnMut(Command) -> Result<CommandSeq, BackpressureError>,
    ) -> Result<(), BackpressureError> {
        while let Some(tab) = self.closing.last() {
            submit(Command::Close { tab: tab.get() })?;
            self.closing.pop();
        }
        for (tab, page) in &mut self.open {
            if page.url_waits {
                page.load = Some(submit(navigate(*tab, &page.url))?);
                page.url_waits = false;
            }
            if page.resize_waits
                && let Some(resize) = &page.resize
            {
                submit(resize.clone())?;
                page.resize_waits = false;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
