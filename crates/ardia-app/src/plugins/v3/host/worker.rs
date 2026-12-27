use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ardia_shell::{EngineLimits, HostEmitter, HostModule, RuntimeConfig, ShellRuntime, Signature};
use parking_lot::Mutex;
use serde_json::{Value, json};

use super::{PluginCtx, STOPPED, number_arg, text_arg, worker_modules};
use crate::plugins::v3::manifest::valid_entry;

pub const MODULE: &str = "ardia/worker";
pub const SELF_MODULE: &str = "ardia/worker/self";
pub const MAX_WORKERS: usize = 8;
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
pub const WORKER_MEMORY_BYTES: usize = 512 * 1024 * 1024;
pub const WORKER_TURN_BUDGET: Duration = Duration::from_secs(10);
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
pub const STOP_TIMEOUT: Duration = Duration::from_secs(2);

struct Worker {
    ctx: Arc<PluginCtx>,
    runtime: ShellRuntime,
    inbox: HostEmitter,
}

impl Worker {
    fn shutdown(self) {
        self.ctx.teardown.close();
        self.ctx.detach();
        self.runtime.shutdown(STOP_TIMEOUT);
    }
}

#[derive(Default)]
struct Book {
    live: HashMap<u64, Worker>,
    active: usize,
}

struct WorkerSlot(Arc<Workers>);

impl Drop for WorkerSlot {
    fn drop(&mut self) {
        let mut book = self.0.book.lock();
        book.active = book.active.saturating_sub(1);
    }
}

#[derive(Default)]
struct Workers {
    next: AtomicU64,
    book: Mutex<Book>,
}

impl Workers {
    fn reserve(self: &Arc<Self>) -> Option<WorkerSlot> {
        let mut book = self.book.lock();
        if book.active >= MAX_WORKERS {
            return None;
        }
        book.active += 1;
        Some(WorkerSlot(Arc::clone(self)))
    }

    fn settle(&self, id: u64, worker: Worker, alive: impl FnOnce() -> bool) -> Option<Worker> {
        let mut book = self.book.lock();
        if !alive() {
            return Some(worker);
        }
        book.live.insert(id, worker);
        None
    }

    fn stop(&self, id: u64) -> bool {
        let worker = self.book.lock().live.remove(&id);
        match worker {
            Some(worker) => {
                worker.shutdown();
                true
            }
            None => false,
        }
    }

    fn stop_all(&self) {
        let all: Vec<Worker> = self
            .book
            .lock()
            .live
            .drain()
            .map(|(_, worker)| worker)
            .collect();
        for worker in all {
            worker.shutdown();
        }
    }
}

fn checked_message(value: Option<&Value>) -> Result<Value, String> {
    let value = value.cloned().unwrap_or(Value::Null);
    let size = serde_json::to_vec(&value)
        .map(|bytes| bytes.len())
        .unwrap_or(usize::MAX);
    if size > MAX_MESSAGE_BYTES {
        return Err(format!(
            "a worker message is at most {} KB",
            MAX_MESSAGE_BYTES / 1024
        ));
    }
    Ok(value)
}

fn self_module(ctx: &Arc<PluginCtx>, id: u64) -> HostModule {
    let parent = Arc::downgrade(ctx);
    HostModule::new(SELF_MODULE)
        .doc("Inside a worker: talks to the plugin that started it.")
        .sync_fn(
            "post",
            Signature::new().param("data", "unknown").returns("boolean"),
            move |args| {
                let data = checked_message(args.first())?;
                let delivered = parent.upgrade().is_some_and(|ctx| {
                    ctx.emit(MODULE, "message", &json!({ "id": id, "data": data }))
                });
                Ok(Value::Bool(delivered))
            },
        )
        .event("message", "unknown")
}

