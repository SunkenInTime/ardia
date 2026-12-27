use std::sync::Arc;

use parking_lot::Mutex;

use crate::control_scope::PerScope;
use crate::system_setup::{DefaultRequest, PlatformSystem, SystemCalls};

pub fn app_version() -> Option<String> {
    None
}

pub fn is_default_browser() -> bool {
    !cfg!(test) && PlatformSystem.is_default_browser()
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Opening,
    Waiting(std::thread::Thread),
    Reopen,
}

struct Prompt {
    state: Arc<Mutex<State>>,
    released: bool,
}

impl Prompt {
    fn request(state: &Arc<Mutex<State>>) -> Option<Self> {
        let mut current = state.lock();
        match &*current {
            State::Idle => {
                *current = State::Opening;
                Some(Self {
                    state: Arc::clone(state),
                    released: false,
                })
            }
            State::Waiting(worker) => {
                worker.unpark();
                *current = State::Reopen;
                None
            }
            State::Opening | State::Reopen => None,
        }
    }

    fn choose<F>(
        &mut self,
        mut request: impl FnMut() -> DefaultRequest<F>,
        mut opened: impl FnMut(),
        probe: impl Fn() -> Option<bool>,
    ) -> bool
    where
        F: FnOnce(&dyn Fn() -> bool) -> bool,
    {
        let mut started = false;
        loop {
            let DefaultRequest::Started(confirm) = request() else {
                let status = probe();
                return started && status == Some(true);
            };
            started = true;
            opened();
            let Some(confirm) = confirm else {
                return probe() == Some(true);
            };
            *self.state.lock() = State::Waiting(std::thread::current());
            confirm(&|| matches!(*self.state.lock(), State::Waiting(_)));
            let status = probe();
            let mut state = self.state.lock();
            if status != Some(false) {
                *state = State::Opening;
                return status == Some(true);
            }
            if !matches!(*state, State::Reopen) {
                *state = State::Idle;
                self.released = true;
                return false;
            }
            *state = State::Opening;
        }
    }
}

impl Drop for Prompt {
    fn drop(&mut self) {
        if !self.released {
            *self.state.lock() = State::Idle;
        }
    }
}

pub fn make_default_browser(done: impl FnOnce(bool) + Send + 'static) {
    make_default_browser_with(done, || {
        if cfg!(test) {
            return DefaultRequest::Failed;
        }
        crate::system_setup::set_default_from_settings()
    });
}

fn make_default_browser_with(
    done: impl FnOnce(bool) + Send + 'static,
    request: impl FnMut() -> DefaultRequest + Send + 'static,
) {
    start_prompt(done, move |mut prompt, finish| {
        crate::counted::thread_under(
            "ardia-default-browser",
            crate::counted::token(),
            move || {
                let accepted = if crate::system_probe::settings_can_change_system() {
                    prompt.choose(
                        request,
                        || ardia_telemetry::counts::count("default_browser_prompts_opened"),
                        crate::system_probe::reprobe_default_browser_status,
                    )
                } else {
                    false
                };
                finish(accepted);
                drop(prompt);
            },
        )
    });
}

fn start_prompt(
    done: impl FnOnce(bool) + Send + 'static,
    start: impl FnOnce(Prompt, Box<dyn FnOnce(bool) + Send>) -> std::io::Result<()>,
) {
    static STATE: PerScope<Arc<Mutex<State>>> = PerScope::new();
    let Some(prompt) = STATE.with(|state| Prompt::request(state)) else {
        return;
    };
    let completion = Arc::new(Mutex::new(Some(done)));
    let finish = move |accepted| {
        let done = completion.lock().take();
        if let Some(done) = done {
            done(accepted);
        }
    };
    let started = start(prompt, Box::new(finish.clone()));
    if let Err(problem) = started {
        log::warn!("[system] Ardia wasn't made the default browser: {problem}");
        finish(false);
    }
}

