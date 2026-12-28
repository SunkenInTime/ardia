use std::collections::HashMap;

use ardia_engine::{EngineError, EngineWindowId};
use ardia_state::windows::BrowserWindow;
use ardia_state::{BrowserState, WindowId};

use crate::coordinator::AppCoordinator;

pub(crate) type OfferedPages = HashMap<WindowId, (EngineWindowId, Option<(String, String)>)>;

fn web_address_without_credentials(url: &str) -> Option<String> {
    let mut address = url::Url::parse(url).ok()?;
    if !matches!(address.scheme(), "http" | "https") {
        return None;
    }
    address.set_username("").ok()?;
    address.set_password(None).ok()?;
    Some(address.into())
}

impl AppCoordinator {
    fn page_to_offer(
        &self,
        state: &BrowserState,
        window: &BrowserWindow,
    ) -> Option<(String, String)> {
        let tab = state.shown_page(window.id.as_str())?;
        if window.profile_id.is_incognito() || tab.profile_id.is_incognito() {
            return None;
        }
        if tab.is_pinned()
            && !self.is_webkit_page(&tab.id)
            && self
                .engine_tab(&tab.id)
                .is_none_or(|page| self.on_initial_blank_document(page))
        {
            return None;
        }
        let address = web_address_without_credentials(&tab.url)?;
        Some((address, crate::scripting::tab_title(state, tab.id.as_str())))
    }

