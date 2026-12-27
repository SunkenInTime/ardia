use super::*;
use crate::omnibox::url::same_page;

pub(super) fn top_app(
    prev: &BrowserState,
    sections: &[Section],
    members: &[Member],
    previous: &[Option<Section>],
) -> Option<(usize, Vec<Item>, Vec<Item>)> {
    let had = |item: &&Item| {
        members
            .iter()
            .any(|m| had_top_app(prev, &m.profile, &item.tab))
    };
    let mut newcomers = members
        .iter()
        .enumerate()
        .filter(|(i, _)| previous[*i].is_none());
    newcomers.find_map(|(i, member)| {
        member.window.as_ref()?;
        let after = top_app_items(&sections[i]);
        let known: Vec<Item> = after.iter().filter(had).cloned().collect();
        (known.len() < after.len()).then_some((i, known, after))
    })
}

fn had_top_app(prev: &BrowserState, profile: &ProfileId, tile: &Tab) -> bool {
    let aside = parked_section(prev, profile);
    let aside = aside.items.iter().map(|item| &item.tab);
    let shown = prev.tabs.values().filter(|t| t.profile_id == *profile);
    let shown = shown.filter(|t| crate::pin_share::is_top_app(t));
    let same =
        |t: &Arc<Tab>| t.pin_key() == tile.pin_key() || same_page(t.pin_home(), tile.pin_home());
    shown.chain(aside).any(same)
}
