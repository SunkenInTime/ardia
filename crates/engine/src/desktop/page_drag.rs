use std::time::Duration;

use serde_json::{Value, json};

use super::{DesktopEngine, DesktopTransport};
use crate::reply::Reply;
use crate::types::EngineTabId;
use crate::wire_engine::{WireTarget::Tab, WireTransport, decode_devtools_result};

const LISTENERS: &str = include_str!("../page_drag_listeners.js");
const DEADLINE: Duration = Duration::from_millis(500);

impl<T: DesktopTransport> DesktopEngine<T> {
    pub(super) fn page_drag_hit(&self, tab: EngineTabId, code: &str) -> Reply<bool> {
        let expression = LISTENERS.replace("__HIT__", code.trim());
        self.wire_async(
            Tab(tab),
            json!({
                "op": "devToolsCall",
                "method": "Runtime.evaluate",
                "params": {
                    "expression": expression,
                    "includeCommandLineAPI": true,
                    "returnByValue": true,
                    "silent": true,
                },
                "timeoutSeconds": DEADLINE.as_secs_f64(),
            }),
            |answer| {
                let answer = decode_devtools_result(answer, true)?;
                Ok(answer.pointer("/result/value").and_then(Value::as_bool) == Some(true))
            },
        )
    }
}
