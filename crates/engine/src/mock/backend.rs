use super::MockBrowserEngine;
use crate::ClipboardText;
use crate::error::EngineError;
use crate::reply::Reply;
use crate::types::EngineBackend;

pub(super) struct MockClipboard {
    text: String,
    private: bool,
}

impl MockBrowserEngine {
    pub fn reporting(self, backend: EngineBackend) -> Self {
        self.report_backend(backend);
        self
    }

    pub fn with_private_clipboard(self) -> Self {
        self.with_clipboard("", true)
    }

    pub fn with_system_clipboard(self, text: &str) -> Self {
        self.with_clipboard(text, false)
    }

    fn with_clipboard(self, text: &str, private: bool) -> Self {
        self.state.lock().clipboard = Some(MockClipboard {
            text: text.to_owned(),
            private,
        });
        self
    }

    pub fn report_backend(&self, backend: EngineBackend) {
        *self.reported_backend.write() = backend;
    }
}

impl ClipboardText for MockBrowserEngine {
    fn read_clipboard_text(&self, only_private: bool) -> Reply<String> {
        match &self.state.lock().clipboard {
            Some(clipboard) if clipboard.private || !only_private => {
                Reply::ok(clipboard.text.clone())
            }
            _ => Reply::err(EngineError::Unsupported("read the clipboard")),
        }
    }

    fn write_private_clipboard_text(&self, text: &str) {
        if let Some(clipboard) = &mut self.state.lock().clipboard
            && clipboard.private
        {
            clipboard.text = text.to_owned();
        }
    }
}
