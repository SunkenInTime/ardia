use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde_json::{Value, json};

use super::{REGISTRY, id_of};

pub(super) type Copied = Box<dyn FnOnce(bool)>;

pub(super) fn clipboard_write_args(text: &str) -> String {
    json!({ "op": "writeClipboardText", "text": text }).to_string()
}

pub(super) fn concealed_clipboard_write_args(text: &str) -> String {
    json!({ "op": "writeConcealedClipboardText", "text": text }).to_string()
}

pub(super) fn clipboard_write_refusal(json: &str) -> Option<String> {
    serde_json::from_str::<Value>(json)
        .ok()?
        .get("error")
        .map(Value::to_string)
}

pub(super) unsafe extern "C" fn clipboard_written(_context: *mut c_void, json: *const c_char) {
    if json.is_null() {
        return;
    }
    let json = unsafe { CStr::from_ptr(json) }.to_string_lossy();
    if let Some(error) = clipboard_write_refusal(&json) {
        log::warn!("the engine did not put the app's copy on the clipboard: {error}");
    }
}

fn clipboard_write_succeeded(json: &str) -> bool {
    serde_json::from_str::<Value>(json).is_ok_and(|reply| reply["ok"] == true)
}

pub(super) unsafe extern "C" fn concealed_copy_answered(context: *mut c_void, json: *const c_char) {
    let id = id_of(context);
    let Some(copied) = REGISTRY.with_borrow_mut(|registry| registry.copies.remove(&id)) else {
        return;
    };
    let succeeded = !json.is_null()
        && clipboard_write_succeeded(&unsafe { CStr::from_ptr(json) }.to_string_lossy());
    if !succeeded {
        log::warn!("the engine did not put the app's concealed copy on the clipboard");
    }
    if catch_unwind(AssertUnwindSafe(|| copied(succeeded))).is_err() {
        log::error!("a GPUI clipboard answer panicked on the engine's loop");
    }
}
