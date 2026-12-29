use super::{
    COMMAND, Sheet, TitleLine, button, close_sheet, cmd, collection_card, glyph_button, header,
    name_fields, open_sheet, row, search_engine, site_icon, sub,
};
use crate::look::Palette;
use crate::primitives::icons::{Icon, icon};
use crate::primitives::list::group;
use crate::primitives::tokens::space;
use crate::scale::px;
use crate::settings::{SettingsWindowView, panes};
use ardia_state::ProfileId;
use gpui::{AnyElement, Window, div, prelude::*};
use serde_json::Value;

pub(super) fn brand_swatch(hex: &str, size: f32, p: &Palette) -> Option<AnyElement> {
    let color = ardia_theme::RgbaColor::parse_hex_rgb(hex)?;
    Some(
        div()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .bg(crate::primitives::theme_bridge::hsla(color))
            .border_1()
            .border_color(p.control_border)
            .into_any_element(),
    )
}

pub(super) fn site_search_page(view: &SettingsWindowView) -> AnyElement {
    let p = view.look.p;
    let default_profile = panes::default_profile(view);
    let sites = &view.state.settings.custom_site_searches;
    collection_card(
        &p,
        if sites.is_empty() {
            "No custom site searches"
        } else {
            "Site search"
        },
        Some(
            "Type a site address or shortcut and press Tab to search directly, while keeping your default search engine.",
        ),
        button(view, "site-search-add", "Add…", sub("siteSearch:new")).icon(Icon::Plus),
        sites
            .iter()
            .map(|site| site_search_row(view, &default_profile, site)),
    )
}

fn site_search_row(
    view: &SettingsWindowView,
    profile: &ProfileId,
    site: &ardia_state::omnibox::CustomSiteSearch,
) -> AnyElement {
    let p = view.look.p;
    let mut line = row(format!("site-search:{}", site.id), &p)
        .icon(site_icon(
            view,
            profile,
            &format!("https://{}", site.host()),
            16.,
        ))
        .title_line(site.name.clone())
        .description(format!("{} · {}", site.keyword, site.url));
    if let Some(swatch) = site
        .brand_color
        .as_deref()
        .and_then(|hex| brand_swatch(hex, 12., &p))
    {
        line = line.child(swatch);
    }
    line.child(
        glyph_button(
            view,
            format!("site-search-edit:{}", site.id),
            Icon::Pencil,
            "Edit",
            cmd(format!("{COMMAND}siteSearch:edit:{}", site.id)),
        )
        .label(crate::i18n::tf("Edit {name}", &[("name", &site.name)])),
    )
    .into_any_element()
}

pub(super) fn other_engines_page(view: &SettingsWindowView) -> AnyElement {
    let p = view.look.p;
    let settings = &view.state.settings;
    let profile = search_engine::search_profile(view);
    let engines = ardia_state::omnibox::engines::all_engines(
        &settings.custom_search_engines,
        &view.state.extension_search_engines(&profile),
        "",
    );
    let controlling = view.state.controlling_search_extension(&profile);
    let selected = view.state.default_search_engine(&profile).id;
    let locked = controlling.is_some();
    let custom: Vec<_> = engines.iter().filter(|e| e.custom).collect();
    let from_extensions: Vec<_> = engines.iter().filter(|e| e.extension.is_some()).collect();
    let mut out = vec![collection_card(
        &p,
        if custom.is_empty() {
            "No custom search engines"
        } else {
            "Other search engines"
        },
        Some("Additional search engines you can set as default or search with a shortcut."),
        button(view, "engine-add", "Add…", sub("engine:new")).icon(Icon::Plus),
        custom
            .iter()
            .map(|engine| engine_row(view, engine, &selected, locked, engine.id != "custom")),
    )];
    if !from_extensions.is_empty() {
        out.push(header(&p, "From extensions", None, None));
        out.push(
            group(
                &p,
                from_extensions
                    .iter()
                    .map(|engine| engine_row(view, engine, &selected, locked, false)),
            )
            .into_any_element(),
        );
    }
    div().children(out).into_any_element()
}

pub fn engine_description(engine: &ardia_state::omnibox::engines::SearchEngine) -> String {
    match &engine.extension {
        Some((_, name)) => format!(
            "{}Added by {}",
            if engine.keyword.is_empty() {
                String::new()
            } else {
                format!("{} · ", engine.keyword)
            },
            if name.is_empty() {
                "an extension"
            } else {
                name
            }
        ),
        None if engine.custom => format!("{} · {}", engine.keyword, engine.url),
        None => engine.keyword.clone(),
    }
}

fn engine_row(
    view: &SettingsWindowView,
    engine: &ardia_state::omnibox::engines::SearchEngine,
    selected: &str,
    locked: bool,
    editable: bool,
) -> AnyElement {
    let p = view.look.p;
    let default_profile = panes::default_profile(view);
    let mut line = row(format!("engine:{}", engine.id), &p)
        .icon(site_icon(
            view,
            &default_profile,
            &format!("https://{}", engine.host()),
            16.,
        ))
        .title_line(engine.name.clone())
        .description(engine_description(engine));
    if let Some(swatch) = engine
        .brand_color
        .as_deref()
        .and_then(|hex| brand_swatch(hex, 12., &p))
    {
        line = line.child(swatch);
    }
    if editable {
        line = line.child(
            glyph_button(
                view,
                format!("engine-edit:{}", engine.id),
                Icon::Pencil,
                "Edit",
                cmd(format!("{COMMAND}engine:edit:{}", engine.id)),
            )
            .label(crate::i18n::tf("Edit {name}", &[("name", &engine.name)])),
        );
    }
    let trailing = if engine.id == selected {
        div()
            .min_w(px(92.))
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(space::XS))
            .child(icon(Icon::Check, 11., p.form_accent))
            .child(
                div()
                    .text_size(px(crate::primitives::tokens::type_size::small()))
                    .text_color(p.text_secondary)
                    .child(crate::i18n::t("Default")),
            )
            .into_any_element()
    } else {
        div()
            .min_w(px(92.))
            .child(
                button(
                    view,
                    format!("engine-default:{}", engine.id),
                    "Make Default",
                    panes::set("searchEngine", engine.id.clone()),
                )
                .disabled(locked),
            )
            .into_any_element()
    };
    line.child(trailing).into_any_element()
}

