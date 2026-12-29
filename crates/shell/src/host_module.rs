use std::collections::HashMap;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::Value as JsonValue;

use crate::engine::{CallId, Epoch, ErrorKind, ScriptError};
use crate::runtime::HostLink;

pub const BUILTIN_MODULES: &[&str] = &["ardia/ui", "ardia/ui/jsx-runtime", "ardia/widgets"];

pub type SyncHostFn = Arc<dyn Fn(Vec<JsonValue>) -> Result<JsonValue, String> + Send + Sync>;
pub type AsyncHostFn = Arc<dyn Fn(Vec<JsonValue>, Responder) + Send + Sync>;

#[derive(Clone)]
pub enum HostExportKind {
    Sync(SyncHostFn),
    Async(AsyncHostFn),
    Event,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signature {
    pub params: Vec<(String, String)>,
    pub returns: String,
}

impl Signature {
    pub fn new() -> Self {
        Self {
            params: Vec::new(),
            returns: "void".to_owned(),
        }
    }

    pub fn param(mut self, name: impl Into<String>, ts_type: impl Into<String>) -> Self {
        self.params.push((name.into(), ts_type.into()));
        self
    }

    pub fn opt_param(mut self, name: impl Into<String>, ts_type: impl Into<String>) -> Self {
        let mut name = name.into();
        if !name.ends_with('?') {
            name.push('?');
        }
        self.params.push((name, ts_type.into()));
        self
    }

    pub fn returns(mut self, ts_type: impl Into<String>) -> Self {
        self.returns = ts_type.into();
        self
    }
}

#[derive(Clone)]
pub struct HostExport {
    pub name: String,
    pub kind: HostExportKind,
    pub signature: Signature,
}

#[derive(Clone)]
pub struct HostModule {
    pub name: String,
    pub doc: Option<String>,
    pub exports: Vec<HostExport>,
    on_load: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl HostModule {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            doc: None,
            exports: Vec::new(),
            on_load: None,
        }
    }

    pub fn on_first_load(mut self, start: impl FnOnce() + Send + 'static) -> Self {
        let start = Mutex::new(Some(start));
        self.on_load = Some(Arc::new(move || {
            let start = start.lock().take();
            if let Some(start) = start {
                start();
            }
        }));
        self
    }

    pub(crate) fn load(&self) -> String {
        if let Some(on_load) = &self.on_load {
            on_load();
        }
        self.js_source()
    }

    pub fn doc(mut self, text: impl Into<String>) -> Self {
        self.doc = Some(text.into());
        self
    }

    pub fn sync_fn(
        mut self,
        name: impl Into<String>,
        signature: Signature,
        function: impl Fn(Vec<JsonValue>) -> Result<JsonValue, String> + Send + Sync + 'static,
    ) -> Self {
        self.exports.push(HostExport {
            name: name.into(),
            kind: HostExportKind::Sync(Arc::new(function)),
            signature,
        });
        self
    }

    pub fn async_fn(
        mut self,
        name: impl Into<String>,
        signature: Signature,
        function: impl Fn(Vec<JsonValue>, Responder) + Send + Sync + 'static,
    ) -> Self {
        self.exports.push(HostExport {
            name: name.into(),
            kind: HostExportKind::Async(Arc::new(function)),
            signature,
        });
        self
    }

    pub fn event(mut self, name: impl Into<String>, payload_ts: impl Into<String>) -> Self {
        self.exports.push(HostExport {
            name: name.into(),
            kind: HostExportKind::Event,
            signature: Signature::new().param("payload", payload_ts),
        });
        self
    }

    pub fn validate(&self) -> Result<(), String> {
        let name = self.name.as_str();
        if name.is_empty()
            || name.len() > 128
            || name.starts_with(['.', '/'])
            || name.contains(['\\', ':', '\0', '"', '\''])
            || name.chars().any(char::is_whitespace)
        {
            return Err(format!(
                "host module name {name:?} is not a bare module specifier"
            ));
        }
        if BUILTIN_MODULES.contains(&name) {
            return Err(format!(
                "host module name {name:?} is reserved by ardia-shell"
            ));
        }
        let mut seen = HashMap::new();
        for export in &self.exports {
            if !is_identifier(&export.name) {
                return Err(format!(
                    "{name}: export {:?} is not a valid JavaScript identifier",
                    export.name
                ));
            }
            if seen.insert(export.name.as_str(), ()).is_some() {
                return Err(format!(
                    "{name}: export {:?} is declared twice",
                    export.name
                ));
            }
        }
        Ok(())
    }

