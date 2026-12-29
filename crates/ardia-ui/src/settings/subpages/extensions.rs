use super::{
    COMMAND, DETAILS_ICON, MenuItem, OPEN, TitleLine, button, cmd, glyph_button, header,
    menu_popup, row, sub, tagged, toggle_control, value,
};
use crate::msg::Msg;
use crate::primitives::controls::ButtonKind;
use crate::primitives::icons::{Icon, icon};
use crate::primitives::list::group;
use crate::primitives::tokens::space;
use crate::primitives::tokens::typography::TextRole;
use crate::primitives::virtual_list::virtual_list;
use crate::scale::px;
use crate::settings::data::{InstalledExtension, SettingsQuery};
use crate::settings::memo::{DESCRIBED_ROW_ESTIMATE, Listed, ROW_ESTIMATE, divided};
use crate::settings::{SettingsWindowView, data, panes};
use ardia_state::ProfileId;
use gpui::{AnyElement, SharedString, div, prelude::*};

fn extension_icon(ext: &InstalledExtension, side: f32) -> AnyElement {
    extension_image(ext, decoded_icon(ext), side)
}

fn decoded_icon(ext: &InstalledExtension) -> Option<std::sync::Arc<gpui::RenderImage>> {
    ext.icon
        .starts_with("data:")
        .then(|| crate::primitives::favicon::cached_data_uri(&ext.icon))
        .flatten()
}

fn extension_image(
    ext: &InstalledExtension,
    image: Option<std::sync::Arc<gpui::RenderImage>>,
    side: f32,
) -> AnyElement {
    let frame = div().flex_none().size(px(side));
    match image {
        Some(image) => frame
            .child(gpui::img(image).size(px(side)).opacity(if ext.enabled {
                1.
            } else {
                ardia_theme::tokens::opacity::HALF
            }))
            .into_any_element(),
        None => frame
            .flex()
            .items_center()
            .justify_center()
            .child(icon(
                Icon::PuzzleExtension,
                side * 0.6,
                crate::primitives::theme_bridge::hsla(ardia_theme::tokens::NEUTRAL_GREY),
            ))
            .into_any_element(),
    }
}

pub fn extensions_of(
    view: &SettingsWindowView,
    profile: &ProfileId,
) -> Option<Vec<InstalledExtension>> {
    value(view, SettingsQuery::Extensions(profile.clone())).map(|v| data::extensions_of(&v))
}

pub(crate) struct ExtensionRow {
    ext: InstalledExtension,
    subtitle: String,
    description: String,
}

pub(crate) fn installed_extensions(
    view: &SettingsWindowView,
    profile: &ProfileId,
) -> std::rc::Rc<Option<Listed<ExtensionRow>>> {
    view.sub.memo.extensions.get(
        view.host.as_ref(),
        SettingsQuery::Extensions(profile.clone()),
        |value| {
            value.as_ref().map(|v| {
                let rows = data::extensions_of(v)
                    .into_iter()
                    .map(|ext| ExtensionRow {
                        subtitle: ext.list_subtitle(),
                        description: ext.list_description(),
                        ext,
                    })
                    .collect();
                Listed::new(
                    rows,
                    |row| format!("extension:{}", row.ext.id),
                    |row| {
                        if row.description.is_empty() {
                            ROW_ESTIMATE
                        } else {
                            DESCRIBED_ROW_ESTIMATE
                        }
                    },
                )
            })
        },
    )
}

