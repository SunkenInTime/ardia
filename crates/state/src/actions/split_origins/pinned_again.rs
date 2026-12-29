use super::*;
use crate::actions::pin_homes::same_address;

impl Tx<'_> {
    pub(super) fn restore_or_keep_open(
        &mut self,
        window: &WindowId,
        entries: &[(TabId, PaneOrigin)],
    ) {
        let staying: Vec<bool> = entries
            .iter()
            .map(|(tab_id, origin)| self.would_change_its_pin(tab_id, origin))
            .collect();
        for ((tab_id, origin), stays_open) in entries.iter().zip(staying) {
            self.restore_origin_or_keep_open(window, tab_id, origin, stays_open);
        }
    }

    fn restore_origin_or_keep_open(
        &mut self,
        window: &WindowId,
        tab_id: &TabId,
        origin: &PaneOrigin,
        stays_open: bool,
    ) {
        let Some(pane) = self.s.tabs.get(tab_id).cloned() else {
            return;
        };
        let pinned_again = self.leads_to_pins(&pane, origin) && self.is_pinned_again(&pane, origin);
        if stays_open || pinned_again {
            self.keep_as_regular_tab(&pane);
        } else {
            self.restore_single_origin(window, tab_id, origin);
        }
    }

    fn keep_as_regular_tab(&mut self, pane: &Tab) {
        if groups::in_pinned_group(&self.s.groups, pane.id.as_str()) {
            let left = groups::leave_groups(&self.s.groups, &HashSet::from([pane.id.clone()]));
            self.set_groups(left);
        }
        if let Some(t) = self.tab_mut(&pane.id) {
            t.pin = None;
            t.pinned_url = None;
            t.pinned_favicon = None;
        }
    }

    fn leads_to_pins(&self, pane: &Tab, origin: &PaneOrigin) -> bool {
        let mut inner_first = origin.groups.iter().rev();
        let still_there = inner_first.find_map(|g| {
            let group = self.s.groups.get(&g.id)?;
            let beside = group.window_id == pane.window_id && group.profile_id == pane.profile_id;
            beside.then_some(group.pinned)
        });
        let outer = origin.groups.first().map(|g| g.pinned);
        still_there.or(outer).unwrap_or(origin.pin.is_some())
    }

    fn is_pinned_again(&self, pane: &Tab, origin: &PaneOrigin) -> bool {
        let key = origin.pin_key.as_deref().unwrap_or(pane.id.as_str());
        let pins = self.s.tabs.values().filter(|t| {
            t.id != pane.id
                && t.pin_key() == key
                && t.profile_id == pane.profile_id
                && self.s.in_pinned_container(t.id.as_str())
        });
        let (mut in_window, mut on_another_page) = (false, false);
        for pin in pins {
            in_window |= pin.window_id == pane.window_id;
            on_another_page |= !same_address(&pin.url, &pane.url);
        }
        in_window && on_another_page
    }

    fn would_change_its_pin(&self, tab_id: &TabId, origin: &PaneOrigin) -> bool {
        let Some(pane) = self.s.tabs.get(tab_id) else {
            return false;
        };
        let key = origin.pin_key.as_deref().unwrap_or(tab_id.as_str());
        let mut in_window = self.s.tabs.values().filter(|t| {
            t.id != pane.id
                && t.pin_key() == key
                && t.profile_id == pane.profile_id
                && t.window_id == pane.window_id
                && self.s.in_pinned_container(t.id.as_str())
                && !t.pin.as_ref().is_some_and(TabPin::is_tile)
        });
        self.leads_to_pins(pane, origin)
            && in_window.any(|pin| !self.is_as_remembered(pin, pane, origin))
    }

    fn is_as_remembered(&self, pin: &Tab, pane: &Tab, origin: &PaneOrigin) -> bool {
        let looks = |t: &Tab| {
            let name = (t.custom_title.clone(), t.custom_icon.clone());
            let choices = (t.reopen_at_pinned_url, t.container_id.clone());
            (name, t.tile_letters.clone(), choices)
        };
        let place = |o: &PaneOrigin| {
            let next = o.after.clone();
            let next = next.filter(|t| self.s.in_pinned_container(t.as_str()));
            let folders: Vec<GroupId> = o.groups.iter().map(|g| g.id.clone()).collect();
            (folders, o.before.clone(), next)
        };
        let now = self.pane_origin_snapshot(&pin.id);
        now.is_some_and(|now| {
            now.pinned_url == origin.pinned_url
                && place(&now) == place(origin)
                && looks(pin) == looks(pane)
        })
    }
}