    pub fn js_source(&self) -> String {
        let module = json_string(&self.name);
        let mut prefix = String::from("__ardia_h");
        while self
            .exports
            .iter()
            .any(|export| export.name.starts_with(&prefix))
        {
            prefix.push('_');
        }
        let bridge = format!("{prefix}b");
        let mut source = format!("const {bridge} = globalThis.__ardiaHost;\n");
        for (index, export) in self.exports.iter().enumerate() {
            let name = &export.name;
            let local = format!("{prefix}{index}");
            let call = json_string(name);
            let _ = match export.kind {
                HostExportKind::Sync(_) => writeln!(
                    source,
                    "function {local}(...args) {{ return {bridge}.callSync({module}, {call}, args); }}\nexport {{ {local} as {name} }};"
                ),
                HostExportKind::Async(_) => writeln!(
                    source,
                    "function {local}(...args) {{ return {bridge}.callAsync({module}, {call}, args); }}\nexport {{ {local} as {name} }};"
                ),
                HostExportKind::Event => writeln!(
                    source,
                    "const {local} = {bridge}.event({module}, {call});\nexport {{ {local} as {name} }};"
                ),
            };
        }
        source
    }
}

pub fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

const RESERVED: &[&str] = &[
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

pub fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_' || first == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && name.len() <= 128
        && !RESERVED.contains(&name)
}

pub struct HostRegistry {
    modules: Vec<HostModule>,
    by_name: HashMap<String, usize>,
}

impl HostRegistry {
    pub fn new(modules: Vec<HostModule>) -> Result<Self, ScriptError> {
        let mut by_name = HashMap::new();
        for (index, module) in modules.iter().enumerate() {
            module
                .validate()
                .map_err(|message| ScriptError::new(ErrorKind::Link, message))?;
            if by_name.insert(module.name.clone(), index).is_some() {
                return Err(ScriptError::new(
                    ErrorKind::Link,
                    format!("host module {:?} is registered twice", module.name),
                ));
            }
        }
        Ok(Self { modules, by_name })
    }

    pub fn empty() -> Self {
        Self {
            modules: Vec::new(),
            by_name: HashMap::new(),
        }
    }

    pub fn modules(&self) -> &[HostModule] {
        &self.modules
    }

    pub fn get(&self, name: &str) -> Option<&HostModule> {
        self.by_name.get(name).map(|index| &self.modules[*index])
    }

    fn export(&self, module: &str, name: &str) -> Option<&HostExport> {
        self.get(module)?
            .exports
            .iter()
            .find(|item| item.name == name)
    }

    pub fn call_sync(&self, module: &str, name: &str, args_json: &str) -> String {
        let outcome = match self.export(module, name).map(|export| &export.kind) {
            Some(HostExportKind::Sync(function)) => match parse_args(args_json) {
                Ok(args) => catch_unwind(AssertUnwindSafe(|| function(args)))
                    .unwrap_or_else(|_| Err(format!("{module}.{name} panicked in the host"))),
                Err(error) => Err(error),
            },
            _ => Err(format!(
                "{module}.{name} is not a synchronous host function"
            )),
        };
        encode_outcome(outcome)
    }

    pub fn call_async(
        &self,
        epoch: Epoch,
        call: CallId,
        module: &str,
        name: &str,
        args_json: &str,
        link: &HostLink,
    ) {
        let responder = Responder::new(epoch, call, link.clone());
        match self.export(module, name).map(|export| &export.kind) {
            Some(HostExportKind::Async(function)) => match parse_args(args_json) {
                Ok(args) => {
                    let function = function.clone();
                    let label = format!("{module}.{name}");
                    let guard = link.clone();
                    if catch_unwind(AssertUnwindSafe(move || function(args, responder))).is_err() {
                        guard.settle(epoch, call, Err(format!("{label} panicked in the host")));
                    }
                }
                Err(error) => responder.reject(error),
            },
            _ => responder.reject(format!(
                "{module}.{name} is not an asynchronous host function"
            )),
        }
    }
}

pub const MAX_HOST_ARGS_BYTES: usize = 16 * 1024 * 1024 + 64 * 1024;

fn parse_args(args_json: &str) -> Result<Vec<JsonValue>, String> {
    if args_json.len() > MAX_HOST_ARGS_BYTES {
        return Err(format!(
            "arguments exceed the {MAX_HOST_ARGS_BYTES}-byte limit"
        ));
    }
    serde_json::from_str::<Vec<JsonValue>>(args_json)
        .map_err(|error| format!("arguments are not JSON-serialisable: {error}"))
}

