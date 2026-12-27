use std::time::{Duration, Instant};

use crate::import_readers::dia_tabs::{
    BUNDLE_ID, Consent, DIDNT_OPEN, DiaApp, DiaError, DiaTabsResult, NOT_INSTALLED, ScriptWindow,
    read, script_error,
};
use crate::platform::spawn_answer::{Keeps, answer};

pub struct SystemDia {
    launched: bool,
    timeout: Duration,
}

impl Default for SystemDia {
    fn default() -> Self {
        SystemDia {
            launched: false,
            timeout: Duration::from_secs(10),
        }
    }
}

const WINDOWS_SCRIPT: &str = r#"
const dia = Application("company.thebrowser.dia");
JSON.stringify(dia.windows().map((w, wi) => ({
  id: String(w.id()), name: String(w.name() || ""), index: w.index() || wi + 1,
  profiles: w.profiles().map((p, pi) => ({
    name: String(p.name() || ""), index: p.index() || pi + 1,
    tabs: p.tabs().map((t) => ({ id: String(t.id()), title: String(t.title() || ""), url: t.url() || null,
      isPinned: !!t.isPinned(), isFocused: !!t.isFocused() }))
  }))
})));
"#;

const SCRIPT_OUTPUT_BYTES: usize = 32 * 1024 * 1024;
const SCRIPT_ERROR_BYTES: usize = 64 * 1024;

fn osascript(script: &str, timeout: Duration) -> Result<String, DiaError> {
    let mut command = std::process::Command::new("/usr/bin/osascript");
    command.args(["-l", "JavaScript", "-e", script]);
    ask(&mut command, timeout)
}

fn ask(command: &mut std::process::Command, timeout: Duration) -> Result<String, DiaError> {
    let deadline = Instant::now() + timeout;
    let keeps = Keeps {
        stdout: Some(SCRIPT_OUTPUT_BYTES + 1),
        stderr: Some(SCRIPT_ERROR_BYTES),
        stops_children: true,
    };
    let answer = answer(command, keeps, || Instant::now() >= deadline)
        .map_err(|e| DiaError::Unreadable(format!("Dia couldn't list its tabs ({e})")))?;
    let Some(answer) = answer else {
        return Err(DiaError::Unreadable(format!(
            "Dia didn't answer within {} seconds",
            timeout.as_secs()
        )));
    };
    if answer.stdout.len() > SCRIPT_OUTPUT_BYTES {
        return Err(DiaError::Unreadable(
            "Dia listed more tabs than Ardia can read".into(),
        ));
    }
    if answer.status.success() {
        return Ok(String::from_utf8_lossy(&answer.stdout).into_owned());
    }
    Err(script_error(&String::from_utf8_lossy(&answer.stderr)))
}

fn running_now() -> bool {
    osascript(
        &format!("Application(\"{BUNDLE_ID}\").running()"),
        Duration::from_secs(5),
    )
    .is_ok_and(|out| out.trim() == "true")
}

impl DiaApp for SystemDia {
    fn is_running(&self) -> bool {
        running_now()
    }

    fn launch_hidden(&mut self) -> Result<(), DiaError> {
        if crate::app_icons::browser_app_path("dia").is_none() {
            return Err(DiaError::NotFound(NOT_INSTALLED.into()));
        }
        let opened = std::process::Command::new("/usr/bin/open")
            .args(["-g", "-j", "-b", BUNDLE_ID])
            .status()
            .is_ok_and(|s| s.success());
        if !opened {
            return Err(DiaError::NotRunning(DIDNT_OPEN.into()));
        }
        self.launched = true;
        Ok(())
    }

    fn consent(&self) -> Consent {
        if !running_now() {
            return if crate::app_icons::browser_app_path("dia").is_some() {
                Consent::NotRunning
            } else {
                Consent::NotInstalled
            };
        }
        Consent::Granted
    }

    fn quit_if_launched(&mut self) {
        if std::mem::take(&mut self.launched) {
            let _ = osascript(
                &format!("Application(\"{BUNDLE_ID}\").quit()"),
                Duration::from_secs(5),
            );
        }
    }

    fn windows(&self) -> Result<Vec<ScriptWindow>, DiaError> {
        for _ in 0..3 {
            let out = osascript(WINDOWS_SCRIPT, self.timeout)?;
            if let Ok(windows) = serde_json::from_str::<Vec<ScriptWindow>>(out.trim()) {
                return Ok(windows);
            }
        }
        Err(DiaError::Unreadable(
            "Dia's tabs kept changing while they were read. Try again.".into(),
        ))
    }
}

pub fn read_from_dia() -> Result<DiaTabsResult, DiaError> {
    read(
        &mut SystemDia::default(),
        Duration::from_secs(20),
        Duration::from_millis(500),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_answer_bigger_than_the_pipe_is_read_while_it_runs() {
        let out = osascript("'a'.repeat(300000)", Duration::from_secs(8)).unwrap();
        assert_eq!(out.trim().len(), 300_000);
    }

    #[test]
    fn a_child_that_keeps_the_output_open_holds_no_import_up() {
        let mut command = std::process::Command::new("/bin/sh");
        command.args(["-c", "sleep 20 & echo $!"]);
        let out = ask(&mut command, Duration::from_secs(10)).unwrap();
        let child = out.trim().parse().unwrap();
        let runs = unsafe { libc::kill(child, libc::SIGKILL) } == 0;
        assert!(runs, "the import waited until the child was gone");
    }
}