#[cfg(test)]
const BROWSER_SETTINGS_CASE: &str = "ARDIA_TEST_BROWSER_SETTINGS_CASE";

#[test]
fn settings_is_offered_the_default_browser_and_login_item_on_linux_and_windows() {
    use crate::system_probe::*;

    let Ok(case) = std::env::var(BROWSER_SETTINGS_CASE) else {
        return check_browser_settings("normal", None);
    };
    note_instance(case == "scratch");
    if case == "held-output" {
        let threads = || std::fs::read_dir("/proc/self/task").unwrap().count();
        let before = threads();
        for _ in 0..2 {
            ask_until_taken();
        }
        while threads() > before {
            std::thread::yield_now();
        }
        return;
    }
    let offered = matches!(case.as_str(), "normal" | "absolute-entry");
    assert_eq!(settings_can_change_system(), offered, "{case}");
    assert!(!default_browser_probed());
    let (heard, answers) = std::sync::mpsc::channel();
    prewarm_default_browser_then(move |answer| heard.send(answer).unwrap());
    let expected = offered.then_some(false);
    assert_eq!(answers.recv().ok(), expected);
    assert!(default_browser_probed());
    assert_eq!(cached_default_browser(|| {}), expected);
    assert!(!reprobe_default_browser());
    assert_eq!(cached_default_browser(|| {}), expected);
    let (wrote, writes) = std::sync::mpsc::channel();
    let (done, finished) = std::sync::mpsc::channel();
    make_default_browser_with(
        move |accepted| done.send(accepted).unwrap(),
        move || {
            wrote.send(()).unwrap();
            DefaultRequest::Failed
        },
    );
    assert!(!finished.recv().unwrap());
    assert_eq!(writes.into_iter().count(), usize::from(offered));
    let probed = reprobe_login_item();
    assert!(login_item_probed());
    if login_item_supported() {
        assert_eq!(cached_login_item(|| {}), Some(probed));
    } else {
        assert_eq!(cached_login_item(|| {}), None);
    }
}

#[cfg(test)]
fn ask_until_taken() {
    loop {
        let (done, finished) = std::sync::mpsc::channel();
        make_default_browser_with(
            move |accepted| done.send(accepted).unwrap(),
            crate::system_setup::set_default_from_settings,
        );
        if let Ok(accepted) = finished.recv() {
            return assert!(!accepted);
        }
        std::thread::yield_now();
    }
}

#[cfg(test)]
pub(crate) fn check_browser_settings(case: &str, environment: Option<(&str, &str)>) {
    let root = tempfile::tempdir().unwrap();
    let applications = root.path().join("applications");
    std::fs::create_dir(&applications).unwrap();
    let exe = std::env::current_exe().unwrap();
    if case != "missing-entry" {
        let command = if case == "other-copy" {
            "/bin/sh".to_owned()
        } else {
            crate::platform::linux_login::linux_escape_exec(exe.to_str().unwrap())
                .unwrap_or_default()
        };
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Ardia\nExec={command} %U\nMimeType=x-scheme-handler/http;x-scheme-handler/https;\n"
        );
        std::fs::write(applications.join("ardia.desktop"), entry).unwrap();
    }
    if case != "missing-tool" {
        let tool = root.path().join("xdg-settings");
        let holds = "#!/bin/sh\nsleep 60 &\necho $! >> \"$ARDIA_TEST_HOLDERS\"\n";
        let body = if case == "held-output" { holds } else { "" };
        std::fs::write(&tool, body).unwrap();
        std::fs::set_permissions(&tool, exe.metadata().unwrap().permissions()).unwrap();
    }
    let original = std::env::var_os("PATH").unwrap_or_default();
    let mut path = vec![root.path().to_path_buf()];
    if matches!(case, "absolute-entry" | "relative-tool") {
        path.insert(0, ".".into());
    }
    if case != "missing-tool" {
        path.extend(std::env::split_paths(&original));
    }
    let inside = std::process::Command::new(exe)
        .current_dir(if case == "relative-tool" { root.path() } else { &applications })
        .env("XDG_DATA_HOME", root.path())
        .env("XDG_DATA_DIRS", root.path())
        .env("XDG_CONFIG_HOME", root.path())
        .env("PATH", std::env::join_paths(path).unwrap())
        .args([
            "--exact",
            "platform::browser_settings::settings_is_offered_the_default_browser_and_login_item_on_linux_and_windows",
        ])
        .env_remove(ardia_state::persistence::DATA_DIR_ENV)
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("FLATPAK_ID")
        .env(BROWSER_SETTINGS_CASE, case)
        .envs(environment)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&inside.stdout);
    assert!(
        inside.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&inside.stderr)
    );
    assert!(said.contains("1 passed"), "{said}");
}

