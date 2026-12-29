use super::{
    COMMAND, MenuItem, OPEN, TitleLine, button, cmd, first_header, header, menu_popup, row,
    site_icon, sub, tagged, toggle_control,
};
use crate::primitives::list::group;
use crate::settings::data::SettingsQuery;
use crate::settings::memo::{DESCRIBED_ROW_ESTIMATE, Listed, ROW_ESTIMATE, grouped_list};
use crate::settings::{SettingsWindowView, data, panes};
use ardia_state::ProfileId;
use gpui::{AnyElement, SharedString, div, prelude::*};

pub(super) fn sites_page(view: &SettingsWindowView, profile: &ProfileId) -> AnyElement {
    let p = view.look.p;
    let settings = &view.state.settings;
    let mut out: Vec<AnyElement> = vec![first_header(
        &p,
        "All sites",
        Some(SharedString::new_static(
            "Defaults for every site. These apply in every profile.",
        )),
        None,
    )];
    out.push(
        group(
            &p,
            [
                row("sites-autoplay", &p)
                    .title("Block autoplay on every site")
                    .description(
                        "Sites you allow in Site Controls still autoplay. Chromium tabs only.",
                    )
                    .child(toggle_control(
                        view,
                        "toggle:blockAutoplayEverywhere",
                        "Block autoplay on every site",
                        settings.block_autoplay_everywhere,
                        false,
                        |on| panes::set("blockAutoplayEverywhere", on),
                    ))
                    .into_any_element(),
                row("sites-notifications", &p)
                    .title("Block requests to send notifications")
                    .description(
                        "Sites that ask are blocked. Sites you already allowed keep sending them.",
                    )
                    .child(toggle_control(
                        view,
                        "toggle:blockNotificationRequests",
                        "Block requests to send notifications",
                        settings.block_notification_requests,
                        false,
                        |on| panes::set("blockNotificationRequests", on),
                    ))
                    .into_any_element(),
            ],
        )
        .into_any_element(),
    );
    out.push(header(&p, "Sites", None, None));
    let origins = view.sub.memo.origins.get(
        view.host.as_ref(),
        SettingsQuery::SiteOrigins(profile.clone()),
        |value| {
            value.as_ref().map(|v| {
                Listed::new(
                    data::origins_of(v, "origins"),
                    |origin| format!("site:{origin}"),
                    |_| ROW_ESTIMATE,
                )
            })
        },
    );
    let placeholder = match origins.as_ref() {
        None => Some(
            row("sites-loading", &p)
                .title(" ")
                .description(" ")
                .into_any_element(),
        ),
        Some(list) if list.rows.is_empty() => Some(
            row("sites-none", &p)
                .title("No sites yet")
                .description("Sites appear here after you allow or block something for them.")
                .into_any_element(),
        ),
        Some(_) => None,
    };
    match (placeholder, origins.as_ref()) {
        (Some(placeholder), _) => out.push(group(&p, [placeholder]).into_any_element()),
        (None, Some(list)) => out.push(grouped_list(
            &p,
            format!("settings:sites:{profile}"),
            &view.scroll,
            list,
            |ix| {
                let origin = &list.rows[ix];
                let emit = view.emit.clone();
                let open = format!("{OPEN}site:{origin}");
                tagged(
                    format!("site:{origin}"),
                    row(format!("site:{origin}"), &p)
                        .icon(site_icon(view, profile, origin, 16.))
                        .title_line(data::site_label(origin))
                        .on_click(move |_, window, cx| emit.send(cmd(open.clone()), window, cx)),
                )
            },
        )),
        (None, None) => {}
    }
    let zooms = zoom_levels(view, profile);
    if !zooms.rows.is_empty() {
        out.push(header(&p, "Zoom levels", None, None));
        out.push(grouped_list(
            &p,
            format!("settings:zooms:{profile}"),
            &view.scroll,
            &zooms,
            |ix| {
                let (host, level) = &zooms.rows[ix];
                row(format!("zoom:{host}"), &p)
                    .icon(site_icon(view, profile, &format!("https://{host}"), 16.))
                    .title_line(host.clone())
                    .description(data::percent(*level))
                    .child(button(
                        view,
                        format!("zoom-reset:{host}"),
                        "Reset",
                        sub(format_args!("zoomReset:{host}")),
                    ))
                    .into_any_element()
            },
        ));
    }
    div().children(out).into_any_element()
}

