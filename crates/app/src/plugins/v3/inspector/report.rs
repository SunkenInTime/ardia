use std::time::Instant;

use shell::{ConsoleLine, Diagnostics};
use ui::plugins::inspector::{AppReport, ExtensionRow, PluginReport, ViewTimingRow};

use super::super::manager::{Inspected, Manager};
use super::super::pillars::Pillars;
use super::super::scripts::Rule;
use super::super::url_match;
use super::proc_stats::CpuMeter;

pub fn console_rows(diagnostics: &Diagnostics) -> Vec<ConsoleLine> {
    diagnostics
        .console()
        .into_iter()
        .map(|line| ConsoleLine {
            message: super::ledger::inert(&line.message),
            ..line
        })
        .collect()
}

pub fn view_rows(diagnostics: &Diagnostics) -> Vec<ViewTimingRow> {
    diagnostics
        .renders()
        .into_iter()
        .map(|(view, timing)| ViewTimingRow {
            view,
            renders: timing.renders,
            last_ms: timing.last_ms,
            average_ms: timing.average_ms,
            peak_ms: timing.peak_ms,
        })
        .collect()
}

pub const MATCHED: &str = "runs on the active tab";
pub const UNMATCHED: &str = "declared, not on the active tab";
pub const NO_TAB: &str = "declared, no active tab";

pub fn match_status(rule: &Rule, active_url: Option<&str>) -> &'static str {
    match active_url {
        None => NO_TAB,
        Some(url) if url_match::matches_url(&rule.matches, &rule.exclude_matches, url) => MATCHED,
        Some(_) => UNMATCHED,
    }
}

pub fn asset_row(kind: &str, id: &str, rule: &Rule, active_url: Option<&str>) -> String {
    format!(
        "{kind} {id}  {}  {}",
        rule.matches.join(", "),
        match_status(rule, active_url)
    )
}

fn page_assets(pillars: &Pillars, active_url: Option<&str>) -> (Vec<String>, Vec<String>) {
    let set = pillars.scripts.lock();
    let scripts = set
        .scripts
        .iter()
        .map(|script| asset_row("script", &script.id, &script.rule, active_url))
        .collect();
    let styles = set
        .styles
        .iter()
        .map(|style| asset_row("style", &style.id, &style.rule, active_url))
        .collect();
    (scripts, styles)
}

pub fn plugin_report(
    manager: &Manager,
    inspected: Inspected,
    meter: &mut CpuMeter,
    now: Instant,
) -> PluginReport {
    let Inspected {
        id,
        manifest,
        problems,
        ctx,
    } = inspected;
    let (name, version) = manifest
        .as_ref()
        .map(|manifest| (manifest.name.clone(), manifest.version.clone()))
        .unwrap_or_else(|| (id.clone(), String::new()));
    let mut report = PluginReport {
        owner: super::super::host::owner_of(&id),
        name,
        version,
        running: ctx.is_some(),
        problems,
        last_reload_ms: manager.last_reload_ms(&id),
        ..PluginReport::default()
    };
    if let Some(ctx) = ctx {
        report.runtime = ctx.runtime_token;
        report.processes = ctx.processes.sampled_rows(meter, now);
        let (counts, log) = ctx.audit.snapshot();
        report.access_counts = counts;
        report.access_log = log;
        if let Some(runtime) = ctx.runtime() {
            report.console = console_rows(runtime.diagnostics());
            report.views = view_rows(runtime.diagnostics());
        }
    }
    if let Some(pillars) = manager.pillars(&id) {
        report.extensions = pillars
            .owned()
            .into_iter()
            .map(|owned| ExtensionRow {
                name: owned.name,
                id: owned.id,
                profile: owned.profile,
            })
            .collect();
        let active_url = manager.active_tab_url();
        let (scripts, styles) = page_assets(&pillars, active_url.as_deref());
        report.scripts = scripts;
        report.styles = styles;
        report.bridge_clients = pillars.bridge().map_or(0, |bridge| bridge.clients().len());
    }
    report.id = id;
    report
}

pub fn report(manager: &Manager, meter: &mut CpuMeter, now: Instant) -> AppReport {
    let plugins: Vec<PluginReport> = manager
        .inspected()
        .into_iter()
        .map(|inspected| plugin_report(manager, inspected, meter, now))
        .collect();
    let live: Vec<u32> = plugins
        .iter()
        .flat_map(|plugin| plugin.processes.iter().map(|row| row.pid))
        .collect();
    meter.forget_except(&live);
    AppReport {
        safe_mode: manager.safe_mode().map(|reason| reason.banner().to_owned()),
        plugins,
    }
}
