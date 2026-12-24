use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use ardia_state::downloads::DownloadFailureReason;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{BytesReceivedChangedEventHandler, StateChangedEventHandler};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Downloads, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FileSaveDialog, IFileSaveDialog,
    IShellItem, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath,
    SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PWSTR};

use crate::downloads::{ID_PREFIX, Phase, Reporter, Resolver, placed_candidates, report_json};

#[derive(Clone)]
struct Services {
    report: Reporter,
    resolve: Resolver,
}

static SERVICES: Mutex<Option<Services>> = Mutex::new(None);

struct Item {
    operation: ICoreWebView2DownloadOperation,
    url: String,
    profile: String,
    private: bool,
    phase: Phase,
    filename: String,
    path: String,
    mime_type: String,
    received: i64,
    total: i64,
    speed: f64,
    sampled_at: Instant,
    sampled_bytes: i64,
    reported_at: Option<Instant>,
    started: f64,
}

struct Waiting {
    args: ICoreWebView2DownloadStartingEventArgs,
    later: ICoreWebView2Deferral,
    name: String,
}

thread_local! {
    static ITEMS: RefCell<HashMap<String, Item>> = RefCell::default();
    static WAITING: RefCell<HashMap<String, Waiting>> = RefCell::default();
}

pub fn install(report: Reporter, resolve: Resolver) {
    *SERVICES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Services { report, resolve });
}

fn services() -> Option<Services> {
    SERVICES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

pub fn count() -> usize {
    ITEMS.with_borrow(HashMap::len)
}

fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut value = PWSTR::null();
    match read(&mut value) {
        Ok(()) => webview2_com::take_pwstr(value),
        Err(_) => String::new(),
    }
}

fn with_item<R>(id: &str, run: impl FnOnce(&mut Item) -> R) -> Option<R> {
    ITEMS.with_borrow_mut(|items| items.get_mut(id).map(run))
}

fn report(id: &str) {
    let told = with_item(id, |item| {
        (
            item.profile.clone(),
            report_json(
                id,
                &item.url,
                &item.filename,
                &item.path,
                item.phase,
                item.received,
                item.total,
                item.speed,
                &item.mime_type,
                &item.profile,
                item.private,
                None,
                item.started,
            ),
        )
    });
    if let (Some((profile, payload)), Some(services)) = (told, services()) {
        (services.report)(profile, payload);
    }
}

fn failure(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> Phase {
    use DownloadFailureReason::*;
    Phase::Failed(match reason {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN => return Phase::Cancelled,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => return Phase::Paused,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => Some(AccessDenied),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => Some(DiskFull),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NAME_TOO_LONG => Some(PathTooLong),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE => Some(FileTooLarge),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TRANSIENT_ERROR => Some(Transient),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => Some(Blocked),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_FAILED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_SHORT
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_HASH_MISMATCH => Some(File),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_INVALID_REQUEST
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT => Some(Network),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE => None,
        _ => Some(Server),
    })
}

pub(crate) fn adopt(
    args: &ICoreWebView2DownloadStartingEventArgs,
    profile: &str,
    private: bool,
) -> windows::core::Result<()> {
    let id = format!("{ID_PREFIX}{}", uuid::Uuid::new_v4());
    let operation = unsafe { args.DownloadOperation() }?;
    let suggested = PathBuf::from(text(|out| unsafe { args.ResultFilePath(out) }));
    let name = crate::page_text::safe_download_name(
        &suggested
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "download".into()),
    );
    let mut total = 0;
    unsafe {
        args.SetHandled(true)?;
        let _ = operation.TotalBytesToReceive(&mut total);
    }
    let item = Item {
        url: text(|out| unsafe { operation.Uri(out) }),
        mime_type: text(|out| unsafe { operation.MimeType(out) }),
        operation,
        profile: profile.to_owned(),
        private,
        phase: Phase::Running,
        filename: name.clone(),
        path: String::new(),
        received: 0,
        total: total.max(0),
        speed: 0.0,
        sampled_at: Instant::now(),
        sampled_bytes: 0,
        reported_at: None,
        started: crate::site_data::now_ms(),
    };
    let later = unsafe { args.GetDeferral() }?;
    ITEMS.with_borrow_mut(|items| items.insert(id.clone(), item));
    WAITING.with_borrow_mut(|waiting| {
        waiting.insert(
            id.clone(),
            Waiting {
                args: args.clone(),
                later,
                name,
            },
        )
    });
    watch(&id);
    let Some(services) = services() else {
        place(&id, None, false);
        return Ok(());
    };
    let answered = id;
    (services.resolve)(
        profile.to_owned(),
        Box::new(move |folder, ask| place(&answered, folder, ask)),
    );
    Ok(())
}

fn downloads_folder() -> PathBuf {
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None)
            .ok()
            .map(|path| {
                let folder = PathBuf::from(path.to_string().unwrap_or_default());
                CoTaskMemFree(Some(path.0.cast()));
                folder
            })
            .unwrap_or_default()
    }
}

fn background() -> bool {
    std::env::var("ARDIA_BACKGROUND").is_ok_and(|on| !on.is_empty() && on != "0")
}