fn zoom_levels(
    view: &SettingsWindowView,
    profile: &ProfileId,
) -> std::rc::Rc<Listed<(String, f64)>> {
    view.sub.memo.zooms.get(
        view.host.as_ref(),
        SettingsQuery::Zooms(profile.clone()),
        |value| {
            Listed::new(
                value.as_ref().map(data::zooms_of).unwrap_or_default(),
                |(host, _)| format!("zoom:{host}"),
                |_| DESCRIBED_ROW_ESTIMATE,
            )
        },
    )
}

pub(super) fn site_page(
    view: &SettingsWindowView,
    profile: &ProfileId,
    origin: &str,
) -> AnyElement {
    let p = view.look.p;
    let host = data::site_label(origin);
    let settings = view.sub.memo.site.get(
        view.host.as_ref(),
        SettingsQuery::Site(profile.clone(), origin.to_owned()),
        |value| value.as_ref().map(data::site_settings_of),
    );
    let shown = settings.as_deref().unwrap_or_default();
    let block_autoplay = view.state.settings.block_autoplay_everywhere;
    let mut rows: Vec<AnyElement> = Vec::new();
    if settings.is_some() && shown.is_empty() {
        rows.push(
            row("site-nothing", &p)
                .title("Nothing to change for this site")
                .into_any_element(),
        );
    }
    for setting in shown {
        let current = if setting.is_default {
            "default"
        } else {
            setting.value.as_str()
        };
        let label = data::SITE_VALUES
            .iter()
            .find(|(v, _)| *v == current)
            .map_or(current, |(_, label)| label);
        let items = crate::site::choices::site_values_for(setting.kind)
            .map(|(v, title)| MenuItem {
                label: SharedString::new_static(title),
                checked: *v == current,
                command: format!("{COMMAND}siteSet:{}:{v}", setting.kind),
            })
            .collect();
        let mut line = row(format!("site-setting:{}", setting.kind), &p).title(setting.label);
        if setting.is_default {
            let effective =
                data::effective_site_value(setting.kind, &setting.value, block_autoplay);
            let shown = data::SITE_VALUES
                .iter()
                .find(|(v, _)| *v == effective)
                .map_or(effective.as_str(), |(_, label)| crate::i18n::tr(label));
            line = line.description(crate::i18n::tf("Default ({value})", &[("value", shown)]));
        }
        rows.push(
            line.child(menu_popup(
                view,
                (&format!("siteSetting:{}", setting.kind), setting.label),
                label.to_owned(),
                100.,
                items,
            ))
            .into_any_element(),
        );
    }
    let zooms = zoom_levels(view, profile);
    let zoom = zooms.rows.iter().find(|(zoom_host, _)| *zoom_host == host);
    let status = view
        .sub
        .site_status
        .as_ref()
        .filter(|(at, _)| at == origin)
        .map(|(_, text)| text.clone());
    let mut this_site: Vec<AnyElement> = Vec::new();
    if let Some((_, level)) = zoom {
        this_site.push(
            row("site-zoom", &p)
                .title_line("Zoom")
                .description(data::percent(*level))
                .child(button(
                    view,
                    "site-zoom-reset",
                    "Reset",
                    sub(format_args!("zoomReset:{host}")),
                ))
                .into_any_element(),
        );
    }
    this_site.push(
        row("site-permissions", &p)
            .title("Permissions")
            .child(button(
                view,
                "site-reset",
                "Reset Permissions",
                sub("siteReset"),
            ))
            .into_any_element(),
    );
    this_site.push(
        row("site-data", &p)
            .title("Site data")
            .when_some(status, |row, text| row.description(text))
            .child(button(
                view,
                "site-clear",
                "Clear Site Data",
                sub("siteClear"),
            ))
            .into_any_element(),
    );
    div()
        .child(first_header(
            &p,
            host,
            None,
            Some(site_icon(view, profile, origin, 20.)),
        ))
        .child(group(&p, rows))
        .child(header(&p, "This site", None, None))
        .child(group(&p, this_site))
        .into_any_element()
}
