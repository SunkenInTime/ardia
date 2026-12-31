use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result, anyhow};
use futures::{
    channel::oneshot,
    future::{Either, select},
    lock::Mutex,
};
use gpui::ForegroundExecutor;
use gpui_util::ResultExt;
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Threading::GetCurrentThreadId},
        UI::{
            Controls::{TASKDIALOG_NOTIFICATIONS, TDN_BUTTON_CLICKED},
            Shell::{SHELLFLAGSTATE, SHGetSettings, SSF_SHOWEXTENSIONS},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HRESULT, w},
};

use crate::SafeHwnd;

pub(crate) struct DialogOwner {
    hwnd: HWND,
    closed: Arc<AtomicBool>,
    serialization: Mutex<()>,
    requests: Cell<usize>,
}

struct Request(Rc<DialogOwner>);

impl Request {
    fn new(owner: Rc<DialogOwner>) -> Self {
        owner.requests.update(|open| open + 1);
        Self(owner)
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        self.0.requests.update(|open| open - 1);
    }
}

impl DialogOwner {
    pub(crate) fn new(hwnd: HWND) -> Rc<Self> {
        Rc::new(Self {
            hwnd,
            closed: Arc::new(AtomicBool::new(false)),
            serialization: Mutex::new(()),
            requests: Cell::new(0),
        })
    }

    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    pub(crate) fn has_dialog(&self) -> bool {
        self.requests.get() > 0
    }

    pub(crate) async fn when_idle(&self) {
        // After close(), queued requests cannot start a native dialog. Only the
        // active dialog can still use the HWND, and it holds this lock until exit.
        let _guard = self.serialization.lock().await;
    }
}

#[derive(Clone, Default)]
struct Cancellation {
    requested: Arc<AtomicBool>,
    owner_closed: Option<Arc<AtomicBool>>,
}

impl Cancellation {
    fn new(owner: Option<&DialogOwner>) -> Self {
        Self {
            owner_closed: owner.map(|owner| owner.closed.clone()),
            ..Self::default()
        }
    }

    fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
            || self
                .owner_closed
                .as_ref()
                .is_some_and(|closed| closed.load(Ordering::Acquire))
    }
}

/// Native modal loops may synchronously message their owner, so the foreground
/// thread must keep pumping messages rather than waiting for the dialog thread.
/// Holding the owner's lock through native completion also allows window
/// destruction to wait for the dialog without blocking the foreground thread.
pub(crate) fn show_dialog<T: Send + 'static>(
    owner: Option<Rc<DialogOwner>>,
    executor: &ForegroundExecutor,
    dialog: impl FnOnce(Option<HWND>) -> Result<T> + Send + 'static,
) -> oneshot::Receiver<Result<T>> {
    let (mut sender, receiver) = oneshot::channel();
    let cancellation = Cancellation::new(owner.as_deref());
    if cancellation.is_requested() {
        sender.send(Err(anyhow!("dialog owner has closed"))).ok();
        return receiver;
    }
    let hwnd = owner.as_ref().map(|owner| SafeHwnd::from(owner.hwnd));
    let request = owner.clone().map(Request::new);
    executor
        .spawn(async move {
            let request = request;
            // Let Windows manage enabling and activating the owner. Overlapping
            // modal loops could otherwise re-enable it while another dialog is open.
            let serialization = if let Some(owner) = owner.as_ref() {
                match select(owner.serialization.lock(), sender.cancellation()).await {
                    Either::Left((guard, _)) => Some(guard),
                    Either::Right(((), _)) => return,
                }
            } else {
                None
            };
            if sender.is_canceled() || cancellation.is_requested() {
                return;
            }
            let (result_sender, mut result_receiver) = oneshot::channel();
            let thread = std::thread::Builder::new()
                .name("windows-native-dialog".into())
                .spawn({
                    let cancellation = cancellation.clone();
                    move || {
                        let result = (|| {
                            let _apartment = Apartment::new()?;
                            let _timer = CancellationTimer::new(cancellation.clone())?;
                            if cancellation.is_requested() {
                                return Err(anyhow!("dialog cancelled"));
                            }
                            let result = dialog(hwnd.map(|hwnd| hwnd.as_raw()));
                            if cancellation.is_requested() {
                                return Err(anyhow!("dialog cancelled"));
                            }
                            result
                        })();
                        result_sender.send(result).ok();
                    }
                });
            if let Err(error) = thread {
                drop(serialization);
                sender.send(Err(error.into())).ok();
                return;
            }
            let result = match select(&mut result_receiver, sender.cancellation()).await {
                Either::Left((result, _)) => result,
                Either::Right(((), _)) => {
                    cancellation.requested.store(true, Ordering::Release);
                    result_receiver.await
                }
            };
            // Neither launch another dialog nor destroy the owner until the
            // native loop exits, even if the caller no longer wants its result.
            drop(serialization);
            drop(request);
            sender
                .send(result.unwrap_or_else(|error| Err(error.into())))
                .ok();
        })
        .detach();
    receiver
}

