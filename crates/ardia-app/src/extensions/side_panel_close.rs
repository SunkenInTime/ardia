use ardia_state::TabId;

use super::SidePanelEntry;

impl SidePanelEntry {
    pub(super) fn close_on(&mut self, tab: TabId) {
        self.shown_tabs.remove(&tab);
        self.pages_before_reopen.remove(&tab);
        self.closed_tabs.insert(tab);
    }

    pub(super) fn close_requested(
        &mut self,
        extension_id: &str,
        tab: &TabId,
        active: Option<&TabId>,
        shown: Option<&TabId>,
    ) -> bool {
        if self.extension_id != extension_id {
            return false;
        }
        let shuts = active == Some(tab) || shown == Some(tab);
        if !shuts {
            self.close_on(tab.clone());
        }
        shuts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requested_close_never_reaches_past_the_tab_it_names_unless_that_tab_is_on_screen() {
        let tabs = ["a", "b", "c"].map(TabId::new);
        let on_screen = || std::iter::once(None).chain(tabs.iter().map(Some));
        let some_of = |mask: usize| {
            let picked = tabs.iter().enumerate();
            picked
                .filter(move |(at, _)| mask & (1 << at) != 0)
                .map(|(_, tab)| tab.clone())
        };
        let mut states = 0;
        for closed in 0..1 << tabs.len() {
            let open = !closed;
            let before = SidePanelEntry {
                extension_id: "alpha".into(),
                tab: Some(tabs[0].clone()),
                shown_tabs: some_of(open).collect(),
                closed_tabs: some_of(closed).collect(),
                pages_before_reopen: some_of(closed).map(|tab| (tab, Vec::new())).collect(),
                synced_for: Some(tabs[0].clone()),
                opened: 7,
                ..SidePanelEntry::default()
            };
            for tab in &tabs {
                for active in on_screen() {
                    for shown in on_screen() {
                        for extension in ["alpha", "beta"] {
                            states += 1;
                            let at = format!(
                                "{extension} closes {tab}, active {active:?}, shown {shown:?}, closed {closed:03b}"
                            );
                            let mut after = before.clone();
                            let shuts = after.close_requested(extension, tab, active, shown);
                            let named = active == Some(tab) || shown == Some(tab);
                            assert_eq!(shuts, extension == "alpha" && named, "{at}");
                            if shuts || extension == "beta" {
                                assert_eq!(after, before, "{at}");
                                continue;
                            }
                            let mut expected = before.clone();
                            expected.shown_tabs.remove(tab);
                            expected.closed_tabs.insert(tab.clone());
                            expected.pages_before_reopen.remove(tab);
                            assert_eq!(after, expected, "{at}");
                        }
                    }
                }
            }
        }
        assert_eq!(states, 8 * 3 * 4 * 4 * 2);
    }
}