pub fn installed_extensions_list(view: &SettingsWindowView, profile: &ProfileId) -> AnyElement {
    let p = view.look.p;
    let listed = installed_extensions(view, profile);
    let Some(listed) = listed.as_ref() else {
        return div().into_any_element();
    };
    virtual_list(format!("settings:extensions:{profile}"), &view.scroll)
        .notify_owner()
        .items_with(listed.revision, listed.items.len(), |ix| {
            listed.items[ix].clone()
        })
        .render(|ix, _| {
            let ExtensionRow {
                ext,
                subtitle,
                description,
            } = &listed.rows[ix];
            let emit = view.emit.clone();
            let open = format!("{OPEN}extension:{}", ext.id);
            let id = ext.id.clone();
            let title = div()
                .flex()
                .flex_row()
                .min_w_0()
                .overflow_hidden()
                .child(
                    crate::settings::panes::body_text()
                        .whitespace_nowrap()
                        .child(ext.name.clone()),
                )
                .child(
                    crate::settings::panes::body_text()
                        .whitespace_nowrap()
                        .text_color(p.text_tertiary)
                        .child(subtitle.clone()),
                );
            let mut line = row(format!("extension:{}", ext.id), &p)
                .icon(extension_icon(ext, 24.))
                .title_element(title);
            if !description.is_empty() {
                line = line.description(description.clone());
            }
            divided(
                &p,
                true,
                tagged(
                    format!("extension:{}", ext.id),
                    line.child(toggle_control(
                        view,
                        format!("toggle:extension:{}", ext.id),
                        ext.name.clone(),
                        ext.enabled,
                        false,
                        move |on| sub(format_args!("ext:enable:{on}:{id}")),
                    ))
                    .on_click(move |_, window, cx| emit.send(cmd(open.clone()), window, cx)),
                ),
            )
        })
}

