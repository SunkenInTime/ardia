use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use ardia_state::{Action, BrowserState, PageUpdate, TabId};
use ardia_ui::sidebar::drag::{SPLIT_ROW_PREFIX, live_drag};
use ardia_ui::sidebar::list_motion::row_rest;
use ardia_ui::sidebar::scroll_edge;
use ardia_ui::{MockUiHost, UiHost};
use gpui::{Image, ImageFormat};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::seed::{SITES, Site};

const READY: [&str; 3] = ["guide", "map", "vite"];

struct Told {
    host: Arc<MockUiHost>,
    opening: Arc<BrowserState>,
}

thread_local! {
    static PREVIEWS: RefCell<HashMap<&'static str, Arc<Image>>> = RefCell::new(HashMap::new());
    static TOLD: RefCell<Option<Told>> = const { RefCell::new(None) };
}

pub fn asked_for() -> bool {
    web_sys::window()
        .and_then(|window| window.location().search().ok())
        .is_some_and(|query| query.contains("story"))
}

pub fn prepare(host: Arc<MockUiHost>) {
    if asked_for() {
        let opening = host.store().snapshot();
        TOLD.set(Some(Told { host, opening }));
    }
}

#[wasm_bindgen]
pub fn restart_story() {
    TOLD.with_borrow(|told| {
        if let Some(told) = told {
            told.host.store().replace((*told.opening).clone());
        }
    });
}

#[wasm_bindgen]
pub fn name_page(tab: &str, title: &str) {
    TOLD.with_borrow(|told| {
        if let Some(told) = told {
            told.host.dispatch(Action::UpdatePage {
                tab: TabId::new(tab),
                update: PageUpdate {
                    title: Some(title.into()),
                    loading: Some(false),
                    ..Default::default()
                },
            });
        }
    });
}

fn site(state: &BrowserState, tab: &TabId) -> Option<&'static Site> {
    let url = &state.tabs.get(tab)?.url;
    SITES.iter().find(|site| site.url == *url).copied()
}

fn picture(key: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match key {
        "ardia" => ("ardia", include_bytes!("../assets/previews/ardia.jpg")),
        "guide" => ("guide", include_bytes!("../assets/previews/guide.jpg")),
        "map" => ("map", include_bytes!("../assets/previews/map.jpg")),
        "vite" => ("vite", include_bytes!("../assets/previews/vite.jpg")),
        "react" => ("react", include_bytes!("../assets/previews/react.jpg")),
        "wikipedia" => (
            "wikipedia",
            include_bytes!("../assets/previews/wikipedia.jpg"),
        ),
        _ => return None,
    })
}

pub fn preview(state: &BrowserState, tab: &TabId) -> Option<Arc<Image>> {
    let (key, bytes) = picture(site(state, tab)?.key)?;
    PREVIEWS.with_borrow_mut(|previews| {
        Some(Arc::clone(previews.entry(key).or_insert_with(|| {
            Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes.to_vec()))
        })))
    })
}

pub fn told(state: &BrowserState, zone: bool) -> Option<Value> {
    if !TOLD.with_borrow(Option::is_some) {
        return None;
    }
    let (window, open) = state.windows.iter().next()?;
    let name = window.as_str();
    let active = state.active_tab(name);
    let profile = active.map_or(&open.profile_id, |tab| &tab.profile_id);
    let top = |id: &TabId| row_rest(name, id).map(|(top, _, _)| top.round());
    let tabs: Vec<_> = open
        .tab_ids
        .iter()
        .filter_map(|id| Some((id, state.tabs.get(id)?)))
        .filter(|(_, tab)| tab.profile_id == *profile)
        .map(|(id, tab)| {
            json!({
                "id": id.as_str(),
                "key": site(state, id).map(|site| site.key),
                "blank": tab.shows_new_tab(),
                "top": top(id),
                "tile": tab.pin.is_some(),
                "folder": state.group_of(id.as_str()).map(|group| group.id.as_str()),
                "split": state.split_of(id.as_str()).map(|split| split.id.as_str()),
                "active": active.is_some_and(|active| active.id == *id),
            })
        })
        .collect();
    let splits: Vec<_> = state
        .splits
        .iter()
        .filter(|(_, split)| {
            split
                .tab_ids()
                .first()
                .and_then(|id| state.tabs.get(id))
                .is_some_and(|tab| tab.profile_id == *profile)
        })
        .map(|(id, split)| {
            let row = TabId::new(format!("{SPLIT_ROW_PREFIX}{}", id.as_str()));
            json!({
                "id": id.as_str(),
                "top": top(&row),
                "tabs": split.tab_ids().iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();
    let folders: Vec<_> = state
        .groups
        .iter()
        .filter(|(_, group)| group.profile_id == *profile)
        .map(|(id, group)| {
            let row = TabId::new(format!("~group:{}", id.as_str()));
            json!({
                "id": id.as_str(),
                "name": group.name,
                "top": top(&row),
                "open": !group.collapsed,
                "tabs": group.tab_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();
    let ready: Vec<_> = state
        .tabs
        .keys()
        .filter_map(|tab| {
            let site = site(state, tab)?;
            READY.contains(&site.key).then(|| {
                json!({ "id": tab.as_str(), "key": site.key, "title": site.title, "url": site.url })
            })
        })
        .collect();
    let names: Vec<_> = state
        .profile_order
        .iter()
        .filter_map(|id| Some(state.profiles.get(id)?.name.as_str()))
        .collect();
    let dragged = live_drag(name).map(|tab| {
        let split = tab.as_str().strip_prefix(SPLIT_ROW_PREFIX);
        json!({ "tab": tab.as_str(), "split": split, "zone": zone })
    });
    let list = scroll_edge::handle(&format!("{name}:{}", profile.as_str())).bounds();
    let chrome = &open.chrome;
    Some(json!({
        "profiles": names,
        "profile": state.profile_order.iter().position(|id| id == profile),
        "page": match active {
            None => "none",
            Some(tab) if tab.shows_new_tab() => "new",
            Some(tab) if tab.url.starts_with("http") => "site",
            Some(_) => "other",
        },
        "sidebar": state.sidebar_shown(name),
        "list": [f32::from(list.top()).round(), f32::from(list.bottom()).round()],
        "busy": chrome.popover.is_some() || chrome.command_bar.open || chrome.peek.is_some(),
        "tabs": tabs,
        "splits": splits,
        "folders": folders,
        "drag": dragged,
        "ready": ready,
    }))
}