fn encode_outcome(outcome: Result<JsonValue, String>) -> String {
    let wrapped = match outcome {
        Ok(value) => serde_json::json!({ "v": value }),
        Err(message) => serde_json::json!({ "e": message }),
    };
    serde_json::to_string(&wrapped).unwrap_or_else(|_| "{\"e\":\"unencodable result\"}".to_owned())
}

pub struct Responder {
    epoch: Epoch,
    call: CallId,
    link: HostLink,
    settled: bool,
}

impl Responder {
    fn new(epoch: Epoch, call: CallId, link: HostLink) -> Self {
        Self {
            epoch,
            call,
            link,
            settled: false,
        }
    }

    pub fn resolve(mut self, value: JsonValue) {
        self.settled = true;
        let encoded = serde_json::to_string(&value).unwrap_or_else(|_| "null".to_owned());
        self.link.settle(self.epoch, self.call, Ok(encoded));
    }

    pub fn reject(mut self, message: impl Into<String>) {
        self.settled = true;
        self.link.settle(self.epoch, self.call, Err(message.into()));
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        if !self.settled {
            self.link.settle(
                self.epoch,
                self.call,
                Err("the host dropped this call without answering".to_owned()),
            );
        }
    }
}

#[derive(Clone)]
pub struct HostEmitter {
    module: Arc<str>,
    event: Arc<str>,
    link: HostLink,
}

impl HostEmitter {
    pub(crate) fn new(module: &str, event: &str, link: HostLink) -> Self {
        Self {
            module: Arc::from(module),
            event: Arc::from(event),
            link,
        }
    }

    pub fn emit(&self, payload: &JsonValue) -> bool {
        let encoded = serde_json::to_string(payload).unwrap_or_else(|_| "null".to_owned());
        self.link.emit(&self.module, &self.event, encoded)
    }

    pub fn emit_waiting(
        &self,
        payload: &JsonValue,
        give_up: std::time::Instant,
        wanted: &dyn Fn() -> bool,
        keep_waiting: &dyn Fn() -> bool,
    ) -> crate::runtime::Emitted {
        let encoded = serde_json::to_string(payload).unwrap_or_else(|_| "null".to_owned());
        self.link.emit_waiting(
            &self.module,
            &self.event,
            encoded,
            give_up,
            wanted,
            keep_waiting,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_rejects_bad_names() {
        assert!(HostModule::new("ardia/ui").validate().is_err());
        assert!(HostModule::new("./x").validate().is_err());
        assert!(
            HostModule::new("ok")
                .sync_fn("default", Signature::new(), |_| Ok(JsonValue::Null))
                .validate()
                .is_err()
        );
        assert!(
            HostModule::new("ok")
                .event("a b", "number")
                .validate()
                .is_err()
        );
        assert!(
            HostModule::new("ok")
                .event("tick", "number")
                .event("tick", "number")
                .validate()
                .is_err()
        );
        assert!(
            HostModule::new("ardia/test")
                .event("tick", "number")
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn sync_calls_encode_values_errors_and_panics() {
        let registry = HostRegistry::new(vec![
            HostModule::new("m")
                .sync_fn("add", Signature::new(), |args| {
                    let sum: f64 = args.iter().filter_map(JsonValue::as_f64).sum();
                    Ok(serde_json::json!(sum))
                })
                .sync_fn("fail", Signature::new(), |_| Err("nope".to_owned()))
                .sync_fn("boom", Signature::new(), |_| panic!("host bug")),
        ])
        .unwrap();
        assert_eq!(registry.call_sync("m", "add", "[1,2]"), r#"{"v":3.0}"#);
        assert_eq!(registry.call_sync("m", "fail", "[]"), r#"{"e":"nope"}"#);
        assert!(registry.call_sync("m", "boom", "[]").contains("panicked"));
        assert!(
            registry
                .call_sync("m", "missing", "[]")
                .contains("not a synchronous")
        );
    }

    #[test]
    fn generated_source_exports_every_declared_name() {
        let module = HostModule::new("ardia/test")
            .sync_fn("add", Signature::new(), |_| Ok(JsonValue::Null))
            .async_fn("later", Signature::new(), |_, responder| {
                responder.resolve(JsonValue::Null)
            })
            .event("tick", "number");
        let source = module.js_source();
        assert!(source.contains(" as add };"), "{source}");
        assert!(source.contains(" as later };"), "{source}");
        assert!(source.contains(" as tick };"), "{source}");
    }
}
