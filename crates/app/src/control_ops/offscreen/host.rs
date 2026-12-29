use engine::{EngineTabId, EngineWindowId};

pub(crate) fn host_page(
    _: &std::sync::Arc<dyn engine::BrowserEngine>,
    _: EngineWindowId,
    _: EngineTabId,
) {
}
