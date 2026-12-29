use super::*;

pub(super) fn before(
    prev: &BrowserState,
    authored: &BrowserState,
    member: &Member,
) -> Option<Section> {
    let profile = &member.profile;
    let mut showed = prev
        .windows
        .values()
        .filter(|w| w.kind == WindowKind::Main && profiles_of(prev, w).contains(profile))
        .peekable();
    if showed.peek().is_none() {
        let aside = prev.persisted.parked_pins.contains_key(profile);
        return aside.then(|| parked_section(prev, profile));
    }
    let aside = parked_section(authored, profile);
    let is_kept = |item: &Item| {
        let mut kept = aside.items.iter();
        kept.any(|k| k.tab.pin_key() == item.tab.pin_key())
    };
    let closed = showed.all(|w| {
        let had = top_app_items(&section_of(prev, w, profile));
        !authored.windows.contains_key(&w.id) && had.iter().all(is_kept)
    });
    (closed && member.window.is_none()).then_some(aside)
}
