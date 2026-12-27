use crate::system_setup::DefaultRequest;
pub use desktop::DesktopSystem as PlatformSystem;

pub(crate) fn confirmed_default(_calls: &PlatformSystem) -> bool {
    false
}

pub(crate) fn set_default_from_settings() -> DefaultRequest {
    if desktop::set_default() {
        DefaultRequest::Started(None)
    } else {
        DefaultRequest::Failed
    }
}

pub mod desktop {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use crate::platform::spawn_answer::{Keeps, answer};
    use crate::system_setup::{
        LoginStatus, SystemCalls, desktop_id, links_open_in, says_yes,
        xdg_settings_has_no_backend_for,
    };

    const XDG_SETTINGS_WAIT: Duration = Duration::from_secs(10);
    const ANSWER_LIMIT: usize = 1 << 20;
    const WEB_SCHEMES: [&str; 2] = ["x-scheme-handler/http", "x-scheme-handler/https"];

    pub fn xdg_settings_command(args: &[&str], current_desktop: &str) -> Command {
        let mut command = Command::new("xdg-settings");
        command.args(args);
        if xdg_settings_has_no_backend_for(current_desktop) {
            command
                .env_remove("BROWSER")
                .env_remove("XDG_CURRENT_DESKTOP");
        }
        command
    }

    fn current_desktop() -> String {
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
    }

    fn xdg_settings(args: &[&str]) -> Option<Vec<u8>> {
        ask(xdg_settings_command(args, &current_desktop()))
    }

    fn desktop_link_handler(scheme: &str) -> Option<Vec<u8>> {
        let mut command = Command::new("xdg-mime");
        command.args(["query", "default", scheme]);
        ask(command)
    }

    fn ask(command: Command) -> Option<Vec<u8>> {
        run(command, true, out_of_time())
    }

    fn out_of_time() -> impl FnMut() -> bool {
        let deadline = Instant::now() + XDG_SETTINGS_WAIT;
        move || Instant::now() >= deadline
    }

    pub(super) fn run(
        mut command: Command,
        keeps_output: bool,
        expired: impl FnMut() -> bool,
    ) -> Option<Vec<u8>> {
        let program = command.get_program().to_string_lossy().into_owned();
        let answer = answer(
            &mut command,
            Keeps {
                stdout: keeps_output.then_some(ANSWER_LIMIT),
                stderr: None,
                stops_children: true,
            },
            expired,
        )
        .inspect_err(|problem| log::warn!("[system] {program} didn't start: {problem}"))
        .ok()?;
        let Some(answer) = answer else {
            log::warn!("[system] {program} didn't answer in time");
            return None;
        };
        answer.status.success().then_some(answer.stdout)
    }

    fn own_id() -> String {
        desktop_id(std::env::var("FLATPAK_ID").ok().as_deref())
    }

    pub(super) fn set_default() -> bool {
        let command = xdg_settings_command(
            &["set", "default-web-browser", &own_id()],
            &current_desktop(),
        );
        let set = run(command, false, out_of_time()).is_some();
        if !set {
            log::warn!("[system] xdg-settings couldn't set Ardia as the default browser");
        }
        set
    }

    pub struct DesktopSystem;

    impl SystemCalls for DesktopSystem {
        fn is_default_browser(&self) -> bool {
            let id = own_id();
            xdg_settings(&["check", "default-web-browser", &id]).is_some_and(|out| says_yes(&out))
                && (!xdg_settings_has_no_backend_for(&current_desktop())
                    || links_open_in(&id, &WEB_SCHEMES.map(desktop_link_handler), |resolver| {
                        ask(Command::new(resolver))
                    }))
        }

        fn set_default_browser(&self) -> bool {
            set_default() && self.is_default_browser()
        }

        fn in_dock(&self) -> Option<bool> {
            None
        }

        fn add_to_dock(&self) -> bool {
            false
        }

        fn login_status(&self) -> LoginStatus {
            crate::system_setup::login_status_from_probe()
        }

