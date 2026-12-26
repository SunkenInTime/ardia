use std::collections::{HashMap, HashSet};

use ardia_state::GroupId;
use gpui::{Bounds, Pixels};

crate::window::forget::window_state! {
    static SHOWN_BLOCKS: HashMap<(String, GroupId), Bounds<Pixels>>;
    static CLIPPED_BLOCKS: HashSet<(String, GroupId)>;
}

pub(crate) fn take_shown_blocks(window: &str) -> Vec<(GroupId, Bounds<Pixels>)> {
    SHOWN_BLOCKS.with(|shown| {
        let mut out = Vec::new();
        shown.borrow_mut().retain(|(w, group), bounds| {
            let here = w == window;
            if here {
                out.push((group.clone(), *bounds));
            }
            !here
        });
        out
    })
}

pub(crate) fn take_clipped_blocks(window: &str) -> Vec<GroupId> {
    CLIPPED_BLOCKS.with(|clipped| {
        let mut out = Vec::new();
        clipped.borrow_mut().retain(|(w, group)| {
            let here = w == window;
            if here {
                out.push(group.clone());
            }
            !here
        });
        out
    })
}

pub(super) fn record(
    window: &str,
    group: &GroupId,
    shown: Bounds<Pixels>,
    visible: Bounds<Pixels>,
) {
    let key = (window.to_owned(), group.clone());
    if visible.size.height < shown.size.height {
        CLIPPED_BLOCKS.with(|clipped| clipped.borrow_mut().insert(key.clone()));
    }
    SHOWN_BLOCKS.with(|blocks| blocks.borrow_mut().insert(key, visible));
}