    pub(crate) fn offer_pages_to_other_devices(&self) {
        let Some(engine) = self.engine() else {
            return;
        };
        let state = self.shown_state();
        self.bridge
            .lock()
            .offered_pages
            .retain(|id, _| state.window(id.as_str()).is_some());
        for window in state
            .window_order
            .iter()
            .filter_map(|id| state.window(id.as_str()))
        {
            let Some(engine_window) = self.engine_window(&window.id) else {
                self.bridge.lock().offered_pages.remove(&window.id);
                continue;
            };
            let offer = (engine_window, self.page_to_offer(&state, window));
            if self.bridge.lock().offered_pages.get(&window.id) == Some(&offer) {
                continue;
            }
            let page = offer
                .1
                .as_ref()
                .map(|(url, title)| (url.as_str(), title.as_str()));
            match engine.offer_page(engine_window, page) {
                Ok(()) | Err(EngineError::Unsupported(_)) => {
                    self.bridge
                        .lock()
                        .offered_pages
                        .insert(window.id.clone(), offer);
                }
                Err(problem) => {
                    self.bridge.lock().offered_pages.remove(&window.id);
                    log::debug!("{} couldn't offer its page: {problem}", window.id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ardia_engine::mock::MockCall;
    use ardia_state::model::TabPin;
    use ardia_state::{Action, ProfileId};

    use super::*;
    use crate::tab_lifecycle::tests::World;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Display {
        PageA,
        PageB,
        Renamed,
        Peek,
        PrivateWindow,
        PrivateTab,
        Internal,
        RestoringPin,
        BlankPin,
        LoadedPin,
        Closed,
    }

    impl Display {
        fn state(self, world: &World, base: &BrowserState) -> BrowserState {
            use Display::*;

            let window = &base.window_order[0];
            let tab = &world.front;
            let mut state = base.clone();
            let listed = Arc::make_mut(Arc::make_mut(&mut state.tabs).get_mut(tab).unwrap());
            listed.url = "https://a.example/".into();
            listed.title = "A".into();
            let private = ProfileId::incognito(window, &listed.profile_id);
            match self {
                PageA => {}
                PageB => listed.url = "https://b.example/".into(),
                Renamed => listed.title = "New".into(),
                Peek => {
                    state
                        .apply(
                            Action::OpenPeek {
                                window: window.clone(),
                                url: "https://peek.example/".into(),
                                source: Some(tab.clone()),
                            },
                            1,
                            world.app.store().ids(),
                        )
                        .unwrap();
                }
                PrivateWindow => {
                    let windows = Arc::make_mut(&mut state.windows);
                    let win = Arc::make_mut(windows.get_mut(window).unwrap());
                    win.profile_id = private.clone();
                    win.active_tab_ids.insert(private, tab.clone());
                }
                PrivateTab => listed.profile_id = private,
                Internal => listed.url = "ardia://settings".into(),
                RestoringPin | BlankPin | LoadedPin => listed.pin = Some(TabPin::TILE),
                Closed => {
                    Arc::make_mut(&mut state.windows).shift_remove(window);
                    Arc::make_mut(&mut state.window_order).clear();
                }
            }
            state
        }
    }

    #[test]
    fn all_handoff_cache_transitions() {
        use Display::*;

        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(0);
        let (app, engine, tab) = (&world.app, &world.engine, &world.front);
        let base = app.store().snapshot();
        let window = &base.window_order[0];
        let native = app.engine_window(window).unwrap();
        let replacement = EngineWindowId::from_raw(999).unwrap();
        let page = world.engine_tab(tab);
        let a = Some(("https://a.example/".to_owned(), "A".to_owned()));
        let b = Some(("https://b.example/".to_owned(), "A".to_owned()));
        let renamed = Some(("https://a.example/".to_owned(), "New".to_owned()));
        let peek = Some(("https://peek.example/".to_owned(), String::new()));
        let mut caches = vec![None];
        for id in [native, replacement] {
            for offer in [None, a.clone(), b.clone(), renamed.clone(), peek.clone()] {
                caches.push(Some((id, offer)));
            }
        }

        for (display, expected) in [
            (PageA, a.clone()),
            (PageB, b),
            (Renamed, renamed),
            (Peek, peek),
            (PrivateWindow, None),
            (PrivateTab, None),
            (Internal, None),
            (RestoringPin, None),
            (BlankPin, None),
            (LoadedPin, a),
            (Closed, None),
        ] {
            let state = display.state(&world, &base);
            app.store().replace(state);
            engine.set_awaiting_first_document(page, display == BlankPin);
            let restore = (display == RestoringPin).then(|| {
                app.bridge.lock().tabs.remove_left(tab);
                app.begin_restore(tab)
            });
            for binding in [Some(native), Some(replacement), None] {
                app.bridge.lock().windows.remove_left(window);
                if let Some(id) = binding {
                    app.bridge.lock().windows.insert(window.clone(), id);
                }
                let target = binding
                    .filter(|_| display != Closed)
                    .map(|id| (id, expected.clone()));
                for before in &caches {
                    for error in [
                        None,
                        Some(EngineError::Unsupported("Handoff")),
                        Some(EngineError::failed("offer refused")),
                    ] {
                        let case = format!("{display:?}, {binding:?}, {before:?}, {error:?}");
                        let mut cache = OfferedPages::new();
                        if let Some(entry) = before {
                            cache.insert(window.clone(), entry.clone());
                        }
                        app.bridge.lock().offered_pages = cache;
                        engine.set_page_offer_error(error.clone());
                        engine.take_calls();
                        app.offer_pages_to_other_devices();

                        let send = target.as_ref().filter(|_| before != &target);
                        let calls: Vec<_> = send
                            .map(|(id, offer)| MockCall::OfferPage(*id, offer.clone()))
                            .into_iter()
                            .collect();
                        assert_eq!(engine.take_calls(), calls, "{case}");
                        let failed =
                            send.is_some() && matches!(error, Some(EngineError::Failed(_)));
                        let after = if failed { None } else { target.as_ref() };
                        assert_eq!(app.bridge.lock().offered_pages.get(window), after, "{case}");
                    }
                }
            }
            if let Some(generation) = restore {
                assert!(app.end_restore(tab, generation));
                app.bridge.lock().tabs.insert(tab.clone(), page);
            }
        }
    }
}