        fn set_login(&self, enabled: bool) -> bool {
            crate::system_probe::set_open_at_login_now(enabled)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::desktop;

    #[test]
    fn xdg_settings_drops_the_desktop_hint_and_browser_only_on_generic_desktops() {
        let removed = |current: &str| -> Vec<String> {
            desktop::xdg_settings_command(
                &["check", "default-web-browser", "ardia.desktop"],
                current,
            )
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(key, _)| key.to_string_lossy().into_owned())
            .collect()
        };
        assert_eq!(removed("Hyprland"), ["BROWSER", "XDG_CURRENT_DESKTOP"]);
        assert!(removed("ubuntu:GNOME").is_empty());
        assert!(removed("").is_empty());
    }

    pub(crate) struct Holder(libc::pid_t);

    impl Holder {
        pub(crate) fn named(text: &str) -> Self {
            Self(text.trim().parse().expect("the helper names its child"))
        }

        pub(crate) fn runs(&self) -> bool {
            crate::posix::read_lossy(format!("/proc/{}/stat", self.0)).is_some_and(|stat| {
                let (_, state) = stat.rsplit_once(')').unwrap();
                !state.starts_with(" Z")
            })
        }
    }

    impl Drop for Holder {
        fn drop(&mut self) {
            unsafe {
                libc::kill(self.0, libc::SIGKILL);
            }
        }
    }

    fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, finished) = std::sync::mpsc::channel();
        crate::counted::thread_under("test-helper", crate::counted::token(), move || {
            let _ = done.send(work());
        })
        .unwrap();
        finished
            .recv_timeout(Duration::from_secs(20))
            .expect("the helper's caller is still waiting")
    }

    fn shell(script: &str, argument: &std::path::Path) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script, "sh"]).arg(argument);
        command
    }

    #[test]
    fn a_child_that_keeps_the_output_open_holds_nobody_up() {
        let command = shell("sleep 60 & echo $!", "".as_ref());
        let out = in_time(move || desktop::run(command, true, || false));
        let holder = Holder::named(std::str::from_utf8(&out.unwrap()).unwrap());
        assert!(holder.runs(), "the output was still open");
    }

    #[test]
    fn an_answer_longer_than_the_pipe_arrives_whole() {
        let long = "head -c 300000 /dev/zero | tr '\\0' y";
        let out = in_time(move || desktop::run(shell(long, "".as_ref()), true, || false));
        assert_eq!(out.unwrap(), vec![b'y'; 300_000]);
    }

    #[test]
    fn a_child_that_never_stops_writing_holds_nobody_up() {
        let endless = "yes | head -c 200000000 &";
        let out = in_time(move || desktop::run(shell(endless, "".as_ref()), true, || false));
        assert!(out.is_some_and(|out| out.len() <= 1 << 20));
    }

    #[test]
    fn a_helper_out_of_time_is_stopped_with_its_children() {
        let named = tempfile::NamedTempFile::new().unwrap();
        let path = named.path().to_owned();
        let name = move || std::fs::read_to_string(&path).unwrap();
        let ready = name.clone();
        let command = shell("sleep 60 & echo $! > \"$1\"; wait", named.path());
        let out = in_time(move || desktop::run(command, true, || ready().ends_with('\n')));
        assert_eq!(out, None);
        let holder = Holder::named(&name());
        let deadline = Instant::now() + Duration::from_secs(20);
        while holder.runs() {
            assert!(Instant::now() < deadline, "its child still runs");
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_command_run_for_its_effect_gets_no_pipe() {
        let script = "[ \"$(readlink /proc/$$/fd/1)\" = /dev/null ]";
        assert!(desktop::run(shell(script, "".as_ref()), false, || false).is_some());
        assert!(desktop::run(shell(script, "".as_ref()), true, || false).is_none());
    }

    #[test]
    fn settings_takes_the_next_request_while_a_helpers_child_still_runs() {
        let named = tempfile::NamedTempFile::new().unwrap();
        let path = named.path().to_str().unwrap().to_owned();
        in_time(move || {
            crate::platform::browser_settings::check_browser_settings(
                "held-output",
                Some(("ARDIA_TEST_HOLDERS", &path)),
            );
        });
        let holders: Vec<Holder> = std::fs::read_to_string(named.path())
            .unwrap()
            .lines()
            .map(Holder::named)
            .collect();
        assert_eq!(holders.len(), 2);
        assert!(holders.iter().all(Holder::runs));
    }
}
