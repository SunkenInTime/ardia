use super::*;

pub(super) fn pairing_overdue(doc: &SyncDoc, app: &ScopeState, clocks: Clocks) -> bool {
    let now = app.waits_now(clocks);
    doc.setup_at.is_some_and(|at| now - at > PAIRING_WAIT_MS)
}

pub(super) fn follow_clock(doc: &mut SyncDoc, app: &mut ScopeState, clocks: Clocks) {
    app.follow_computer_clock(clocks);
    move_setup(doc, app);
    if doc.joining {
        let latest = app.waits_now(clocks);
        doc.setup_at = doc.setup_at.map(|at| at.min(latest));
    }
}

pub(super) fn move_setup(doc: &mut SyncDoc, app: &mut ScopeState) {
    let moved = app.take_clock_moves();
    if doc.joining {
        doc.setup_at = doc.setup_at.map(|at| at.saturating_add(moved));
    }
}