fn launch(ctx: &Arc<PluginCtx>, id: u64, entry: &str, slot: WorkerSlot) -> Result<Worker, String> {
    let worker_ctx = ctx.for_worker();
    {
        let weak_worker = Arc::downgrade(&worker_ctx);
        ctx.teardown.on_close(Box::new(move || {
            if let Some(worker) = weak_worker.upgrade() {
                worker.teardown.close();
            }
        }));
    }
    if !ctx.alive() {
        worker_ctx.teardown.close();
        return Err(STOPPED.into());
    }
    let modules = worker_modules(&worker_ctx);
    let mut config = RuntimeConfig::new(ctx.loaded.source(&ctx.dir))
        .limits(EngineLimits {
            memory_bytes: WORKER_MEMORY_BYTES,
            turn_budget: WORKER_TURN_BUDGET,
            ..EngineLimits::default()
        })
        .host_module(self_module(ctx, id))
        .on_exit(move || drop(slot));
    for module in &modules {
        config = config.host_module(module.clone());
    }
    config.thread_name = format!("ardia-plugin-worker-{}", ctx.id);
    let runtime = ShellRuntime::spawn(config).map_err(|error| {
        worker_ctx.teardown.close();
        error.message
    })?;
    worker_ctx.attach(&runtime, &modules);
    if let Err(error) = runtime.load_blocking(entry, LOAD_TIMEOUT) {
        worker_ctx.teardown.close();
        worker_ctx.detach();
        runtime.shutdown(STOP_TIMEOUT);
        return Err(format!("the worker didn't load: {}", error.message));
    }
    let Some(inbox) = runtime.emitter(SELF_MODULE, "message") else {
        worker_ctx.teardown.close();
        worker_ctx.detach();
        runtime.shutdown(STOP_TIMEOUT);
        return Err("the worker has no inbox".into());
    };
    Ok(Worker {
        ctx: worker_ctx,
        runtime,
        inbox,
    })
}

fn start(ctx: &Arc<PluginCtx>, workers: &Arc<Workers>, args: &[Value]) -> Result<Value, String> {
    if !ctx.alive() {
        return Err(STOPPED.into());
    }
    let entry = text_arg(args, 0, "module")?;
    if !valid_entry(&entry) {
        return Err(
            "module must be a relative .ts, .tsx, .js or .jsx path inside the plugin".into(),
        );
    }
    let Some(slot) = workers.reserve() else {
        return Err(format!("a plugin runs at most {MAX_WORKERS} workers"));
    };
    let id = workers.next.fetch_add(1, Ordering::Relaxed) + 1;
    let worker = launch(ctx, id, &entry, slot)?;
    if let Some(refused) = workers.settle(id, worker, || ctx.alive()) {
        refused.shutdown();
        return Err(STOPPED.into());
    }
    ardia_telemetry::plugins_v3::note(ardia_telemetry::plugins_v3::Event::WorkerStarted);
    Ok(json!({ "id": id }))
}

pub fn module(ctx: &Arc<PluginCtx>) -> HostModule {
    let workers = Arc::new(Workers::default());
    {
        let workers = Arc::clone(&workers);
        ctx.teardown.on_close(Box::new(move || {
            workers.stop_all();
        }));
    }
    let start_ctx = Arc::clone(ctx);
    let start_workers = Arc::clone(&workers);
    let post_workers = Arc::clone(&workers);
    let stop_ctx = Arc::clone(ctx);
    let stop_workers = Arc::clone(&workers);
    HostModule::new(MODULE)
        .doc("Runs a module on its own thread and VM, with messages both ways.")
        .async_fn(
            "start",
            Signature::new()
                .param("module", "string")
                .returns("{ id: number }"),
            move |args, responder| {
                let workers = Arc::clone(&start_workers);
                start_ctx.io(responder, move |ctx| start(ctx, &workers, &args));
            },
        )
        .sync_fn(
            "post",
            Signature::new()
                .param("id", "number")
                .param("data", "unknown")
                .returns("boolean"),
            move |args| {
                let id = number_arg(&args, 0, "id")?;
                let data = checked_message(args.get(1))?;
                let book = post_workers.book.lock();
                let worker = book
                    .live
                    .get(&id)
                    .ok_or_else(|| format!("there's no worker {id}"))?;
                Ok(Value::Bool(worker.inbox.emit(&data)))
            },
        )
        .async_fn(
            "terminate",
            Signature::new().param("id", "number").returns("boolean"),
            move |args, responder| {
                let workers = Arc::clone(&stop_workers);
                stop_ctx.io(responder, move |_| {
                    Ok(Value::Bool(workers.stop(number_arg(&args, 0, "id")?)))
                });
            },
        )
        .event("message", "{ id: number; data: unknown }")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_slots_stay_reserved_until_their_thread_exits() {
        let workers = Arc::new(Workers::default());
        let mut slots = Vec::new();
        for _ in 0..MAX_WORKERS {
            slots.push(workers.reserve().expect("slot under cap"));
        }
        assert!(
            workers.reserve().is_none(),
            "running and stopping workers count against the cap"
        );
        slots.pop();
        assert!(
            workers.reserve().is_some(),
            "releasing a slot on thread exit frees capacity"
        );
        assert_eq!(workers.book.lock().active, MAX_WORKERS - 1);
    }
}
