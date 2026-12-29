use std::sync::Arc;

use super::{DesktopEngine, DesktopTransport, EngineError, Reply, Value, json};
use crate::types::EngineBackend;
use crate::wire_engine::acknowledged;
use crate::{BrowserEngine, ClipboardText};

impl<T: DesktopTransport> ClipboardText for DesktopEngine<T> {
    fn read_clipboard_text(&self, only_private: bool) -> Reply<String> {
        if self.backend() != EngineBackend::Linux {
            self.shared.note_unsupported_op();
            return Reply::err(EngineError::Unsupported("read the clipboard"));
        }
        if let Err(error) = self
            .on_owner()
            .and_then(|_| self.require_host("read the clipboard"))
            .and_then(|_| self.require_private_clipboard(only_private))
        {
            return Reply::err(error);
        }
        let (responder, reply) = Reply::channel();
        let shared = Arc::downgrade(&self.shared);
        self.transport.host_call(
            "engine.op",
            &json!({ "op": "readClipboardText" }),
            0,
            Box::new(move |result| {
                if matches!(&result, Err(EngineError::Unsupported(_)))
                    && let Some(shared) = shared.upgrade()
                {
                    shared.note_unsupported_op();
                }
                responder.send(result.and_then(|answer| {
                    answer
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .ok_or_else(|| {
                            EngineError::BadReply(format!(
                                "readClipboardText answered {answer} without text"
                            ))
                        })
                }))
            }),
        );
        reply
    }

    fn write_private_clipboard_text(&self, text: &str) {
        let ready = if self.backend() != EngineBackend::Linux {
            Err(EngineError::Unsupported("write the clipboard"))
        } else {
            self.require_private_clipboard(true)
        };
        if let Err(error) = ready {
            log::warn!("the engine did not take the app's copy: {error}");
            return;
        }
        self.transport.host_call(
            "engine.op",
            &json!({ "op": "writeClipboardText", "text": text }),
            0,
            Box::new(|result| {
                if let Err(error) =
                    result.and_then(|answer| acknowledged("writeClipboardText", &answer))
                {
                    log::warn!("the engine did not take the app's copy: {error}");
                }
            }),
        );
    }
}
