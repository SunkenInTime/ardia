use std::path::{Path, PathBuf};

use super::{
    Bin, CURRENT, Cause, LinkedOne, Places, Program, Refusal, Seen, Swapped, os, pointer, refusal,
};

pub(super) const BROWSER: &str = ".browser-launcher";

pub(super) fn target(program: &Program, plugin: &str, places: &Places) -> PathBuf {
    places
        .plugin_store(plugin)
        .join(CURRENT)
        .join(&program.path)
}

pub(super) fn commit(
    bin: &Bin,
    program: &Program,
    plugin: &str,
    places: &Places,
    seen: &Seen,
) -> Result<LinkedOne, Refusal> {
    let link = |path: &std::path::Path| {
        commit_link(
            bin,
            &program.name,
            &places.bin_dir,
            &os::path_bytes(path),
            seen,
        )
    };
    if places.confined.is_none()
        && plugin == "cli"
        && let Some(launcher) = os::browser_launcher(&places.shadowable, &program.name)
    {
        let store = places.plugin_store(plugin);
        let path = store.join(BROWSER);
        let changed = std::fs::read_link(&path).ok().as_ref() != Some(&launcher);
        if changed
            && !launcher
                .to_str()
                .is_some_and(|value| pointer::swap(&store, BROWSER, value))
        {
            return Err(refusal(
                format!("{} couldn't be linked", path.display()),
                Cause::Io,
            ));
        }
        let done = link(&path)?;
        if changed || matches!(done, LinkedOne::Written(_)) {
            telemetry::counts::count("plugin_programs_left_to_ardia_launcher");
        }
        return Ok(done);
    }
    link(&target(program, plugin, places))
}

pub(super) fn commit_link(
    bin: &Bin,
    name: &str,
    shown_in: &Path,
    target: &[u8],
    seen: &Seen,
) -> Result<LinkedOne, Refusal> {
    let shown = shown_in.join(name).display().to_string();
    let failed = refusal(format!("{shown} couldn't be linked"), Cause::Io);
    let changed = refusal(
        format!("{shown} changed while it was being linked; remove it to use this one"),
        Cause::Taken,
    );
    let now = bin.target_bytes(name);
    let written = || LinkedOne::Written(target.to_vec());
    match seen {
        Seen::Absent => {
            if bin.create(name, target) {
                Ok(written())
            } else if bin.exists(name) == Some(true) {
                Err(changed)
            } else {
                Err(failed)
            }
        }
        Seen::Present(_) if now.as_deref() == Some(target) => Ok(LinkedOne::Kept),
        Seen::Present(existing) if now.as_ref() != Some(existing) => Err(changed),
        Seen::Present(existing) => match bin.swap(name, existing, target) {
            Swapped::Done => Ok(written()),
            Swapped::Changed => Err(changed),
            Swapped::Failed => Err(failed),
        },
        Seen::HandOff(old, earlier) => {
            match bin.swap_from(name, old, earlier, target, &bin.store, || {}) {
                Swapped::Done => Ok(written()),
                Swapped::Changed => Err(changed),
                Swapped::Failed => Err(failed),
            }
        }
    }
}