pub fn new_engine_id(now_ms: u64, counter: u64) -> String {
    format!("engine-{}-{}", radix36(now_ms), radix36(counter))
}

pub fn new_site_search_id(now_ms: u64, counter: u64) -> String {
    format!("site-{}-{}", radix36(now_ms), radix36(counter))
}

fn radix36(mut n: u64) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".to_owned();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

pub fn remove_site_search_patch(
    settings: &ardia_state::settings::Settings,
    id: &str,
) -> ardia_state::settings::SettingsPatch {
    let list: Vec<_> = settings
        .custom_site_searches
        .iter()
        .filter(|s| s.id != id)
        .cloned()
        .collect();
    ardia_state::settings::SettingsPatch::new().set(
        "customSiteSearches",
        serde_json::to_value(&list).unwrap_or(Value::Array(Vec::new())),
    )
}

pub fn remove_engine_patch(
    settings: &ardia_state::settings::Settings,
    id: &str,
) -> ardia_state::settings::SettingsPatch {
    let list: Vec<_> = settings
        .custom_search_engines
        .iter()
        .filter(|e| e.id != id)
        .cloned()
        .collect();
    let mut patch = ardia_state::settings::SettingsPatch::new().set(
        "customSearchEngines",
        serde_json::to_value(&list).unwrap_or(Value::Array(Vec::new())),
    );
    if settings.search_engine == id {
        patch = patch.set(
            "searchEngine",
            ardia_state::settings::Settings::default().search_engine,
        );
    }
    patch
}

pub(super) const SEARCH_FIELD_NAMES: [&str; 4] = [
    "Name",
    "Shortcut",
    "URL with %s in place of the query",
    "Brand color (optional)",
];

pub(super) fn run_engine(
    view: &mut SettingsWindowView,
    rest: &str,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if rest == "new" {
        open_sheet(
            view,
            Sheet::Engine {
                id: None,
                error: None,
            },
            &[
                ("Wikipedia", String::new()),
                ("w", String::new()),
                (
                    "https://en.wikipedia.org/w/index.php?search=%s",
                    String::new(),
                ),
                ("#D97757", String::new()),
            ],
            window,
            cx,
        );
        name_fields(view, SEARCH_FIELD_NAMES, cx);
    } else if let Some(id) = rest.strip_prefix("edit:") {
        let Some(engine) = view
            .state
            .settings
            .custom_search_engines
            .iter()
            .find(|e| e.id == id)
            .cloned()
        else {
            return;
        };
        open_sheet(
            view,
            Sheet::Engine {
                id: Some(engine.id.clone()),
                error: None,
            },
            &[
                ("Wikipedia", engine.name),
                ("w", engine.keyword),
                ("https://en.wikipedia.org/w/index.php?search=%s", engine.url),
                ("#D97757", engine.brand_color.unwrap_or_default()),
            ],
            window,
            cx,
        );
        name_fields(view, SEARCH_FIELD_NAMES, cx);
    } else if rest == "delete"
        && let Some(Sheet::Engine { id: Some(id), .. }) = view.sub.sheet.clone()
    {
        let patch = remove_engine_patch(&view.state.settings, &id);
        view.host
            .dispatch(crate::settings::panes::update_settings(patch));
        close_sheet(view, window, cx);
    }
}

pub(super) fn run_site_search(
    view: &mut SettingsWindowView,
    rest: &str,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if rest == "new" {
        open_sheet(
            view,
            Sheet::SiteSearch {
                id: None,
                error: None,
            },
            &[
                ("Wikipedia", String::new()),
                ("w or wiki", String::new()),
                (
                    "https://en.wikipedia.org/w/index.php?search=%s",
                    String::new(),
                ),
                ("#D97757", String::new()),
            ],
            window,
            cx,
        );
        name_fields(view, SEARCH_FIELD_NAMES, cx);
    } else if let Some(id) = rest.strip_prefix("edit:") {
        let Some(site) = view
            .state
            .settings
            .custom_site_searches
            .iter()
            .find(|s| s.id == id)
            .cloned()
        else {
            return;
        };
        open_sheet(
            view,
            Sheet::SiteSearch {
                id: Some(site.id.clone()),
                error: None,
            },
            &[
                ("Wikipedia", site.name),
                ("w or wiki", site.keyword),
                ("https://en.wikipedia.org/w/index.php?search=%s", site.url),
                ("#D97757", site.brand_color.unwrap_or_default()),
            ],
            window,
            cx,
        );
        name_fields(view, SEARCH_FIELD_NAMES, cx);
    } else if rest == "delete"
        && let Some(Sheet::SiteSearch { id: Some(id), .. }) = view.sub.sheet.clone()
    {
        let patch = remove_site_search_patch(&view.state.settings, &id);
        view.host
            .dispatch(crate::settings::panes::update_settings(patch));
        close_sheet(view, window, cx);
    }
}
