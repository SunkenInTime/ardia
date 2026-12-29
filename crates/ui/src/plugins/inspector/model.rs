use std::rc::Rc;

use gpui::{App, Global, SharedString};
use shell::ConsoleLine;

use crate::chrome_slots::{Composition, ContributionInfo, PanelInfo, SlotId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stream {
    Stdout,
    Stderr,
}

impl Stream {
    pub fn as_str(self) -> &'static str {
        match self {
            Stream::Stdout => "stdout",
            Stream::Stderr => "stderr",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TailLine {
    pub stream: Stream,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcessRow {
    pub id: u64,
    pub pid: u32,
    pub argv: Vec<String>,
    pub cpu_percent: Option<f32>,
    pub rss_bytes: Option<u64>,
    pub tail: Vec<TailLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionRow {
    pub name: String,
    pub id: String,
    pub profile: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewTimingRow {
    pub view: String,
    pub renders: u64,
    pub last_ms: f64,
    pub average_ms: f64,
    pub peak_ms: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccessCountRow {
    pub domain: String,
    pub calls: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccessAuditRow {
    pub at_ms: u64,
    pub domain: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginReport {
    pub id: String,
    pub owner: String,
    pub name: String,
    pub version: String,
    pub running: bool,
    pub runtime: u64,
    pub problems: Vec<String>,
    pub processes: Vec<ProcessRow>,
    pub extensions: Vec<ExtensionRow>,
    pub scripts: Vec<String>,
    pub styles: Vec<String>,
    pub bridge_clients: usize,
    pub console: Vec<ConsoleLine>,
    pub views: Vec<ViewTimingRow>,
    pub access_counts: Vec<AccessCountRow>,
    pub access_log: Vec<AccessAuditRow>,
    pub last_reload_ms: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppReport {
    pub safe_mode: Option<String>,
    pub plugins: Vec<PluginReport>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotRow {
    pub contribution: u64,
    pub place: SharedString,
    pub mode: &'static str,
    pub priority: i32,
    pub muted: bool,
    pub shadowed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginSection {
    pub report: PluginReport,
    pub slots: Vec<SlotRow>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectorSnapshot {
    pub safe_mode: Option<String>,
    pub latched: bool,
    pub plugins: Vec<PluginSection>,
}

impl InspectorSnapshot {
    pub fn plugin(&self, id: &str) -> Option<&PluginSection> {
        self.plugins.iter().find(|section| section.report.id == id)
    }

    pub fn slot_count(&self) -> usize {
        self.plugins.iter().map(|section| section.slots.len()).sum()
    }
}

pub fn mode_name(mode: Composition) -> &'static str {
    match mode {
        Composition::Prepend => "prepend",
        Composition::Append => "append",
        Composition::Wrap => "wrap",
        Composition::Replace => "replace",
    }
}

fn slot_row(info: &ContributionInfo) -> SlotRow {
    SlotRow {
        contribution: info.id,
        place: SharedString::new_static(info.slot.as_str()),
        mode: mode_name(info.mode),
        priority: info.priority,
        muted: info.silenced,
        shadowed: info.shadowed && !info.silenced,
    }
}

fn panel_row(panel: &PanelInfo, latched: bool) -> SlotRow {
    SlotRow {
        contribution: panel.id,
        place: SharedString::from(format!(
            "{} · {}",
            SlotId::dock(panel.edge).as_str(),
            panel.panel
        )),
        mode: "dock",
        priority: 0,
        muted: panel.silenced,
        shadowed: latched && !panel.silenced,
    }
}

pub fn assemble(
    report: AppReport,
    contributions: &[ContributionInfo],
    panels: &[PanelInfo],
    latched: bool,
) -> InspectorSnapshot {
    let mut plugins: Vec<PluginSection> = report
        .plugins
        .into_iter()
        .map(|report| {
            let mut slots: Vec<SlotRow> = contributions
                .iter()
                .filter(|info| info.owner.as_ref() == report.owner)
                .map(slot_row)
                .collect();
            slots.extend(
                panels
                    .iter()
                    .filter(|panel| panel.owner.as_ref() == report.owner)
                    .map(|panel| panel_row(panel, latched)),
            );
            slots.sort_by(|a, b| {
                a.place
                    .cmp(&b.place)
                    .then(a.contribution.cmp(&b.contribution))
            });
            PluginSection { report, slots }
        })
        .collect();
    plugins.sort_by(|a, b| {
        b.report
            .running
            .cmp(&a.report.running)
            .then_with(|| a.report.name.cmp(&b.report.name))
            .then_with(|| a.report.id.cmp(&b.report.id))
    });
    InspectorSnapshot {
        safe_mode: report.safe_mode,
        latched,
        plugins,
    }
}

pub fn every_contribution(cx: &App) -> Vec<ContributionInfo> {
    SlotId::ALL
        .iter()
        .flat_map(|slot| crate::chrome_slots::contributions(*slot, cx))
        .collect()
}

pub fn snapshot(report: AppReport, cx: &App) -> InspectorSnapshot {
    assemble(
        report,
        &every_contribution(cx),
        &crate::chrome_slots::dock_panels(cx),
        crate::chrome_slots::is_latched(cx),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InspectorAction {
    Reload(String),
    Disable(String),
    Kill {
        plugin: String,
        runtime: u64,
        process: u64,
    },
    EnterSafeMode,
    ExitSafeMode,
}

pub trait InspectorSource {
    fn report(&self, cx: &App) -> AppReport;
    fn act(&self, action: InspectorAction, cx: &mut App);
    fn request_safe_mode(&self, on: bool, cx: &mut App);
}

#[derive(Clone, Default)]
pub struct InspectorSourceGlobal(pub Option<Rc<dyn InspectorSource>>);

impl Global for InspectorSourceGlobal {}

pub fn install_source(source: Rc<dyn InspectorSource>, cx: &mut App) {
    cx.set_global(InspectorSourceGlobal(Some(source)));
}

pub fn source(cx: &App) -> Option<Rc<dyn InspectorSource>> {
    cx.try_global::<InspectorSourceGlobal>()
        .and_then(|global| global.0.clone())
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn format_ms(ms: f64) -> String {
    if !ms.is_finite() || ms < 0.0 {
        return "–".to_owned();
    }
    if ms < 10.0 {
        format!("{ms:.2} ms")
    } else {
        format!("{ms:.1} ms")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use state::docks::DockEdge;

    fn info(id: u64, owner: &str, slot: SlotId, mode: Composition) -> ContributionInfo {
        ContributionInfo {
            id,
            owner: SharedString::from(owner.to_owned()),
            slot,
            mode,
            priority: 0,
            shadowed: false,
            silenced: false,
        }
    }

    fn report(id: &str, running: bool) -> PluginReport {
        PluginReport {
            id: id.to_owned(),
            owner: format!("plugin:{id}"),
            name: id.to_uppercase(),
            running,
            ..PluginReport::default()
        }
    }

    #[test]
    fn slots_and_dock_panels_group_under_the_plugin_that_owns_them() {
        let contributions = vec![
            info(3, "plugin:b", SlotId::SidebarTabRow, Composition::Wrap),
            info(1, "plugin:a", SlotId::WindowRoot, Composition::Replace),
            ContributionInfo {
                silenced: true,
                shadowed: true,
                ..info(2, "plugin:a", SlotId::ContentOverlay, Composition::Append)
            },
            info(9, "someone-else", SlotId::ToolbarRoot, Composition::Prepend),
        ];
        let panels = vec![PanelInfo {
            id: 7,
            panel: "a.chat".into(),
            title: "Chat".into(),
            owner: "plugin:a".into(),
            edge: DockEdge::Right,
            silenced: false,
        }];
        let snapshot = assemble(
            AppReport {
                safe_mode: Some("paused".into()),
                plugins: vec![report("b", false), report("a", true)],
            },
            &contributions,
            &panels,
            true,
        );
        assert!(snapshot.latched);
        assert_eq!(snapshot.safe_mode.as_deref(), Some("paused"));
        let order: Vec<&str> = snapshot
            .plugins
            .iter()
            .map(|section| section.report.id.as_str())
            .collect();
        assert_eq!(order, vec!["a", "b"], "running plugins come first");
        let a = snapshot.plugin("a").unwrap();
        let places: Vec<&str> = a.slots.iter().map(|row| row.place.as_ref()).collect();
        assert_eq!(
            places,
            vec!["content.overlay", "dock.right · a.chat", "window.root"]
        );
        let overlay = &a.slots[0];
        assert!(
            overlay.muted && !overlay.shadowed,
            "a muted row is not also shadowed"
        );
        assert_eq!(a.slots[1].mode, "dock");
        assert!(
            a.slots[1].shadowed,
            "dock rows are shadowed while Safe Mode is latched"
        );
        assert_eq!(a.slots[2].mode, "replace");
        assert_eq!(snapshot.plugin("b").unwrap().slots.len(), 1);
        assert_eq!(snapshot.slot_count(), 4, "foreign owners are left out");

        let live = assemble(
            AppReport {
                safe_mode: None,
                plugins: vec![report("a", true)],
            },
            &contributions,
            &panels,
            false,
        );
        let dock = live
            .plugin("a")
            .unwrap()
            .slots
            .iter()
            .find(|row| row.mode == "dock")
            .unwrap();
        assert!(!dock.shadowed, "dock rows stay live outside Safe Mode");
    }

    #[test]
    fn sizes_and_timings_read_like_the_rest_of_ardia() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(48 * 1024 * 1024), "48.0 MB");
        assert_eq!(format_ms(1.234), "1.23 ms");
        assert_eq!(format_ms(42.0), "42.0 ms");
        assert_eq!(format_ms(f64::NAN), "–");
        assert_eq!(mode_name(Composition::Wrap), "wrap");
    }
}