#[test]
fn a_scratch_instance_neither_offers_nor_changes_the_default_browser() {
    check_browser_settings("scratch", None);
    check_browser_settings(
        "custom",
        Some((ardia_state::persistence::DATA_DIR_ENV, "a-scratch-data-dir")),
    );
}

#[test]
fn repeated_requests_share_one_worker_and_only_reopen_while_waiting() {
    for opened in [false, true] {
        for accepted in [false, true] {
            for clicks in 0..=2 {
                let state = Arc::new(Mutex::new(State::Idle));
                let mut prompt = Prompt::request(&state).unwrap();
                let mut opens = 0;
                let mut counted = 0;
                let waits = std::cell::Cell::new(0);
                let confirm = |waiting: &dyn Fn() -> bool| {
                    assert!(waiting());
                    waits.set(waits.get() + 1);
                    if waits.get() == 1 {
                        for _ in 0..clicks {
                            assert!(Prompt::request(&state).is_none());
                            assert!(!waiting());
                        }
                    }
                    accepted
                };
                prompt.choose(
                    || {
                        opens += 1;
                        assert!(opens <= 2);
                        assert!(Prompt::request(&state).is_none());
                        if opened {
                            DefaultRequest::Started(Some(confirm))
                        } else {
                            DefaultRequest::Failed
                        }
                    },
                    || counted += 1,
                    || Some(accepted),
                );
                assert_eq!(opens, 1 + usize::from(opened && !accepted && clicks > 0));
                assert_eq!(waits.get(), if opened { opens } else { 0 });
                assert_eq!(counted, waits.get());
                if !opened || accepted {
                    assert!(Prompt::request(&state).is_none());
                }
                drop(prompt);
                assert!(Prompt::request(&state).is_some());
            }
        }
    }
}

#[test]
fn a_retry_wakes_the_chooser_and_checks_for_acceptance_before_reopening() {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    for accepted in [false, true] {
        let state = Arc::new(Mutex::new(State::Idle));
        let mut prompt = Prompt::request(&state).unwrap();
        let (ready, waiting) = channel();
        let (done, result) = channel();
        crate::counted::thread_under("test-chooser", crate::counted::token(), move || {
            let mut opens = 0;
            let confirm = |active: &dyn Fn() -> bool| {
                let woke = std::cell::Cell::new(false);
                crate::system_setup::confirm_default_while(
                    || woke.get() && accepted,
                    active,
                    |_| {
                        ready.send(()).unwrap();
                        loop {
                            std::thread::park();
                            if !active() {
                                break;
                            }
                        }
                        woke.set(true);
                    },
                )
            };
            prompt.choose(
                || {
                    opens += 1;
                    DefaultRequest::Started((opens == 1).then_some(confirm))
                },
                || {},
                || Some(accepted),
            );
            drop(prompt);
            done.send(opens).unwrap();
        })
        .unwrap();
        waiting.recv().unwrap();
        assert!(Prompt::request(&state).is_none());
        assert_eq!(
            result.recv_timeout(Duration::from_secs(5)).unwrap(),
            if accepted { 1 } else { 2 }
        );
        assert!(Prompt::request(&state).is_some());
    }
}