pub(crate) struct Apartment;

impl Apartment {
    pub(crate) fn new() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

thread_local! {
    static CANCELLATION: RefCell<Option<Cancellation>> = const { RefCell::new(None) };
}

struct CancellationTimer(usize);

impl CancellationTimer {
    fn new(cancellation: Cancellation) -> Result<Self> {
        let timer = unsafe { SetTimer(None, 0, 100, Some(cancel_dialog)) };
        if timer == 0 {
            return Err(windows::core::Error::from_thread())
                .context("starting native dialog cancellation timer");
        }
        CANCELLATION.with(|slot| slot.replace(Some(cancellation)));
        Ok(Self(timer))
    }
}

impl Drop for CancellationTimer {
    fn drop(&mut self) {
        CANCELLATION.with(|slot| slot.take());
        unsafe { KillTimer(None, self.0).log_err() };
    }
}

unsafe extern "system" fn cancel_dialog(_: HWND, _: u32, _: usize, _: u32) {
    if cancellation_requested() {
        unsafe {
            let _ = EnumThreadWindows(GetCurrentThreadId(), Some(close_dialog), LPARAM(0));
        }
    }
}

fn cancellation_requested() -> bool {
    CANCELLATION.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(Cancellation::is_requested)
    })
}

pub(crate) unsafe extern "system" fn task_dialog_callback(
    _: HWND,
    notification: TASKDIALOG_NOTIFICATIONS,
    button: WPARAM,
    _: LPARAM,
    has_cancel_button: isize,
) -> HRESULT {
    // WM_CLOSE requires TDF_ALLOW_DIALOG_CANCELLATION, which also enables Esc/X.
    // Only allow those user gestures when the prompt offered a Cancel button.
    if notification == TDN_BUTTON_CLICKED
        && button.0 == IDCANCEL.0 as usize
        && has_cancel_button == 0
        && !cancellation_requested()
    {
        S_FALSE
    } else {
        S_OK
    }
}

unsafe extern "system" fn close_dialog(hwnd: HWND, _: LPARAM) -> BOOL {
    // Shell dialogs can open further modal dialogs. Close only dialog windows
    // on this dedicated thread, not hidden COM infrastructure windows.
    let mut class_name = [0u16; 32];
    let length = unsafe { GetClassNameW(hwnd, &mut class_name) } as usize;
    let dialog_class = w!("#32770");
    if class_name.get(..length) == Some(unsafe { dialog_class.as_wide() }) {
        unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).log_err() };
    }
    TRUE
}

pub(crate) fn default_extension(suggested_name: &str, shows_extensions: bool) -> Option<&str> {
    let extension = Path::new(suggested_name).extension()?.to_str()?;
    (!shows_extensions && !extension.is_empty() && !extension.contains('\0')).then_some(extension)
}

