use ardia_engine::{PageHole, Rect};
use ardia_state::TabId;
use ardia_ui::UiHost;
use ardia_ui::content::web_slot::{DEMO_CARD, DEMO_DROP, DEMO_VIEWPORTS};
use serde_json::json;
use wasm_bindgen::prelude::*;

use crate::seed::SITES;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = window, js_name = ardiaMountPages)]
    fn mount_pages(layout: &str);
}

pub fn mount(host: &dyn UiHost, frames: &[(TabId, Rect)], holes: &[(TabId, PageHole)], scale: f32) {
    let state = host.store().snapshot();
    let told = crate::story::told(&state, DEMO_DROP.get().is_some());
    let viewports = DEMO_VIEWPORTS.with_borrow(Clone::clone);
    let pages = frames
        .iter()
        .filter_map(|(id, frame)| {
            let tab = state.tabs.get(id)?;
            let site = SITES.iter().find(|site| site.url == tab.url);
            let (key, title) = match site {
                Some(site) => (site.key, site.title),
                None if told.is_some() && tab.url.starts_with("http") => ("web", tab.url.as_str()),
                None => return None,
            };
            let masks: Vec<_> = holes
                .iter()
                .filter(|(t, _)| t == id)
                .map(|(_, hole)| {
                    json!({
                        "x": hole.frame.x,
                        "y": hole.frame.y,
                        "width": hole.frame.width,
                        "height": hole.frame.height,
                        "radius": hole.radius,
                    })
                })
                .collect();
            Some(json!({
                "id": id.as_str(),
                "key": key,
                "title": title,
                "url": tab.url,
                "frame": frame,
                "viewport": viewports.get(id).map(|[x, y, width, height]| json!({
                    "x": x * scale,
                    "y": y * scale,
                    "width": width * scale,
                    "height": height * scale,
                })),
                "masks": masks,
            }))
        })
        .collect::<Vec<_>>();
    let open: Vec<_> = state.tabs.keys().map(|id| id.as_str()).collect();
    let sidebar_shown = state
        .windows
        .keys()
        .any(|id| state.sidebar_shown(id.as_str()));
    let sidebar = if sidebar_shown {
        state.sidebar_width(None)
    } else {
        0.0
    };
    let drop = DEMO_DROP.get().map(|(area, opacity)| {
        json!({
            "x": f32::from(area.origin.x),
            "y": f32::from(area.origin.y),
            "width": f32::from(area.size.width),
            "height": f32::from(area.size.height),
            "opacity": opacity,
        })
    });
    let card = DEMO_CARD.get().map(|area| {
        json!({
            "x": f32::from(area.origin.x),
            "y": f32::from(area.origin.y),
            "width": f32::from(area.size.width),
            "height": f32::from(area.size.height),
        })
    });
    let layout = json!({
        "scale": scale,
        "pages": pages,
        "open": open,
        "sidebar": sidebar,
        "drop": drop,
        "card": card,
        "story": told,
    });
    mount_pages(&layout.to_string());
}