pub(super) fn extension_page(
    view: &SettingsWindowView,
    profile: &ProfileId,
    id: &str,
) -> AnyElement {
    let p = view.look.p;
    let listed = installed_extensions(view, profile);
    let Some(ext) = listed
        .as_ref()
        .as_ref()
        .and_then(|list| list.rows.iter().find(|row| row.ext.id == id))
        .map(|row| row.ext.clone())
    else {
        return div().into_any_element();
    };
    let mut permissions: Vec<AnyElement> = if ext.permissions.is_empty() {
        vec![
            row("ext-no-permissions", &p)
                .title("This extension requires no special permissions.")
                .into_any_element(),
        ]
    } else {
        ext.permissions
            .iter()
            .map(|permission| {
                row(format!("ext-permission:{permission}"), &p)
                    .title_line(permission.clone())
                    .into_any_element()
            })
            .collect()
    };
    if ext.site_access.is_some() {
        let choice = ext.site_access_choice();
        let label = data::SITE_ACCESS
            .iter()
            .find(|(v, _)| *v == choice)
            .map_or("", |(_, l)| l);
        let items = data::SITE_ACCESS
            .iter()
            .map(|(v, title)| MenuItem {
                label: SharedString::new_static(title),
                checked: *v == choice,
                command: if *v == "specificSites" {
                    format!("{COMMAND}ext:addSite")
                } else {
                    format!("{COMMAND}ext:access:{v}")
                },
            })
            .collect();
        permissions.push(
            row("ext-site-access", &p)
                .title("Site access")
                .description("Which sites the extension can read and change.")
                .child(menu_popup(
                    view,
                    ("extSiteAccess", "Site access"),
                    label,
                    120.,
                    items,
                ))
                .into_any_element(),
        );
        if choice == "specificSites" {
            for site in &ext.sites {
                let label = data::site_pattern_label(site);
                let remove = crate::i18n::tf("Remove {name}", &[("name", &label)]);
                let mut line = row(format!("ext-site:{site}"), &p).title_line(label);
                if let Some((problem_site, problem)) = &view.sub.site_problem
                    && problem_site == site
                {
                    line = line.description(problem.clone());
                }
                permissions.push(
                    line.child(
                        glyph_button(
                            view,
                            format!("ext-site-remove:{site}"),
                            Icon::Trash,
                            "Remove",
                            sub(format_args!("ext:removeSite:{site}")),
                        )
                        .label(remove),
                    )
                    .into_any_element(),
                );
            }
            permissions.push(
                row("ext-site-add", &p)
                    .child(button(
                        view,
                        "ext-site-add-button",
                        "Add Site…",
                        sub("ext:addSite"),
                    ))
                    .into_any_element(),
            );
        }
    }
    let ext_id = ext.id.clone();
    let mut settings_rows: Vec<AnyElement> = vec![
        row("ext-pin", &p)
            .title("Pin to toolbar")
            .child(toggle_control(
                view,
                "toggle:ext-pin",
                "Pin to toolbar",
                ext.pinned,
                false,
                |on| sub(format_args!("ext:configure:pinned:{on}")),
            ))
            .into_any_element(),
        row("ext-incognito", &p)
            .title("Allow in Incognito")
            .description("Incognito can't stop extensions from recording your browsing.")
            .child(toggle_control(
                view,
                "toggle:ext-incognito",
                "Allow in Incognito",
                ext.incognito,
                false,
                |on| sub(format_args!("ext:configure:incognito:{on}")),
            ))
            .into_any_element(),
    ];
    if ext.user_scripts_available {
        settings_rows.push(
            row("ext-user-scripts", &p)
                .title("Allow User Scripts")
                .description(
                    "Lets it run unreviewed code, like userscripts. Only for code you trust.",
                )
                .child(toggle_control(
                    view,
                    "toggle:ext-user-scripts",
                    "Allow User Scripts",
                    ext.user_scripts,
                    false,
                    |on| sub(format_args!("ext:configure:userScripts:{on}")),
                ))
                .into_any_element(),
        );
    }
    if let Some(url) = &ext.options_url {
        settings_rows.push(
            row("ext-options", &p)
                .title("Extension options")
                .child(tagged(
                    "ext-options-open".into(),
                    button(
                        view,
                        "ext-options-open",
                        "Open",
                        match crate::settings::SettingsDestination::extension_options(&ext.id) {
                            Some(destination) => Msg::SettingsTo(destination),
                            None => panes::open_page_in_profile(profile, url.clone()),
                        },
                    ),
                ))
                .into_any_element(),
        );
    }
    if let Some(url) = &ext.web_store_url {
        settings_rows.push(
            row("ext-store", &p)
                .title("View in Chrome Web Store")
                .child(tagged(
                    "ext-store-open".into(),
                    button(
                        view,
                        "ext-store-open",
                        "Open",
                        panes::open_page_in_profile(profile, url.clone()),
                    ),
                ))
                .into_any_element(),
        );
    }
    if ext.source == ardia_state::extension_rules::ExtensionInstallSource::Unpacked {
        let mut reload = row("ext-reload", &p).title("Unpacked extension");
        if let Some(path) = &ext.path {
            reload = reload.description(path.clone());
        }
        settings_rows.push(
            reload
                .child(button(
                    view,
                    "ext-reload-button",
                    "Reload",
                    sub("ext:reload"),
                ))
                .into_any_element(),
        );
    }
    if !ext.errors.is_empty() {
        settings_rows.push(
            row("ext-errors", &p)
                .title("Errors")
                .description(
                    ext.errors
                        .iter()
                        .take(5)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
                .into_any_element(),
        );
    }
    settings_rows.push(
        row("ext-id", &p)
            .title_element(
                div()
                    .text_size(px(crate::primitives::tokens::type_size::body()))
                    .text_color(p.text_tertiary)
                    .child(format!("ID {}", ext.id)),
            )
            .into_any_element(),
    );
    let header_row = row("ext-head", &p)
        .icon(extension_icon(&ext, DETAILS_ICON))
        .title_element(TextRole::Title.apply(div()).child(ext.name.clone()))
        .description(ext.version_line())
        .child(toggle_control(
            view,
            "toggle:ext-enabled",
            ext.name.clone(),
            ext.enabled,
            false,
            move |on| sub(format_args!("ext:enable:{on}:{ext_id}")),
        ))
        .into_any_element();
    div()
        .child(group(&p, [header_row]))
        .when(!ext.description.is_empty(), |this| {
            this.child(
                TextRole::Body
                    .apply(div())
                    .mt(px(space::XL))
                    .text_color(p.text_secondary)
                    .child(ext.description.clone()),
            )
        })
        .child(header(&p, "Permissions", None, None))
        .child(group(&p, permissions))
        .children(crate::settings::extras::pairing_rows(view, &ext.id))
        .child(header(&p, "Settings", None, None))
        .child(group(&p, settings_rows))
        .child(
            div().mt(px(space::XXL)).flex().child(
                button(view, "ext-remove", "Remove Extension…", sub("ext:remove"))
                    .kind(ButtonKind::Destructive)
                    .disabled(!ext.may_modify),
            ),
        )
        .into_any_element()
}

pub fn extensions_header(view: &SettingsWindowView, title: &'static str) -> AnyElement {
    let more = div()
        .relative()
        .child(crate::settings::panes::menu_trigger(
            view,
            "extensions-more".into(),
            false,
        ))
        .debug_selector(|| "extensions-more".into())
        .child(glyph_button(
            view,
            "extensions-more",
            Icon::Ellipsis,
            "More",
            sub("ext:more"),
        ))
        .into_any_element();
    header(&view.look.p, title, None, Some(more))
}
