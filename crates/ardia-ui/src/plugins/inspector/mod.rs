pub mod model;
mod shortcuts;
pub mod view;

#[cfg(test)]
mod tests;

pub use model::{
    AccessAuditRow, AccessCountRow, AppReport, ExtensionRow, InspectorAction, InspectorSnapshot,
    InspectorSource, PluginReport, PluginSection, ProcessRow, SlotRow, Stream, TailLine,
    ViewTimingRow, assemble, install_source, snapshot,
};
pub use view::PluginInspectorView;

pub const TITLE: &str = "Plugin Inspector";
pub const SIZE: [f32; 2] = [760.0, 640.0];
pub const MIN_SIZE: [f32; 2] = [480.0, 360.0];
pub const COMMAND: &str = "pluginInspector";