fn place(id: &str, folder: Option<PathBuf>, ask: bool) {
    let Some(name) = WAITING.with_borrow(|waiting| waiting.get(id).map(|w| w.name.clone())) else {
        return;
    };
    let folder = folder.unwrap_or_else(downloads_folder);
    if !ask || background() {
        let id = id.to_owned();
        return crate::page::off_the_main_thread(
            "edge-download-name",
            move || placed_candidates(&folder.join(name)).find(|path| !path.exists()),
            move |free| start(&id, free.flatten()),
        );
    }
    let id = id.to_owned();
    crate::page::off_the_main_thread(
        "edge-save-as",
        move || ask_where(&folder, &name),
        move |chosen| start(&id, chosen.flatten()),
    );
}

fn ask_where(folder: &Path, name: &str) -> Option<PathBuf> {
    unsafe {
        let entered = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let chosen = (|| {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let options = dialog.GetOptions().ok()?;
            dialog
                .SetOptions(options | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM)
                .ok()?;
            dialog.SetFileName(&HSTRING::from(name)).ok()?;
            if let Some(extension) = Path::new(name).extension() {
                let _ = dialog.SetDefaultExtension(&HSTRING::from(extension));
            }
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                &HSTRING::from(folder.as_os_str()),
                None,
            ) {
                let _ = dialog.SetFolder(&item);
            }
            dialog.Show(None).ok()?;
            let path = dialog
                .GetResult()
                .ok()?
                .GetDisplayName(SIGDN_FILESYSPATH)
                .ok()?;
            let chosen = PathBuf::from(path.to_string().ok()?);
            CoTaskMemFree(Some(path.0.cast()));
            Some(chosen)
        })();
        if entered {
            CoUninitialize();
        }
        chosen
    }
}

fn start(id: &str, path: Option<PathBuf>) {
    let Some(waiting) = WAITING.with_borrow_mut(|waiting| waiting.remove(id)) else {
        return;
    };
    unsafe {
        match &path {
            Some(path) => {
                let _ = waiting
                    .args
                    .SetResultFilePath(&HSTRING::from(path.as_os_str()));
            }
            None => {
                let _ = waiting.args.SetCancel(true);
            }
        }
    }
    with_item(id, |item| match &path {
        Some(path) => {
            item.path = path.to_string_lossy().into_owned();
            item.filename = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
        None => item.phase = Phase::Cancelled,
    });
    report(id);
    let _ = unsafe { waiting.later.Complete() };
}

fn watch(id: &str) {
    let Some(operation) = with_item(id, |item| item.operation.clone()) else {
        return;
    };
    let mut token = 0i64;
    let (moved, changed) = (id.to_owned(), id.to_owned());
    unsafe {
        let _ = operation.add_BytesReceivedChanged(
            &BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
                progressed(&moved);
                Ok(())
            })),
            &mut token,
        );
        let _ = operation.add_StateChanged(
            &StateChangedEventHandler::create(Box::new(move |_, _| {
                settled(&changed);
                Ok(())
            })),
            &mut token,
        );
    }
}

fn progressed(id: &str) {
    let due = with_item(id, |item| {
        let mut received = 0;
        let mut total = 0;
        unsafe {
            let _ = item.operation.BytesReceived(&mut received);
            let _ = item.operation.TotalBytesToReceive(&mut total);
        }
        item.received = received;
        item.total = total.max(0);
        let elapsed = item.sampled_at.elapsed().as_secs_f64();
        if elapsed >= 0.5 {
            item.speed = (received - item.sampled_bytes) as f64 / elapsed;
            item.sampled_at = Instant::now();
            item.sampled_bytes = received;
        }
        let due = !item.path.is_empty()
            && item
                .reported_at
                .is_none_or(|at| at.elapsed().as_secs_f64() >= 0.25);
        if due {
            item.reported_at = Some(Instant::now());
        }
        due
    });
    if due == Some(true) {
        report(id);
    }
}

fn settled(id: &str) {
    progressed(id);
    with_item(id, |item| {
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
        unsafe {
            let _ = item.operation.State(&mut state);
            let _ = item.operation.InterruptReason(&mut reason);
        }
        if item.phase == Phase::Cancelled {
            return;
        }
        item.phase = match state {
            COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => Phase::Finished,
            COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => failure(reason),
            _ => Phase::Running,
        };
        item.speed = 0.0;
    });
    report(id);
}

pub fn command(action: &str, id: &str) {
    let Some((operation, phase)) = with_item(id, |item| (item.operation.clone(), item.phase))
    else {
        return;
    };
    match action {
        "pause" => {
            let _ = unsafe { operation.Pause() };
            with_item(id, |item| item.phase = Phase::Paused);
            report(id);
        }
        "resume" => {
            let _ = unsafe { operation.Resume() };
            with_item(id, |item| item.phase = Phase::Running);
            report(id);
        }
        "cancel" if !phase.is_done() => {
            with_item(id, |item| item.phase = Phase::Cancelled);
            let _ = unsafe { operation.Cancel() };
            start(id, None);
            report(id);
        }
        "remove" => {
            ITEMS.with_borrow_mut(|items| items.remove(id));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_reasons_keep_a_cancel_apart_from_a_failure() {
        assert_eq!(
            failure(COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED),
            Phase::Cancelled
        );
        assert_eq!(
            failure(COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED),
            Phase::Paused
        );
        assert_eq!(
            failure(COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE),
            Phase::Failed(Some(DownloadFailureReason::DiskFull))
        );
        assert_eq!(
            failure(COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN),
            Phase::Failed(Some(DownloadFailureReason::Server))
        );
    }
}
