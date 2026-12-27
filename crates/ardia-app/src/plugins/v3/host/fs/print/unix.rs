use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::PluginCtx;

pub(super) fn send(ctx: &PluginCtx, file: File, _path: &Path) -> Result<bool, String> {
    let mut child = None;
    let mut last_error = None;
    for program in ["/usr/bin/lpr", "/usr/bin/lp", "lpr", "lp"] {
        let input = file.try_clone().map_err(|e| e.to_string())?;
        let mut command = Command::new(program);
        command
            .stdin(input)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match crate::spawn::spawn(&mut command) {
            Ok(spawned) => {
                child = Some(spawned);
                break;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                last_error = Some(error);
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    drop(file);
    let Some(mut child) = child else {
        return Err(last_error
            .map(|e| e.to_string())
            .unwrap_or_else(|| "no print command found".into()));
    };
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(status.success());
        }
        if !ctx.alive() || Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
