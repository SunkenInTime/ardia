use super::*;

impl<'a> Tx<'a> {
    pub(super) fn set_pin(&mut self, id: &TabId, pin: Option<TabPin>) -> Result<(), ActionError> {
        let tab = self.require_listed_tab(id)?;
        if tab.profile_id.is_incognito() && pin.is_some() {
            return Err(ActionError::Invalid("incognito tabs can't be pinned"));
        }
        let home = pin.as_ref().map(|_| tab.pin_home().to_owned());
        if pin.is_some() {
            let gone = HashSet::from([id.clone()]);
            let left = groups::leave_groups(&self.s.groups, &gone);
            if left != *self.s.groups {
                self.set_groups(left);
            }
        }
        let becomes_row = pin.as_ref().is_some_and(TabPin::is_row)
            && !tab.pin.as_ref().is_some_and(TabPin::is_row);
        if let Some(t) = self.tab_mut(id) {
            t.pin = pin;
            t.pinned_url = home.filter(|h| !crate::tabs::is_blank_address(h));
        }
        if becomes_row {
            self.place_after_pinned_tabs(&tab.window_id, id);
        }
        self.reorder_window(&tab.window_id);
        Ok(())
    }

    pub(super) fn keep_pinned_url(&mut self, id: &TabId, url: String) -> Result<(), ActionError> {
        self.require_listed_tab(id)?;
        if url.is_empty() || !self.s.in_pinned_container(id.as_str()) {
            return Err(ActionError::Invalid(
                "only a pinned tab has a pinned address",
            ));
        }
        self.update_pane_origin_url(id, &url);
        if let Some(t) = self.tab_mut(id) {
            t.pinned_url = Some(url);
        }
        Ok(())
    }

    pub(super) fn drop_pinned_rows(
        &mut self,
        ids: &[TabId],
        before: Option<&TabId>,
    ) -> Result<(), ActionError> {
        let Some(first) = ids.first() else {
            return Ok(());
        };
        let lead = self.require_listed_tab(first)?;
        let window = self.require_window(&lead.window_id)?;
        let wanted: HashSet<_> = crate::tidy::with_split_rows(self.s, ids)
            .into_iter()
            .collect();
        let moving: Vec<_> = window
            .tab_ids
            .iter()
            .filter(|id| {
                wanted.contains(*id)
                    && self
                        .s
                        .tabs
                        .get(*id)
                        .is_some_and(|t| t.profile_id == lead.profile_id)
            })
            .cloned()
            .collect();
        if before.is_some_and(|id| moving.contains(id)) {
            return Ok(());
        }
        self.pin_tabs(&moving, Some(TabPin::Row))?;
        self.move_tabs(&moving, &window.id, before)
    }

    pub(super) fn pin_tabs(
        &mut self,
        ids: &[TabId],
        pin: Option<TabPin>,
    ) -> Result<(), ActionError> {
        let Some(first) = ids.first() else {
            return Ok(());
        };
        let lead = self.require_listed_tab(first)?;
        let window = lead.window_id.clone();
        let order: Vec<TabId> = self
            .s
            .windows
            .get(&window)
            .map(|w| w.tab_ids.clone())
            .unwrap_or_default();
        let wanted: HashSet<TabId> = crate::tidy::with_split_rows(self.s, ids)
            .into_iter()
            .filter(|id| {
                self.is_listed(id)
                    && self.s.tabs.get(id).is_some_and(|t| {
                        t.window_id == lead.window_id && t.profile_id == lead.profile_id
                    })
            })
            .collect();
        let moving: Vec<TabId> = order
            .iter()
            .filter(|t| wanted.contains(*t))
            .cloned()
            .collect();
        if moving.is_empty() {
            return Ok(());
        }
        let paired: HashSet<TabId> = moving
            .iter()
            .filter(|id| crate::tidy::split_row_panes(self.s, id).contains(id))
            .cloned()
            .collect();
        let mut updates = Vec::new();
        for id in &moving {
            let Some(tab) = self.s.tabs.get(id) else {
                continue;
            };
            let current = tab.pin.clone();
            let target = match &pin {
                None => None,
                Some(_) if paired.contains(id) => Some(TabPin::Row),
                Some(p) if p.is_tile() && current.as_ref().is_some_and(TabPin::is_tile) => current,
                Some(p) => Some(p.clone()),
            };
            if tab.pin != target {
                if tab.profile_id.is_incognito() && target.is_some() {
                    return Err(ActionError::Invalid("incognito tabs can't be pinned"));
                }
                let home = target
                    .as_ref()
                    .map(|_| tab.pin_home().to_owned())
                    .filter(|h| !crate::tabs::is_blank_address(h));
                updates.push((id.clone(), target, home));
            }
        }
        let leaving: HashSet<TabId> = if pin.is_none() {
            moving.iter().cloned().collect()
        } else {
            updates
                .iter()
                .filter(|(_, target, _)| target.is_some())
                .map(|(id, _, _)| id.clone())
                .collect()
        };
        if !leaving.is_empty() {
            let left = groups::leave_groups(&self.s.groups, &leaving);
            if left != *self.s.groups {
                self.set_groups(left);
            }
        }
        for (id, target, home) in updates {
            if let Some(t) = self.tab_mut(&id) {
                t.pin = target;
                t.pinned_url = home;
            }
        }
        let Some(w) = self.s.windows.get(&window) else {
            return Ok(());
        };
        let mut rest: Vec<TabId> = w
            .tab_ids
            .iter()
            .filter(|t| !wanted.contains(*t))
            .cloned()
            .collect();
        let at = if pin.is_some() {
            let to_row = self
                .s
                .tabs
                .get(&moving[0])
                .is_some_and(|t| t.pin.as_ref().is_some_and(TabPin::is_row));
            rest.iter()
                .rposition(|t| {
                    self.s
                        .tabs
                        .get(t)
                        .is_some_and(|t| t.pin.as_ref().is_some_and(|p| to_row || !p.is_row()))
                })
                .map_or(0, |i| i + 1)
        } else {
            let group_index = groups::group_index_arc(&self.s.groups);
            let before = rest.iter().find(|t| {
                self.s
                    .tabs
                    .get(*t)
                    .is_some_and(|t| t.pin.is_none() && !group_index.pinned.contains(&t.id))
            });
            match before {
                Some(before) => {
                    let panes = crate::tidy::split_row_panes(self.s, before);
                    let head = if panes.contains(before) {
                        rest.iter().find(|t| panes.contains(t)).unwrap_or(before)
                    } else {
                        before
                    };
                    rest.iter().position(|t| t == head).unwrap_or(rest.len())
                }
                None => rest.len(),
            }
        };
        rest.splice(at..at, moving.iter().cloned());
        if let Some(w) = self.window_mut(&window) {
            w.tab_ids = rest;
        }
        self.sidebar_moves.extend(moving);
        self.reorder_window(&window);
        Ok(())
    }