pub(crate) fn shows_extensions() -> bool {
    let mut state = SHELLFLAGSTATE::default();
    unsafe { SHGetSettings(&mut state, SSF_SHOWEXTENSIONS.0) };
    state._bitfield & SSF_SHOWEXTENSIONS.0 as i32 != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{
        file_open_dialog, file_system_path, new_open_dialog, new_save_dialog, open_dialog_options,
        save_dialog_options, show_file_dialog,
    };
    use futures::FutureExt as _;
    use gpui::{PathPromptOptions, PlatformDispatcher, Priority, RunnableVariant};
    use parking_lot::Mutex as QueueLock;
    use std::{
        collections::VecDeque,
        path::PathBuf,
        sync::mpsc,
        thread::ThreadId,
        time::{Duration, Instant},
    };
    use windows::{
        Win32::UI::{Input::KeyboardAndMouse::IsWindowEnabled, Shell::*},
        core::HSTRING,
    };

    const FILE_SYSTEM_ONLY: FILEOPENDIALOGOPTIONS =
        FILEOPENDIALOGOPTIONS(FOS_FORCEFILESYSTEM.0 | FOS_PATHMUSTEXIST.0 | FOS_NOCHANGEDIR.0);

    fn has(options: FILEOPENDIALOGOPTIONS, flags: FILEOPENDIALOGOPTIONS) -> bool {
        options.0 & flags.0 == flags.0
    }

    fn in_apartment<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(move || {
            let _apartment = Apartment::new().expect("single-threaded apartment");
            work()
        })
        .join()
        .expect("apartment thread")
    }

    fn prompt(files: bool, directories: bool, multiple: bool) -> PathPromptOptions {
        PathPromptOptions {
            files,
            directories,
            multiple,
            prompt: Some("Import".into()),
        }
    }

    #[test]
    fn open_options_add_file_system_flags_to_the_shell_defaults() {
        let defaults = FOS_HIDEPINNEDPLACES | FOS_DONTADDTORECENT;
        for (directories, multiple) in [(false, false), (false, true), (true, false), (true, true)]
        {
            let options =
                open_dialog_options(defaults, &prompt(!directories, directories, multiple));
            assert!(has(
                options,
                defaults | FILE_SYSTEM_ONLY | FOS_FILEMUSTEXIST
            ));
            assert_eq!(has(options, FOS_ALLOWMULTISELECT), multiple);
            assert_eq!(has(options, FOS_PICKFOLDERS), directories);
        }
        let options = save_dialog_options(defaults);
        assert!(has(
            options,
            defaults | FILE_SYSTEM_ONLY | FOS_OVERWRITEPROMPT
        ));
        assert!(!has(options, FOS_FILEMUSTEXIST));
    }

    #[test]
    fn real_open_dialog_keeps_its_defaults_and_only_returns_file_system_paths() {
        let (defaults, applied) = in_apartment(|| {
            let fresh: IFileOpenDialog =
                unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL) }
                    .expect("open dialog");
            let defaults = unsafe { fresh.GetOptions() }.expect("default options");
            let applied = [(false, false), (false, true), (true, false), (true, true)].map(
                |(directories, multiple)| {
                    let dialog = new_open_dialog(&prompt(!directories, directories, multiple))
                        .expect("configured open dialog");
                    let options = unsafe { dialog.GetOptions() }.expect("applied options");
                    (directories, multiple, options)
                },
            );
            (defaults, applied)
        });
        assert!(has(
            defaults,
            FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR
        ));
        for (directories, multiple, options) in applied {
            assert!(has(
                options,
                defaults | FILE_SYSTEM_ONLY | FOS_FILEMUSTEXIST
            ));
            assert_eq!(has(options, FOS_ALLOWMULTISELECT), multiple);
            assert_eq!(has(options, FOS_PICKFOLDERS), directories);
        }
    }

    #[test]
    fn real_save_dialog_keeps_its_defaults_and_only_returns_file_system_paths() {
        let (defaults, applied) = in_apartment(|| {
            let fresh: IFileSaveDialog =
                unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL) }
                    .expect("save dialog");
            let defaults = unsafe { fresh.GetOptions() }.expect("default options");
            let dialog = new_save_dialog(Path::new(""), Some("bookmarks.html"), true)
                .expect("configured save dialog");
            let applied = unsafe { dialog.GetOptions() }.expect("applied options");
            (defaults, applied)
        });
        assert!(has(
            defaults,
            FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR
        ));
        assert!(has(
            applied,
            defaults | FILE_SYSTEM_ONLY | FOS_OVERWRITEPROMPT
        ));
    }

    struct ShownDialog {
        owner: Option<HWND>,
        owner_enabled_while_open: Option<bool>,
        result: Result<Option<Vec<PathBuf>>>,
    }

    fn pump_messages() {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    unsafe extern "system" fn collect_visible_dialog(hwnd: HWND, found: LPARAM) -> BOOL {
        let mut class_name = [0u16; 32];
        let length = unsafe { GetClassNameW(hwnd, &mut class_name) } as usize;
        let dialog_class = w!("#32770");
        let is_dialog = class_name.get(..length) == Some(unsafe { dialog_class.as_wide() });
        if is_dialog && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            unsafe { *(found.0 as *mut Option<isize>) = Some(hwnd.0 as isize) };
            return FALSE;
        }
        TRUE
    }

    fn visible_dialog_on(thread: u32) -> Option<HWND> {
        let mut found: Option<isize> = None;
        unsafe {
            _ = EnumThreadWindows(
                thread,
                Some(collect_visible_dialog),
                LPARAM(&mut found as *mut Option<isize> as isize),
            );
        }
        found.map(|raw| HWND(raw as *mut _))
    }

    fn show_then_cancel_open_dialog(owner: Option<HWND>) -> ShownDialog {
        let cancellation = Cancellation::default();
        let (thread_sender, thread_receiver) = mpsc::channel();
        let (result_sender, result_receiver) = mpsc::channel();
        let owner_for_dialog = owner.map(SafeHwnd::from);
        let worker = std::thread::spawn({
            let cancellation = cancellation.clone();
            move || {
                let _apartment = Apartment::new().expect("single-threaded apartment");
                let _timer = CancellationTimer::new(cancellation).expect("cancellation timer");
                thread_sender.send(unsafe { GetCurrentThreadId() }).ok();
                let result = file_open_dialog(
                    prompt(true, false, false),
                    owner_for_dialog.map(|owner| owner.as_raw()),
                );
                result_sender.send(result).ok();
            }
        });
        let dialog_thread = thread_receiver.recv().expect("dialog thread id");
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut shown: Option<(Option<HWND>, Option<bool>)> = None;
        let result = loop {
            pump_messages();
            if shown.is_none()
                && let Some(dialog) = visible_dialog_on(dialog_thread)
            {
                let dialog_owner = unsafe { GetWindow(dialog, GW_OWNER) }
                    .ok()
                    .filter(|owner| !owner.is_invalid());
                let owner_enabled = owner.map(|owner| unsafe { IsWindowEnabled(owner) }.as_bool());
                shown = Some((dialog_owner, owner_enabled));
                cancellation.requested.store(true, Ordering::Release);
            }
            if let Ok(result) = result_receiver.try_recv() {
                break result;
            }
            if Instant::now() > deadline {
                cancellation.requested.store(true, Ordering::Release);
                panic!("the file dialog neither appeared nor returned within 60 seconds");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        worker.join().expect("dialog thread");
        let Some((dialog_owner, owner_enabled_while_open)) = shown else {
            panic!("the file dialog returned without appearing: {result:?}");
        };
        ShownDialog {
            owner: dialog_owner,
            owner_enabled_while_open,
            result,
        }
    }

    #[test]
    #[ignore = "interactive desktop; shows a real Shell dialog: cargo test -p gpui_windows --lib dialog::tests::modal_ -- --ignored"]
    fn modal_dialog_owned_by_another_threads_window_disables_it_and_cancels() {
        let owner = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("dialog owner"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
        }
        .expect("owner window");

        let shown = show_then_cancel_open_dialog(Some(owner));

        assert_eq!(shown.owner, Some(owner));
        assert_eq!(shown.owner_enabled_while_open, Some(false));
        assert!(matches!(shown.result, Ok(None)), "{:?}", shown.result);
        pump_messages();
        assert!(unsafe { IsWindowEnabled(owner) }.as_bool());
        unsafe { DestroyWindow(owner) }.expect("destroy owner");
    }

    #[test]
    #[ignore = "interactive desktop; shows a real Shell dialog: cargo test -p gpui_windows --lib dialog::tests::modal_ -- --ignored"]
    fn modal_dialog_without_an_owner_cancels() {
        let shown = show_then_cancel_open_dialog(None);

        assert_eq!(shown.owner, None);
        assert!(matches!(shown.result, Ok(None)), "{:?}", shown.result);
    }

    fn saved_name(suggested: &'static str, typed: &'static str, shows_extensions: bool) -> String {
        let directory =
            std::env::temp_dir().join(format!("gpui-save-dialog-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("a folder to save in");
        let (thread_sender, thread_receiver) = mpsc::channel();
        let (result_sender, result_receiver) = mpsc::channel();
        let folder = directory.clone();
        let worker = std::thread::spawn(move || {
            let _apartment = Apartment::new().expect("single-threaded apartment");
            thread_sender.send(unsafe { GetCurrentThreadId() }).ok();
            let dialog = new_save_dialog(&folder, Some(suggested), shows_extensions)
                .expect("configured save dialog");
            unsafe { dialog.SetFileName(&HSTRING::from(typed)) }.expect("the typed name");
            let saved = show_file_dialog(&dialog, None).map(|saved| {
                saved.then(|| {
                    let item = unsafe { dialog.GetResult() }.expect("the chosen file");
                    file_system_path(&item).expect("a file system path")
                })
            });
            result_sender.send(saved).ok();
        });
        let dialog_thread = thread_receiver.recv().expect("dialog thread id");
        let deadline = Instant::now() + Duration::from_secs(60);
        let saved = loop {
            if let Ok(saved) = result_receiver.recv_timeout(Duration::from_millis(250)) {
                break saved;
            }
            assert!(Instant::now() < deadline, "the Save dialog never saved");
            if let Some(dialog) = visible_dialog_on(dialog_thread) {
                let save = WPARAM(IDOK.0 as usize);
                unsafe { PostMessageW(Some(dialog), WM_COMMAND, save, LPARAM(0)) }.ok();
            }
        };
        worker.join().expect("dialog thread");
        std::fs::remove_dir(&directory).ok();
        let path = saved.expect("the Save dialog").expect("a saved file");
        let name = path.file_name().expect("a file name");
        name.to_string_lossy().into_owned()
    }

    #[test]
    #[ignore = "interactive desktop; shows a real Shell dialog: cargo test -p gpui_windows --lib dialog::tests::modal_ -- --ignored"]
    fn modal_save_dialog_keeps_a_hidden_extension_when_the_name_changes() {
        assert_eq!(saved_name("note.txt", "note2", false), "note2.txt");
        assert_eq!(saved_name("a.rs", "Makefile", true), "Makefile");
    }

    #[test]
    fn a_default_extension_is_set_only_while_windows_hides_extensions() {
        for (name, extension) in [("note.txt", "txt"), ("archive.tar.gz", "gz")] {
            assert_eq!(default_extension(name, false), Some(extension), "{name}");
            assert_eq!(default_extension(name, true), None, "{name}");
        }
        for name in [
            "",
            "Makefile",
            ".gitignore",
            "note.",
            "dir.d\\Makefile",
            "note.t\0t",
        ] {
            assert_eq!(default_extension(name, false), None, "{name:?}");
        }
    }

    #[test]
    fn task_dialog_cancellation_requires_cancel_button_or_internal_request() {
        let cancellation = Cancellation::default();
        CANCELLATION.with(|slot| slot.replace(Some(cancellation.clone())));
        for internally_cancelled in [false, true] {
            cancellation
                .requested
                .store(internally_cancelled, Ordering::Release);
            for has_cancel_button in [false, true] {
                for button in [IDCANCEL.0, IDOK.0, -1] {
                    let result = unsafe {
                        task_dialog_callback(
                            HWND::default(),
                            TDN_BUTTON_CLICKED,
                            WPARAM(button as usize),
                            LPARAM(0),
                            has_cancel_button as isize,
                        )
                    };
                    let should_veto =
                        button == IDCANCEL.0 && !has_cancel_button && !internally_cancelled;
                    assert_eq!(result, if should_veto { S_FALSE } else { S_OK });
                }
            }
        }
        CANCELLATION.with(|slot| slot.take());
    }

    #[test]
    fn closing_owner_cancels_every_outstanding_dialog() {
        let owner = DialogOwner::new(HWND::default());
        let first = Cancellation::new(Some(&owner));
        let second = Cancellation::new(Some(&owner));
        assert!(!first.is_requested());
        assert!(!second.is_requested());

        owner.close();
        owner.close();

        assert!(first.is_requested());
        assert!(second.is_requested());
        assert!(Cancellation::new(Some(&owner)).is_requested());
    }

    #[test]
    fn closed_owner_waits_for_active_dialog_but_queued_requests_stay_cancelled() {
        let owner = DialogOwner::new(HWND::default());
        let active = owner.serialization.try_lock().expect("first dialog");
        let queued = Cancellation::new(Some(&owner));

        owner.close();
        assert!(owner.when_idle().now_or_never().is_none());
        drop(active);
        assert!(owner.when_idle().now_or_never().is_some());

        let _guard = owner.serialization.try_lock().expect("queued request");
        assert!(queued.is_requested());
    }

    #[test]
    fn cancelling_one_request_does_not_cancel_its_owner_or_other_requests() {
        let owner = DialogOwner::new(HWND::default());
        let first = Cancellation::new(Some(&owner));
        let second = Cancellation::new(Some(&owner));
        first.requested.store(true, Ordering::Release);
        assert!(first.is_requested());
        assert!(!second.is_requested());
        assert!(!owner.closed.load(Ordering::Acquire));
    }

    #[test]
    fn dialogs_serialize_per_owner() {
        let owner = DialogOwner::new(HWND::default());
        let other_owner = DialogOwner::new(HWND::default());
        let guard = owner.serialization.try_lock().expect("first dialog");

        assert!(owner.serialization.try_lock().is_none());
        assert!(other_owner.serialization.try_lock().is_some());
        drop(guard);
        assert!(owner.serialization.try_lock().is_some());
    }

    struct MainQueue {
        main_thread: ThreadId,
        runnables: QueueLock<VecDeque<RunnableVariant>>,
    }

    impl MainQueue {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                main_thread: std::thread::current().id(),
                runnables: QueueLock::new(VecDeque::new()),
            })
        }

        fn run_pending(&self) {
            loop {
                let next = self.runnables.lock().pop_front();
                let Some(runnable) = next else {
                    break;
                };
                runnable.run();
            }
        }
    }

    impl PlatformDispatcher for MainQueue {
        fn is_main_thread(&self) -> bool {
            std::thread::current().id() == self.main_thread
        }

        fn dispatch(&self, runnable: RunnableVariant, _: Priority) {
            std::thread::spawn(move || {
                runnable.run();
            });
        }

        fn dispatch_on_main_thread(&self, runnable: RunnableVariant, _: Priority) {
            self.runnables.lock().push_back(runnable);
        }

        fn dispatch_after(&self, duration: Duration, runnable: RunnableVariant) {
            std::thread::spawn(move || {
                std::thread::sleep(duration);
                runnable.run();
            });
        }

        fn spawn_realtime(&self, work: Box<dyn FnOnce() + Send>) {
            std::thread::spawn(work);
        }
    }

    fn owner_handed_to_dialog(owner: Option<Rc<DialogOwner>>) -> Option<isize> {
        let queue = MainQueue::new();
        let executor = ForegroundExecutor::new(queue.clone());
        let mut answer = show_dialog(owner, &executor, |owner| {
            Ok(owner.map(|owner| owner.0 as isize))
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            queue.run_pending();
            if let Some(result) = answer.try_recv().expect("dialog answered") {
                return result.expect("dialog closure result");
            }
            assert!(
                Instant::now() < deadline,
                "the dialog thread never answered"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn show_dialog_hands_no_owner_to_an_ownerless_dialog() {
        assert_eq!(owner_handed_to_dialog(None), None);
    }

    #[test]
    fn show_dialog_hands_the_owner_window_to_an_owned_dialog() {
        let raw = 0x1234_isize;
        let owner = DialogOwner::new(HWND(raw as *mut _));
        assert_eq!(owner_handed_to_dialog(Some(owner)), Some(raw));
    }

    #[test]
    fn an_owner_has_a_dialog_from_the_request_until_its_answer_or_withdrawal() {
        let queue = MainQueue::new();
        let executor = ForegroundExecutor::new(queue.clone());
        let owner = DialogOwner::new(HWND::default());
        let ask = || {
            let (answer, answered) = mpsc::channel::<()>();
            let (opened, opens) = mpsc::channel::<()>();
            let dialog = show_dialog(Some(owner.clone()), &executor, move |_| {
                opened.send(()).ok();
                answered.recv().ok();
                Ok(())
            });
            (answer, opens, dialog)
        };
        let until = |settled: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !settled() {
                assert!(Instant::now() < deadline, "the dialog never settled");
                queue.run_pending();
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        assert!(!owner.has_dialog());
        let (first_answer, first_opens, _first) = ask();
        assert!(owner.has_dialog(), "a request counts before it is shown");
        let (second_answer, second_opens, second) = ask();
        let (_third_answer, _third_opens, third) = ask();
        until(&|| first_opens.try_recv().is_ok());
        first_answer.send(()).expect("the first dialog is open");
        until(&|| second_opens.try_recv().is_ok());
        assert_eq!(owner.requests.get(), 2, "the waiting one counts too");
        drop(third);
        until(&|| owner.requests.get() == 1);
        drop(second);
        for _ in 0..20 {
            queue.run_pending();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            owner.has_dialog(),
            "a withdrawn dialog counts until it ends"
        );
        drop(second_answer);
        until(&|| !owner.has_dialog());
    }

    #[test]
    fn ownerless_request_can_be_cancelled_without_a_window() {
        let cancellation = Cancellation::new(None);
        assert!(!cancellation.is_requested());
        cancellation.requested.store(true, Ordering::Release);
        assert!(cancellation.is_requested());
    }
}
