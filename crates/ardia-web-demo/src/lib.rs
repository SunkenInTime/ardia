mod changes;
mod pages;
mod seed;
mod story;

use std::borrow::Cow;

use ardia_state::model::EffectiveLayout;
use ardia_ui::{OpenWindowTarget, UiHost};
use wasm_bindgen::prelude::*;

fn canvas() -> Option<web_sys::Element> {
    web_sys::window()?
        .document()?
        .query_selector("canvas")
        .ok()?
}

fn ready() {
    let browser = web_sys::window().expect("browser");
    js_sys::Reflect::set(&browser, &"__ardiaDemoReady".into(), &JsValue::TRUE)
        .expect("report first frame");
}

#[wasm_bindgen(start)]
pub fn start() {
    gpui_platform::web_init();
    gpui_platform::single_threaded_web().run(|cx| {
        cx.text_system()
            .add_fonts(vec![
                Cow::Borrowed(include_bytes!(
                    "../../../third_party/gpui/gpui/resources/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
                )),
                Cow::Borrowed(include_bytes!(
                    "../../../third_party/gpui/gpui/resources/fonts/lilex/Lilex-Regular.ttf"
                )),
            ])
            .expect("load browser fonts");
        ardia_ui::bind_global_keybindings(cx);
        let (host, window_id) = seed::host(story::asked_for());
        let id = window_id.clone();
        host.store().on_commit(move |state| {
            let Some(canvas) = canvas() else { return };
            let center = match state.effective_layout(id.as_str()) {
                EffectiveLayout::ArcSidebar => ardia_theme::layout::lights::ARC_CENTER,
                EffectiveLayout::TopStrip => ardia_theme::layout::lights::TOP_STRIP_CENTER,
                EffectiveLayout::Sidebar => ardia_theme::layout::lights::center(
                    state.page_frame_inset_in(id.as_str(), false),
                    state.settings.compact_toolbar,
                ),
            };
            let point = ardia_ui::primitives::theme_bridge::traffic_light_origin(center);
            let origin = format!("{} {}", f32::from(point.x), f32::from(point.y));
            if canvas.get_attribute("data-traffic-light-origin").as_ref() != Some(&origin) {
                let _ = canvas.set_attribute("data-traffic-light-origin", &origin);
            }
        });
        host.enable_viewless_page_slots();
        changes::prepare(host.clone(), window_id.clone());
        story::prepare(host.clone());
        ardia_ui::mock::DEMO_PREVIEWS.set(story::preview).expect("register page previews");
        ardia_ui::content::web_slot::DEMO_SLOTS.set(pages::mount).expect("register browser page slots");
        let window = ardia_ui::open_browser_window(
            host,
            OpenWindowTarget {
                window_id,
                ..Default::default()
            },
            cx,
        )
        .expect("open the Ardia demo");
        window.update(cx, |_, window, _| {
            window.on_next_frame(|_, _| ready());
        }).expect("schedule the first frame");
    });
}
