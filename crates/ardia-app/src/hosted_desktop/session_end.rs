use std::any::Any;
use std::io::{self, PipeReader, Read};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, IntoRawFd, RawFd};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::boot::{SESSION_END_DRAIN, TELEMETRY_SNAPSHOT_WAIT};
use crate::coordinator::AppCoordinator;
use crate::coordinator::quit::saving::save_everything_by;

const LIMIT: Duration = Duration::from_secs(2);
const STILL_HERE: Duration = Duration::from_secs(10);
const ASKED: u8 = 1;
const SAVED: u8 = 2;
const STOPPED: u8 = 3;

static WAKE: AtomicI32 = AtomicI32::new(-1);
static OWNER: AtomicI32 = AtomicI32::new(0);
static SESSION_NOTE: Mutex<()> = Mutex::new(());

type Job = Box<dyn FnOnce() + Send>;
type Mark = fn(&AppCoordinator, Instant);

pub(crate) fn save_first(app: &Arc<AppCoordinator>) -> Option<Box<dyn Any>> {
    let app = app.weak();
    let save = move |deadline| {
        pages_end_from_now_on(&app);
        save(&app, deadline, mark_ended)
    };
    match Watch::start(spawn, LIMIT, save) {
        Ok(watch) => Some(Box::new(watch)),
        Err(problem) => {
            log::warn!("a logout won't wait for the last changes to be saved: {problem}");
            None
        }
    }
}

fn spawn(job: Job) -> io::Result<()> {
    crate::counted::thread_under("ardia-session-end", crate::counted::token(), job)
}

fn save(app: &Weak<AppCoordinator>, deadline: Instant, mark: Mark) -> bool {
    let Some(app) = app.upgrade() else {
        return true;
    };
    let quitting = app.is_shutting_down();
    let saved = app.store().is_shut_down() || save_everything_by(&app, deadline);
    if quitting || app.is_shutting_down() {
        return false;
    }
    if saved {
        mark(&app, deadline);
    } else {
        log::warn!("not everything was saved before the session ended");
    }
    crate::logging::flush();
    true
}

pub(crate) fn save_for_an_announced_end(app: &Weak<AppCoordinator>) {
    save_within(LIMIT, app, note_the_end);
    let app = app.clone();
    crate::counted::schedule_under("ardia-session-end-late", STILL_HERE, move || {
        pages_count_again(&app);
    });
}

fn note_the_end(app: &AppCoordinator, deadline: Instant) {
    let _one_at_a_time = SESSION_NOTE.lock();
    if app.session_ending.load(Ordering::Acquire) {
        ardia_telemetry::expect_session_end(true, deadline);
    }
}

pub(crate) fn session_goes_on(app: &Weak<AppCoordinator>) {
    let Some(app) = app.upgrade() else {
        return;
    };
    let _one_at_a_time = SESSION_NOTE.lock();
    app.session_ending.store(false, Ordering::Release);
    ardia_telemetry::expect_session_end(false, Instant::now() + LIMIT);
}

fn pages_end_from_now_on(app: &Weak<AppCoordinator>) {
    if let Some(app) = app.upgrade() {
        app.session_ending.store(true, Ordering::Release);
    }
}

fn pages_count_again(app: &Weak<AppCoordinator>) {
    if let Some(app) = app.upgrade() {
        app.session_ending.store(false, Ordering::Release);
    }
}

fn save_within(limit: Duration, app: &Weak<AppCoordinator>, mark: Mark) {
    pages_end_from_now_on(app);
    let deadline = Instant::now() + limit;
    let (done, saved) = sync_channel(1);
    let app = app.clone();
    let tell = done.clone();
    let saving = spawn(Box::new(move || {
        if save(&app, deadline, mark) {
            let _ = tell.send(());
        }
    }));
    if saving.is_ok() {
        let _ = saved.recv_timeout(limit);
    }
    drop(done);
}

