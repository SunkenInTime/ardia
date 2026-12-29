use super::swipe_overlay::{PageSwipe, SwipeCommit, SwipeEffects, SwipePhase};

pub(crate) fn finished_by_engine(swipe: &PageSwipe) -> Option<SwipeEffects> {
    (swipe.phase == SwipePhase::Done).then(|| SwipeEffects {
        commit: Some((swipe.tab.clone(), SwipeCommit::Step(swipe.direction))),
        ..SwipeEffects::default()
    })
}
