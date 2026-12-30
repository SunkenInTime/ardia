use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde_json::{Value, json};

use super::{REGISTRY, TableLoop, id_of};

pub(super) type Copied = Box<dyn FnOnce(bool)>;

pub(super) fn clipboard_write_args(text: &str) -> String {
    json!({ "op": "writeClipboardText", "text": text }).to_string()
}

pub(super) fn concealed_clipboard_write_args(text: &str) -> String {
    json!({ "op": "writeConcealedClipboardText", "text": text }).to_string()
}

pub(super) fn write(table: &TableLoop, args: &str, copied: Copied) -> bool {
    let id = REGISTRY.with_borrow_mut(|registry| {
        let id = registry.mint();
        registry.copies.insert(id, copied);
        id
    });
    if table.wayland_display.is_some()
        && table.call_host_for(id, "engine.op", args, 0, clipboard_written)
    {
        return true;
    }
    finish(id, false);
    false
}

pub(super) fn cancel_pending() {
    let copies = REGISTRY.with_borrow_mut(|registry| std::mem::take(&mut registry.copies));
    for copied in copies.into_values() {
        copied(false);
    }
}

unsafe extern "C" fn clipboard_written(context: *mut c_void, json: *const c_char) {
    let succeeded = !json.is_null()
        && serde_json::from_slice::<Value>(unsafe { CStr::from_ptr(json) }.to_bytes())
            .is_ok_and(|reply| reply["ok"] == true && reply.get("error").is_none());
    finish(id_of(context), succeeded);
}

fn finish(id: u64, succeeded: bool) {
    let Some(copied) = REGISTRY.with_borrow_mut(|registry| registry.copies.remove(&id)) else {
        return;
    };
    if !succeeded {
        log::warn!("the engine did not put the app's copy on the clipboard");
    }
    if catch_unwind(AssertUnwindSafe(|| copied(succeeded))).is_err() {
        log::error!("a GPUI clipboard answer panicked on the engine's loop");
    }
}