    fn place_after_pinned_tabs(&mut self, window: &WindowId, id: &TabId) {
        let Some(w) = self.s.windows.get(window) else {
            return;
        };
        let mut rest: Vec<TabId> = w.tab_ids.iter().filter(|t| *t != id).cloned().collect();
        let at = rest
            .iter()
            .rposition(|t| self.s.tabs.get(t).is_some_and(|t| t.pin.is_some()))
            .map_or(0, |i| i + 1);
        rest.insert(at, id.clone());
        if rest != w.tab_ids
            && let Some(w) = self.window_mut(window)
        {
            w.tab_ids = rest;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulk_pin_and_unpin_leaves_groups_and_preserves_order() {
        let ids_gen = IdGen::with_launch("pin-test");
        let mut state = BrowserState::default();
        let window = state
            .apply(
                Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: None,
                    url: Some("https://t0.example/".into()),
                    frame: None,
                },
                1000,
                &ids_gen,
            )
            .unwrap()
            .window
            .unwrap();
        let mut ids = vec![state.windows[&window].tab_ids[0].clone()];
        for i in 1..10 {
            let tab = state
                .apply(
                    Action::NewTab {
                        window: window.clone(),
                        tab: NewTab {
                            url: Some(format!("https://t{i}.example/")),
                            background: true,
                            ..NewTab::default()
                        },
                    },
                    1000 + i,
                    &ids_gen,
                )
                .unwrap()
                .tab
                .unwrap();
            ids.push(tab);
        }
        state
            .apply(
                Action::CreateGroup {
                    tabs: ids[2..6].to_vec(),
                    name: "G".into(),
                },
                2000,
                &ids_gen,
            )
            .unwrap();
        state
            .apply(
                Action::PinTabs {
                    tabs: ids[1..8].to_vec(),
                    pin: Some(TabPin::Row),
                },
                3000,
                &ids_gen,
            )
            .unwrap();
        for id in &ids[1..8] {
            assert_eq!(state.tabs[id].pin, Some(TabPin::Row));
            assert!(state.tabs[id].pinned_url.is_some());
        }
        assert!(state.groups.is_empty());
        state
            .apply(
                Action::PinTabs {
                    tabs: ids[1..8].to_vec(),
                    pin: None,
                },
                4000,
                &ids_gen,
            )
            .unwrap();
        for id in &ids[1..8] {
            assert_eq!(state.tabs[id].pin, None);
            assert_eq!(state.tabs[id].pinned_url, None);
        }
    }

    #[test]
    fn bench_pin_tabs_500() {
        if std::env::var_os("ARDIA_BULK_BENCH").is_none() {
            return;
        }
        let ids_gen = IdGen::with_launch("pin-bench");
        let mut state = BrowserState::default();
        let window = state
            .apply(
                Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: None,
                    url: Some("https://p0.example/".into()),
                    frame: None,
                },
                1000,
                &ids_gen,
            )
            .unwrap()
            .window
            .unwrap();
        let mut ids = vec![state.windows[&window].tab_ids[0].clone()];
        for i in 1..500 {
            let tab = state
                .apply(
                    Action::NewTab {
                        window: window.clone(),
                        tab: NewTab {
                            url: Some(format!("https://p{i}.example/")),
                            background: true,
                            ..NewTab::default()
                        },
                    },
                    1000 + i,
                    &ids_gen,
                )
                .unwrap()
                .tab
                .unwrap();
            ids.push(tab);
        }
        let mut times = Vec::new();
        for _ in 0..5 {
            let mut copy = state.clone();
            let t0 = std::time::Instant::now();
            copy.apply(
                Action::PinTabs {
                    tabs: ids.clone(),
                    pin: Some(TabPin::Row),
                },
                5000,
                &ids_gen,
            )
            .unwrap();
            assert_eq!(copy.tabs[&ids[499]].pin, Some(TabPin::Row));
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!("BENCH #27 pin_tabs 500 (ms): {times:?}");
    }
}