fn mark_ended(_: &AppCoordinator, deadline: Instant) {
    crate::telemetry::session_ending_captures();
    let snapshot_by = (Instant::now() + TELEMETRY_SNAPSHOT_WAIT).min(deadline);
    let ending =
        ardia_telemetry::capture_session_end(SESSION_END_DRAIN.started_counter, snapshot_by);
    if let Some((end, _)) = ending {
        end.finish_by(SESSION_END_DRAIN.finished_counter, deadline);
    }
}

struct Watch {
    wake: RawFd,
    engines: Vec<(libc::c_int, libc::sigaction)>,
}

impl Watch {
    fn start(
        spawn: fn(Job) -> io::Result<()>,
        limit: Duration,
        save: impl FnOnce(Instant) -> bool + Send + 'static,
    ) -> io::Result<Watch> {
        let sigterm = swap_handler(libc::SIGTERM, None)?;
        if !is_caught(&sigterm) {
            return Err(io::Error::other("Chromium has no SIGTERM handler yet"));
        }
        let hangup = swap_handler(libc::SIGHUP, None)?;
        let mut engines = vec![(libc::SIGTERM, sigterm)];
        engines.extend(is_caught(&hangup).then_some((libc::SIGHUP, hangup)));
        let (woken, wake) = io::pipe()?;
        let (woken, wake) = (ManuallyDrop::new(woken), wake.into_raw_fd());
        if unsafe { libc::fcntl(wake, libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
            return Err(io::Error::last_os_error());
        }
        spawn(Box::new(move || {
            save_when_asked(woken, wake, &sigterm, spawn, limit, save)
        }))?;
        OWNER.store(std::process::id().cast_signed(), Ordering::SeqCst);
        WAKE.store(wake, Ordering::SeqCst);
        let mut ours: libc::sigaction = unsafe { std::mem::zeroed() };
        ours.sa_sigaction = on_session_end as *const () as libc::sighandler_t;
        ours.sa_flags = libc::SA_RESTART | libc::SA_ONSTACK;
        let watch = Watch { wake, engines };
        for (signal, _) in &watch.engines {
            swap_handler(*signal, Some(&ours))?;
        }
        Ok(watch)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        for (signal, engines) in &self.engines {
            if is_ours(*signal) {
                let _ = swap_handler(*signal, Some(engines));
            }
        }
        tell(self.wake, STOPPED);
    }
}

fn is_caught(action: &libc::sigaction) -> bool {
    ![libc::SIG_DFL, libc::SIG_IGN].contains(&action.sa_sigaction)
}

fn is_ours(signal: libc::c_int) -> bool {
    swap_handler(signal, None)
        .is_ok_and(|now| now.sa_sigaction == on_session_end as *const () as usize)
}

fn swap_handler(signal: libc::c_int, new: Option<&libc::sigaction>) -> io::Result<libc::sigaction> {
    let new = new.map_or(std::ptr::null(), std::ptr::from_ref);
    let mut before: libc::sigaction = unsafe { std::mem::zeroed() };
    match unsafe { libc::sigaction(signal, new, &mut before) } {
        0 => Ok(before),
        _ => Err(io::Error::last_os_error()),
    }
}

extern "C" fn on_session_end(signal: libc::c_int) {
    unsafe {
        let errno = libc::__errno_location();
        let kept = *errno;
        if libc::getpid() == OWNER.load(Ordering::Relaxed) {
            tell(WAKE.load(Ordering::Relaxed), ASKED);
        } else {
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
        *errno = kept;
    }
}

fn tell(wake: RawFd, what: u8) {
    unsafe { libc::write(wake, (&raw const what).cast(), 1) };
}

fn save_when_asked(
    mut woken: ManuallyDrop<PipeReader>,
    wake: RawFd,
    engines_sigterm: &libc::sigaction,
    spawn: fn(Job) -> io::Result<()>,
    limit: Duration,
    save: impl FnOnce(Instant) -> bool + Send + 'static,
) {
    if next(&mut woken, None) != Some(ASKED) {
        return;
    }
    let deadline = Instant::now() + limit;
    let saving = spawn(Box::new(move || {
        if save(deadline) {
            tell(wake, SAVED);
        }
    }));
    if saving.is_ok() {
        while next(&mut woken, Some(deadline)) == Some(ASKED) {}
    }
    let _ = swap_handler(libc::SIGTERM, Some(engines_sigterm));
    unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
}

fn next(woken: &mut PipeReader, deadline: Option<Instant>) -> Option<u8> {
    loop {
        if let Some(deadline) = deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            let wait = i32::try_from(left.as_millis() + 1).unwrap_or(i32::MAX);
            let mut ready = libc::pollfd {
                fd: woken.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            match unsafe { libc::poll(&mut ready, 1, wait) } {
                0 => continue,
                -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => continue,
                -1 => return None,
                _ => {}
            }
        }
        let mut what = [0];
        match woken.read(&mut what) {
            Ok(1) => return Some(what[0]),
            Err(problem) if problem.kind() == io::ErrorKind::Interrupted => {}
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;
    use std::sync::OnceLock;

    use ardia_engine::MockBrowserEngine;
    use ardia_state::persistence::session::LoadOptions;
    use ardia_state::windows::WindowKind;
    use ardia_state::{Action, BrowserStore, DataDir};

    use super::*;

    const SCENARIO: &str = "ARDIA_SESSION_END_SCENARIO";
    const FOLDER: &str = "ARDIA_SESSION_END_FOLDER";
    const LATE_TAB: &str = "https://opened-just-before-the-logout.example/";
    const WITHIN_THE_LIMIT: i32 = 43;
    const AT_THE_LIMIT: i32 = 44;
    const A_SLOWER_QUIT: i32 = 45;
    const NEVER: Duration = Duration::from_secs(3600);
    const SOON: Duration = Duration::from_millis(300);
    const GIVE_UP: Duration = Duration::from_secs(120);

    static LIMIT_ENDS: OnceLock<Instant> = OnceLock::new();

    extern "C" fn engines_handler(_: libc::c_int) {
        let within = LIMIT_ENDS.get().is_some_and(|ends| Instant::now() < *ends);
        let code = if within {
            WITHIN_THE_LIMIT
        } else {
            AT_THE_LIMIT
        };
        unsafe { libc::_exit(code) };
    }

    extern "C" fn slow_engines_handler(_: libc::c_int) {}

    extern "C" fn engines_hangup_handler(_: libc::c_int) {
        unsafe { libc::_exit(A_SLOWER_QUIT) };
    }

    fn set_handler(signal: libc::c_int, handler: libc::sighandler_t) {
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = handler;
        swap_handler(signal, Some(&action)).unwrap();
    }

    fn say(what: &str) {
        println!("\nSAID {what}");
    }

    fn send(signal: libc::c_int, process: libc::pid_t) {
        let sent = Command::new("sh")
            .args(["-c", "kill -\"$0\" \"$1\""])
            .args([signal.to_string(), process.to_string()])
            .status();
        assert!(sent.unwrap().success());
    }

    fn signals_of(scenario: &str) -> Vec<libc::c_int> {
        let named = |name| match name {
            "SIGTERM" => Some(libc::SIGTERM),
            "SIGHUP" => Some(libc::SIGHUP),
            _ => None,
        };
        let named: Vec<_> = scenario.split(' ').filter_map(named).collect();
        if named.is_empty() {
            vec![libc::SIGTERM]
        } else {
            named
        }
    }

    fn open_tab(app: &AppCoordinator) {
        app.dispatch_action(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: Some(LATE_TAB.into()),
            frame: None,
        })
        .unwrap();
    }

    fn is_set(status: &str, field: &str, signal: libc::c_int) -> bool {
        let line = status.lines().find(|line| line.starts_with(field)).unwrap();
        let mask = u64::from_str_radix(line.split_whitespace().nth(1).unwrap(), 16).unwrap();
        mask & (1 << (signal - 1)) != 0
    }

    #[test]
    fn an_app_in_a_process_of_its_own() {
        let Ok(scenario) = std::env::var(SCENARIO) else {
            return;
        };
        let scenario = scenario.as_str();
        let folder = std::path::PathBuf::from(std::env::var(FOLDER).unwrap());
        let me = std::process::id().cast_signed();
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
        if scenario != "too early" {
            set_handler(
                libc::SIGTERM,
                match scenario {
                    "outlived" => slow_engines_handler as *const () as usize,
                    _ => engines_handler as *const () as usize,
                },
            );
        }
        set_handler(
            libc::SIGHUP,
            match scenario {
                "hangup ignored" => libc::SIG_IGN,
                _ => engines_hangup_handler as *const () as usize,
            },
        );
        let (store, _) = BrowserStore::open(DataDir::new(&folder), LoadOptions::default()).unwrap();
        let config = crate::CoordinatorConfig {
            data_dir: Some(folder.clone()),
            ..Default::default()
        };
        let engine = Arc::new(MockBrowserEngine::started());
        let app = AppCoordinator::new(Arc::new(store), engine, config);
        let weak = app.weak();
        let spawn: fn(Job) -> io::Result<()> = match scenario {
            "no thread" => |_| Err(io::Error::other("no more threads")),
            _ => spawn,
        };
        let limit = match scenario {
            "stuck" | "outlived" => SOON,
            "quitting" => Duration::from_secs(5),
            _ => NEVER,
        };
        let watch = Watch::start(spawn, limit, move |deadline| {
            save(&weak, deadline, |_, _| say("marked as ended"))
        });
        if ["too early", "no thread"].contains(&scenario) {
            assert!(watch.is_err());
            assert!(!is_ours(libc::SIGTERM) && !is_ours(libc::SIGHUP));
        } else {
            assert!(watch.is_ok());
            assert!(is_ours(libc::SIGTERM));
            assert_eq!(is_ours(libc::SIGHUP), scenario != "hangup ignored");
        }
        let mut watch = watch.ok();
        if scenario != "before the first window" {
            app.start();
            app.pump();
            assert!(app.store().flush(GIVE_UP));
        }
        let signals = signals_of(scenario);
        let held = (["stuck", "outlived", "announced and stuck"].contains(&scenario)
            || signals.len() > 1)
            .then(|| ardia_state::persistence::pause_next_admitted_rename_in(&folder));
        match scenario {
            "before the first window" => {}
            "quitting" => {
                open_tab(&app);
                app.hold_for_quit();
            }
            "a program it starts" => {
                let output = Command::new("cat").arg("/proc/self/status").output();
                let status = String::from_utf8(output.unwrap().stdout).unwrap();
                for signal in [libc::SIGTERM, libc::SIGHUP] {
                    for field in ["SigBlk:", "SigIgn:", "SigCgt:"] {
                        assert!(!is_set(&status, field, signal), "{status}");
                    }
                }
                std::process::exit(0);
            }
            "a copy of itself" => {
                for signal in [libc::SIGTERM, libc::SIGHUP] {
                    let copy = unsafe { libc::fork() };
                    if copy == 0 {
                        loop {
                            unsafe { libc::pause() };
                        }
                    }
                    send(signal, copy);
                    let mut ended = 0;
                    assert_eq!(unsafe { libc::waitpid(copy, &mut ended, 0) }, copy);
                    assert!(libc::WIFSIGNALED(ended));
                    assert_eq!(libc::WTERMSIG(ended), signal);
                    std::thread::sleep(Duration::from_millis(300));
                    assert!(is_ours(signal), "the copy's end was taken for the app's");
                }
                std::process::exit(0);
            }
            "after the quit" => {
                drop(watch.take());
                assert!(!is_ours(libc::SIGTERM) && !is_ours(libc::SIGHUP));
            }
            _ => open_tab(&app),
        }
        let marked: Mark = |_, _| say("expected to end");
        match scenario {
            "announced first" => save_within(NEVER, &app.weak(), marked),
            "announced and stuck" => {
                let asked = Instant::now();
                save_within(SOON, &app.weak(), marked);
                assert!(asked.elapsed() >= SOON);
                std::process::exit(0);
            }
            _ => {}
        }
        LIMIT_ENDS.set(Instant::now() + limit).unwrap();
        if scenario == "hangup ignored" {
            send(libc::SIGHUP, me);
            std::thread::sleep(SOON);
            let hangup = swap_handler(libc::SIGHUP, None).unwrap();
            assert_eq!(hangup.sa_sigaction, libc::SIG_IGN);
            assert!(is_ours(libc::SIGTERM), "an ignored SIGHUP ended the app");
        }
        send(signals[0], me);
        match (scenario, &held) {
            (_, Some((saving, finish_saving))) if signals.len() > 1 => {
                saving.recv_timeout(GIVE_UP).unwrap();
                for signal in &signals[1..] {
                    send(*signal, me);
                }
                std::thread::sleep(SOON);
                say("still saving");
                finish_saving.send(()).unwrap();
            }
            ("outlived", Some((_, finish_saving))) => {
                while is_ours(libc::SIGTERM) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                finish_saving.send(()).unwrap();
                std::thread::sleep(SOON);
                drop(watch.take());
                std::process::exit(0);
            }
            _ => {}
        }
        std::thread::sleep(GIVE_UP);
        std::process::exit(1);
    }

    struct Ran {
        code: Option<i32>,
        signal: Option<i32>,
        said: String,
        session: String,
    }

    fn run(scenario: &str, folder: &Path) -> Ran {
        use std::os::unix::process::ExitStatusExt;
        let ended = Command::new(std::env::current_exe().unwrap())
            .args([
                "an_app_in_a_process_of_its_own",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(SCENARIO, scenario)
            .env(FOLDER, folder)
            .output()
            .unwrap();
        Ran {
            code: ended.status.code(),
            signal: ended.status.signal(),
            said: String::from_utf8_lossy(&[ended.stdout, ended.stderr].concat()).into_owned(),
            session: std::fs::read_to_string(folder.join("session.json")).unwrap_or_default(),
        }
    }

    fn run_fresh(scenario: &str) -> Ran {
        run(scenario, tempfile::tempdir().unwrap().path())
    }

    #[test]
    fn a_logout_saves_the_last_change_marks_the_end_and_goes_on_to_chromium() {
        let ran = run_fresh("saved");
        assert_eq!(ran.code, Some(WITHIN_THE_LIMIT), "{}", ran.said);
        assert!(ran.session.contains(LATE_TAB), "{}", ran.session);
        assert!(ran.said.contains("SAID marked as ended"), "{}", ran.said);
    }

    #[test]
    fn a_stuck_save_holds_a_logout_up_only_until_the_limit_and_marks_no_end() {
        let ran = run_fresh("stuck");
        assert_eq!(ran.code, Some(AT_THE_LIMIT), "{}", ran.said);
        assert!(!ran.said.contains("SAID marked as ended"), "{}", ran.said);
    }

    #[test]
    fn a_logout_the_desktop_announced_first_is_marked_for_good_by_the_signal() {
        let ran = run_fresh("announced first");
        assert_eq!(ran.code, Some(WITHIN_THE_LIMIT), "{}", ran.said);
        assert!(ran.session.contains(LATE_TAB), "{}", ran.session);
        for said in ["SAID expected to end", "SAID marked as ended"] {
            assert_eq!(ran.said.matches(said).count(), 1, "{}", ran.said);
        }
    }

    #[test]
    fn pages_count_as_crashed_again_once_a_logout_is_called_off() {
        let folder = tempfile::tempdir().unwrap();
        let data = DataDir::new(folder.path());
        let (store, _) = BrowserStore::open(data, LoadOptions::default()).unwrap();
        let engine = Arc::new(MockBrowserEngine::started());
        let app = AppCoordinator::new(Arc::new(store), engine, crate::CoordinatorConfig::default());
        save_within(NEVER, &app.weak(), |_, _| {});
        assert!(app.pages_end_with_the_app());
        session_goes_on(&app.weak());
        assert!(!app.pages_end_with_the_app());
    }

    #[test]
    fn a_stuck_save_holds_the_desktop_up_only_until_the_limit() {
        let ran = run_fresh("announced and stuck");
        assert_eq!(ran.code, Some(0), "{}", ran.said);
        assert!(!ran.said.contains("SAID expected to end"), "{}", ran.said);
    }

    #[test]
    fn an_app_that_outlives_the_wait_survives_a_late_save_and_its_own_quit() {
        let ran = run_fresh("outlived");
        assert_eq!((ran.code, ran.signal), (Some(0), None), "{}", ran.said);
    }

    #[test]
    fn a_hangup_ends_ardia_like_sigterm() {
        let ran = run_fresh("SIGHUP");
        assert_eq!(ran.code, Some(WITHIN_THE_LIMIT), "{}", ran.said);
        assert!(ran.session.contains(LATE_TAB), "{}", ran.session);
        assert!(ran.said.contains("SAID marked as ended"), "{}", ran.said);
    }

    #[test]
    fn no_further_signal_cuts_the_save_short_or_starts_a_slower_quit() {
        for scenario in [
            "SIGTERM SIGHUP",
            "SIGHUP SIGTERM",
            "SIGTERM SIGTERM",
            "SIGHUP SIGHUP",
            "SIGTERM SIGHUP SIGTERM SIGHUP",
        ] {
            let ran = run_fresh(scenario);
            assert_eq!(ran.code, Some(WITHIN_THE_LIMIT), "{scenario}: {}", ran.said);
            for said in ["SAID still saving", "SAID marked as ended"] {
                assert_eq!(
                    ran.said.matches(said).count(),
                    1,
                    "{scenario}: {}",
                    ran.said
                );
            }
            assert!(
                ran.session.contains(LATE_TAB),
                "{scenario}: {}",
                ran.session
            );
        }
    }

    #[test]
    fn a_hangup_ignored_before_the_start_stays_ignored() {
        let ran = run_fresh("hangup ignored");
        assert_eq!(ran.code, Some(WITHIN_THE_LIMIT), "{}", ran.said);
    }

    #[test]
    fn a_quit_under_way_keeps_its_time_and_marks_its_own_end() {
        let ran = run_fresh("quitting");
        assert_eq!(ran.code, Some(AT_THE_LIMIT), "{}", ran.said);
        assert!(!ran.said.contains("SAID marked as ended"), "{}", ran.said);
        assert!(ran.session.contains(LATE_TAB), "{}", ran.session);
    }

    #[test]
    fn a_logout_before_the_first_window_keeps_the_saved_session() {
        let folder = tempfile::tempdir().unwrap();
        let before = run("saved", folder.path());
        assert!(before.session.contains(LATE_TAB), "{}", before.session);
        let ran = run("before the first window", folder.path());
        assert_eq!(ran.code, Some(WITHIN_THE_LIMIT), "{}", ran.said);
        assert!(ran.session.contains(LATE_TAB), "{}", ran.session);
    }

    #[test]
    fn without_chromiums_handler_or_a_thread_nothing_changes() {
        let early = run_fresh("too early");
        assert_eq!(early.signal, Some(libc::SIGTERM), "{}", early.said);
        for scenario in ["no thread", "after the quit"] {
            let ran = run_fresh(scenario);
            assert_eq!(ran.code, Some(WITHIN_THE_LIMIT), "{scenario}: {}", ran.said);
            assert!(!ran.said.contains("SAID marked as ended"), "{}", ran.said);
        }
    }

    #[test]
    fn other_processes_never_get_the_handler() {
        for scenario in ["a program it starts", "a copy of itself"] {
            let ran = run_fresh(scenario);
            assert_eq!(ran.code, Some(0), "{scenario}: {}", ran.said);
        }
    }
}
