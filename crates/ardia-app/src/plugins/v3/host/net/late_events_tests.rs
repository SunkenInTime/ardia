use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use ardia_shell::{HostModule, MemorySource, RuntimeConfig, ShellRuntime, Signature};
use parking_lot::Mutex;
use serde_json::{Value, json};

use super::super::{CtxParts, Loaded, PluginCtx};
use super::{MODULE, connections, module};
use crate::plugins::v3::event_journal::EventJournal;
use crate::plugins::v3::grants::Effective;
use crate::plugins::v3::manifest::parse;
use crate::plugins::v3::test_support::{NoBrowser, Quiet};

pub(super) const WAIT: Duration = Duration::from_secs(20);

const PLUGIN: &str = r#"
import { chunk, end, fetch, message } from "ardia/net";
import { hold, holding, load, tell } from "test/probe";
holding.on(() => hold());
chunk.on((got) => tell("chunk", got.data));
end.on((got) => tell("end", got.error ?? ""));
message.on((got) => tell("message", got.data));
load.on(async (url) => tell("open", String((await fetch(url, { stream: true })).id)));
"#;

pub(super) struct Plugin {
    pub(super) ctx: Arc<PluginCtx>,
    pub(super) release: Sender<()>,
    runtime: ShellRuntime,
    entered: Receiver<()>,
    told: Receiver<(String, String)>,
    _folder: tempfile::TempDir,
}

impl Plugin {
    pub(super) fn start() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_path_buf();
        let ctx = PluginCtx::new(CtxParts {
            id: "late".into(),
            dir: root.clone(),
            storage_dir: root.clone(),
            config_dir: root,
            manifest: parse(r#"{"manifest":3,"id":"late","name":"Late","main":"main.js"}"#)
                .unwrap(),
            effective: Effective::default(),
            isolated: true,
            env: Arc::new(NoBrowser),
            ui: Arc::new(Quiet),
            theme: Arc::default(),
            cdp_routes: Arc::default(),
            journal: Arc::new(EventJournal::in_memory()),
            profile_gate: Arc::default(),
            clearing: Arc::default(),
            loaded: Loaded::starting(None),
        });
        let (tell, told) = channel();
        let (enter, entered) = channel();
        let (release, released) = channel::<()>();
        let (tell, enter, released) = (Mutex::new(tell), Mutex::new(enter), Mutex::new(released));
        let probe = HostModule::new("test/probe")
            .event("holding", "null")
            .event("load", "string")
            .sync_fn("hold", Signature::new(), move |_| {
                let _ = enter.lock().send(());
                let _ = released.lock().recv_timeout(WAIT);
                Ok(Value::Null)
            })
            .sync_fn(
                "tell",
                Signature::new()
                    .param("kind", "string")
                    .param("data", "string"),
                move |args| {
                    let text = |at: usize| args[at].as_str().unwrap().to_owned();
                    let _ = tell.lock().send((text(0), text(1)));
                    Ok(Value::Null)
                },
            );
        let net = module(&ctx);
        let source = MemorySource::new().with("main.js", PLUGIN);
        let config = RuntimeConfig::memory(source)
            .host_module(net.clone())
            .host_module(probe);
        let runtime = ShellRuntime::spawn(config).unwrap();
        ctx.attach(&runtime, &[net]);
        runtime.load_blocking("main.js", WAIT).unwrap();
        Self {
            ctx,
            release,
            runtime,
            entered,
            told,
            _folder: folder,
        }
    }

    fn send(&self, event: &str, payload: &Value) {
        let probe = self.runtime.emitter("test/probe", event).unwrap();
        assert!(probe.emit(payload));
    }

    pub(super) fn keep_busy_with_a_full_queue(&self) {
        self.send("holding", &Value::Null);
        self.entered.recv_timeout(WAIT).unwrap();
        for size in [1024 * 1024, 1024, 0] {
            let filler = json!("x".repeat(size));
            while self.ctx.emit(MODULE, "data", &filler) {}
        }
    }

    fn next(&self) -> (String, String) {
        self.told.recv_timeout(WAIT).unwrap()
    }

    pub(super) fn all_told(&self) -> Vec<(String, String)> {
        assert!(self.runtime.barrier(WAIT));
        self.told.try_iter().collect()
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        let _ = self.release.send(());
        self.ctx.teardown.close();
        self.ctx.detach();
        self.runtime.shutdown(WAIT);
    }
}

#[test]
fn a_chunk_that_comes_after_an_abort_is_dropped_and_the_end_says_aborted() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (go, wait_for_go) = channel::<()>();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            request.push(byte[0]);
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
            .unwrap();
        wait_for_go.recv_timeout(WAIT).unwrap();
        stream.write_all(b"4\r\nlate\r\n").unwrap();
        let _ = wait_for_go.recv_timeout(WAIT);
    });
    let plugin = Plugin::start();
    plugin.send("load", &json!(url));
    let (kind, id) = plugin.next();
    assert_eq!(kind, "open");
    let abort_not_seen_yet = connections(&plugin.ctx).remove(id.parse().unwrap());
    assert!(abort_not_seen_yet.is_some());
    go.send(()).unwrap();
    let aborted = ("end".to_owned(), "the request was aborted".to_owned());
    assert_eq!(plugin.next(), aborted);
    assert_eq!(plugin.all_told(), []);
    drop((abort_not_seen_yet, go));
    server.join().unwrap();
}
