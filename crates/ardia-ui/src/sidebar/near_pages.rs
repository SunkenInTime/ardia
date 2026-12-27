use ardia_state::windows::WindowKind;
use ardia_state::{BrowserState, ProfileId};

use super::model;
use crate::window::chrome::Chrome;

pub(super) fn paging_index(c: &Chrome) -> Option<usize> {
    if c.window.kind == WindowKind::Incognito {
        return None;
    }
    c.state
        .profile_order
        .iter()
        .position(|id| *id == c.window.profile_id)
}

pub(super) fn neighbour_pages<'a>(
    order: &'a [ProfileId],
    current: &'a ProfileId,
) -> &'a [ProfileId] {
    let Some(index) = order.iter().position(|id| id == current) else {
        return std::slice::from_ref(current);
    };
    &order[index.saturating_sub(1)..order.len().min(index + 2)]
}

pub(super) fn warm_sections(
    state: &BrowserState,
    window: &str,
    order: &[ProfileId],
    current: &ProfileId,
) {
    for profile in neighbour_pages(order, current) {
        model::shared_sections_for(state, window, Some(profile));
    }
}

#[cfg(test)]
mod tests {
    use super::neighbour_pages;
    use ardia_state::ProfileId;

    #[test]
    fn a_swipe_keeps_the_pages_beside_the_current_one() {
        let order: Vec<ProfileId> = ["a", "b", "c", "d"].map(ProfileId::new).to_vec();
        let at = |id: &str| neighbour_pages(&order, &ProfileId::new(id)).to_vec();
        assert_eq!(at("a"), order[0..2].to_vec());
        assert_eq!(at("c"), order[1..4].to_vec());
        assert_eq!(at("d"), order[2..4].to_vec());
        assert_eq!(at("gone"), vec![ProfileId::new("gone")]);
    }
}
