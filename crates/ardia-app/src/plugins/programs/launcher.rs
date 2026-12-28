use std::path::PathBuf;

use super::{
    Bin, CURRENT, Cause, LinkedOne, Places, Program, Refusal, Seen, commit_link, os, pointer,
    refusal,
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
            ardia_telemetry::counts::count("plugin_programs_left_to_ardia_launcher");
        }
        return Ok(done);
    }
    link(&target(program, plugin, places))
}

pub fn settle_bin(places: &Places) {
    if let Some(_held) = super::bin_lock(places)
        && let Ok(bin) = Bin::open(places, false)
    {
        let names: Vec<String> = bin
            .links_into_store(places)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        os::settle_runners(&bin.path, &bin.store, &names);
    }
    tell_terminals(places);
}

fn tell_terminals(places: &Places) {
    let Some(tell) = os::TELL_TERMINALS.filter(|_| places.confined.is_none() && !cfg!(test)) else {
        return;
    };
    let linked = Bin::open(places, false).is_ok_and(|bin| !bin.links_into_store(places).is_empty());
    if linked || places.bin_dir.is_dir() {
        tell(&places.bin_dir, linked);
    }
}