#[test]
fn only_the_final_status_decides_retries_at_every_prompt_transition() {
    for clicks in 0u8..=255 {
        for confirmed in [false, true] {
            for status in [Some(false), Some(true), None] {
                check_retries(clicks, confirmed, status);
            }
        }
    }
}

#[cfg(test)]
fn check_retries(clicks: u8, confirmed: bool, status: Option<bool>) {
    let state = Arc::new(Mutex::new(State::Idle));
    let mut prompt = Prompt::request(&state).unwrap();
    let pending = std::cell::Cell::new(clicks);
    let click = || {
        let bits = pending.get();
        pending.set(bits >> 1);
        if bits & 1 != 0 {
            assert!(Prompt::request(&state).is_none());
        }
    };
    let mut launches = 0;
    let accepted = prompt.choose(
        || {
            click();
            launches += 1;
            assert!(launches <= 3);
            DefaultRequest::Started(Some(|_: &dyn Fn() -> bool| {
                click();
                confirmed
            }))
        },
        click,
        || {
            click();
            status
        },
    );
    let eligible = status == Some(false);
    let retry = eligible && clicks & 0b0000_1100 != 0;
    let again = retry && clicks & 0b1100_0000 != 0;
    assert_eq!(launches, 1 + usize::from(retry) + usize::from(again));
    assert_eq!(accepted, status == Some(true));
    let next = Prompt::request(&state);
    assert_eq!(next.is_some(), eligible);
    drop(prompt);
    if next.is_some() {
        assert!(Prompt::request(&state).is_none());
    }
    drop(next);
    assert!(Prompt::request(&state).is_some());
}

#[test]
fn a_failed_worker_start_completes_once_and_releases_the_next_click() {
    let _scope = crate::control_scope::ControlScope::isolated();
    for _ in 0..2 {
        let (done, result) = std::sync::mpsc::channel();
        start_prompt(
            move |accepted| done.send(accepted).unwrap(),
            |_, _| Err(std::io::Error::other("worker unavailable")),
        );
        assert_eq!(result.into_iter().collect::<Vec<_>>(), [false]);
    }
}

#[test]
fn only_a_successful_synchronous_request_counts_as_opened() {
    for started in [false, true] {
        for is_default in [false, true] {
            let state = Arc::new(Mutex::new(State::Idle));
            let mut prompt = Prompt::request(&state).unwrap();
            let mut opened = 0;
            let probes = std::cell::Cell::new(0);
            let accepted = prompt.choose(
                || -> DefaultRequest {
                    if started {
                        DefaultRequest::Started(None)
                    } else {
                        DefaultRequest::Failed
                    }
                },
                || opened += 1,
                || {
                    probes.set(probes.get() + 1);
                    Some(is_default)
                },
            );
            assert_eq!(probes.get(), 1);
            assert_eq!(opened, usize::from(started));
            assert_eq!(accepted, started && is_default);
        }
    }
}

#[test]
fn a_failed_retry_still_checks_the_first_chooser_for_acceptance() {
    for status in [Some(false), Some(true), None] {
        let state = Arc::new(Mutex::new(State::Idle));
        let mut prompt = Prompt::request(&state).unwrap();
        let attempts = std::cell::Cell::new(0);
        let mut opened = 0;
        let accepted = prompt.choose(
            || {
                attempts.set(attempts.get() + 1);
                if attempts.get() == 1 {
                    DefaultRequest::Started(Some(|_: &dyn Fn() -> bool| {
                        assert!(Prompt::request(&state).is_none());
                        false
                    }))
                } else {
                    DefaultRequest::Failed
                }
            },
            || opened += 1,
            || {
                if attempts.get() == 1 {
                    Some(false)
                } else {
                    status
                }
            },
        );
        assert_eq!(attempts.get(), 2);
        assert_eq!(opened, 1);
        assert_eq!(accepted, status == Some(true));
    }
}
