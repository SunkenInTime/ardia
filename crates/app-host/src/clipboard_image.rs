use std::ffi::{CStr, CString, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::{REGISTRY, TableLoop, context, id_of};

pub(super) const MAX_CLIPBOARD_BYTES: usize = 16 * 1024 * 1024;

fn clipboard_image_args(mime: &str, bytes: &[u8], text: Option<String>) -> Option<CString> {
    let (width, height) = app::capture::png_size(bytes)?;
    if mime != "image/png"
        || bytes.len() > MAX_CLIPBOARD_BYTES
        || text.as_ref().is_some_and(|s| s.len() > MAX_CLIPBOARD_BYTES)
        || u64::from(width) * u64::from(height) > 32 * 1024 * 1024
        || !bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82")
    {
        return None;
    }
    let mut args =
        json!({ "op": "writeClipboardImage", "mime": mime, "data": STANDARD.encode(bytes) });
    if let Some(text) = text {
        args["text"] = Value::String(text);
    }
    CString::new(serde_json::to_vec(&args).ok()?).ok()
}

unsafe extern "C" fn image_written(context: *mut c_void, json: *const c_char) {
    let done = REGISTRY.with_borrow_mut(|registry| registry.images.remove(&id_of(context)));
    let Some(done) = done else { return };
    let written = !json.is_null()
        && serde_json::from_slice::<Value>(unsafe { CStr::from_ptr(json) }.to_bytes())
            .is_ok_and(|v| v["ok"] == true && v.get("error").is_none());
    if catch_unwind(AssertUnwindSafe(|| done(written))).is_err() {
        log::error!("a clipboard completion panicked on the engine's loop");
    }
}

pub(super) fn cancel_pending() {
    let images = REGISTRY.with_borrow_mut(|registry| std::mem::take(&mut registry.images));
    for done in images.into_values() {
        done(false);
    }
}

pub(super) fn write(
    table: &TableLoop,
    mime: &str,
    bytes: &[u8],
    text: Option<String>,
    done: Box<dyn FnOnce(bool)>,
) -> bool {
    let Some(call) = table
        .host_call
        .filter(|_| table.wayland_display.is_some() && !table.stopped.get())
    else {
        done(false);
        return false;
    };
    let Some(args) = clipboard_image_args(mime, bytes, text) else {
        done(false);
        return false;
    };
    let id = REGISTRY.with_borrow_mut(|registry| {
        let id = registry.mint();
        registry.images.insert(id, done);
        id
    });
    unsafe {
        call(
            c"engine.op".as_ptr(),
            args.as_ptr(),
            0,
            image_written,
            context(id),
        )
    };
    true
}
