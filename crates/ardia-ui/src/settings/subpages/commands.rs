use super::{
    CARD_FIELD_NAMES, COMMAND, Detail, REVOKE_FAILED, Sheet, address_rows, allow_subdomains,
    ask_delete, call, change_fields, close_sheet, confirm_then, extensions_of, field_text, fire,
    name_fields, next_site_sheet, open_detail, open_sheet, passwords_list, profile_of, reveal_card,
    reveal_password, run_engine, run_site_search, save_sheet, search_engine, site_change_reason,
    unlocked, value,
};
use crate::settings::data::{SettingsCall, SettingsQuery};
use crate::settings::{SettingsWindowView, data};
use ardia_state::ProfileId;
use gpui::{ClipboardItem, Context, Window};
use serde_json::Value;

pub fn run(
    view: &mut SettingsWindowView,
    id: &str,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(rest) = id.strip_prefix(COMMAND) else {
        return;
    };
    if let Some(action) = rest.strip_prefix("searchController:") {
        let Some(engine) = search_engine::controlling_extension(view) else {
            return;
        };
        let profile = ProfileId::new(engine.profile.clone());
        if view.state.profile(profile.as_str()).is_none() {
            return;
        }
        let id = engine.extension_id.clone();
        match action {
            "manage" => view.arrive(
                crate::settings::SettingsDestination::extension(profile, id),
                window,
                cx,
            ),
            "disable" => fire(
                view,
                SettingsCall::SetExtensionEnabled {
                    profile,
                    id,
                    enabled: false,
                },
                cx,
            ),
            _ => {}
        }
        return;
    }
    if let Some(key) = rest.strip_prefix("open:") {
        if let Some(detail) = Detail::parse(key) {
            open_detail(view, Some(detail), window, cx);
        }
        return;
    }
    if rest == "exportBookmarks" {
        let Some(profile) = profile_of(view) else {
            return;
        };
        view.sub.bookmarks_busy = true;
        view.sub.bookmarks_status = None;
        call(
            view,
            SettingsCall::ExportBookmarks(profile),
            cx,
            |view, result, _| {
                view.sub.bookmarks_busy = false;
                view.sub.bookmarks_status = match result {
                    Ok(reply) => data::bookmarks_export_status(&reply),
                    Err(problem) => Some(format!("Couldn't export: {problem}")),
                };
            },
        );
        cx.notify();
        return;
    }
    if rest == "sheetClose" {
        if matches!(view.sub.sheet, Some(Sheet::AddSite { saving: true, .. })) {
            return;
        }
        if matches!(view.sub.sheet, Some(Sheet::AddSite { .. })) {
            ardia_telemetry::counts::count("extension_site_picker_cancels");
        }
        close_sheet(view, window, cx);
        return;
    }
    if crate::settings::engines::run(view, rest, window, cx) {
        return;
    }
    if crate::settings::general_subpages::run(view, rest, window, cx) {
        cx.notify();
        return;
    }
    if rest == "sheetSave" {
        save_sheet(view, window, cx);
        return;
    }
    let Some(profile) = profile_of(view) else {
        return;
    };
    match rest {
        "unlock" => fire(view, SettingsCall::UnlockPasswords(profile), cx),
        "importPasswords" => {
            call(
                view,
                SettingsCall::ImportPasswords(profile),
                cx,
                |view, result, _| match result {
                    Ok(reply) => {
                        if let Some(status) = data::import_status(&reply) {
                            view.sub.import_status = Some(status);
                        }
                    }
                    Err(problem) => {
                        view.sub.import_status =
                            Some(format!("Couldn't import that file: {problem}"));
                    }
                },
            );
        }
        "exportPasswords" => {
            call(
                view,
                SettingsCall::ExportPasswords(profile),
                cx,
                |view, result, _| {
                    let status = match result {
                        Ok(reply) => data::export_status(&reply),
                        Err(_) => {
                            data::export_status(&serde_json::json!({"status": "writeFailed"}))
                        }
                    };
                    view.sub.export_status = (!status.is_empty()).then_some(status);
                },
            );
        }
        "pwReveal" => {
            if let Some(Sheet::Password { shown, .. }) = view.sub.sheet.as_mut() {
                *shown = !*shown;
                let secure = !*shown;
                if let Some(field) = view.sub.fields.get(1).cloned() {
                    field.update(cx, |input, cx| input.set_secure(secure, cx));
                }
            }
            cx.notify();
        }
        "pwCopyUser" => {
            if let Some(Sheet::Password { saved, .. }) = &view.sub.sheet {
                cx.write_to_clipboard(ClipboardItem::new_string(saved.username.clone()));
            }
        }
        "pwCopy" => {
            if let Some(Sheet::Password {
                profile: opener,
                revealed: Some(secret),
                ..
            }) = &view.sub.sheet
                && unlocked(view, opener)
            {
                cx.write_to_clipboard(ClipboardItem::new_string(secret.clone()));
            }
        }
        "pwEdit" => {
            if let Some(Sheet::Password {
                profile: opener,
                saved,
                revealed,
                shown,
                ..
            }) = view.sub.sheet.clone()
            {
                let fields = [
                    ("", saved.username.clone()),
                    ("", revealed.clone().unwrap_or_default()),
                ];
                change_fields(
                    view,
                    Sheet::Password {
                        profile: opener,
                        saved,
                        revealed,
                        shown,
                        editing: true,
                        busy: false,
                        error: None,
                    },
                    &fields,
                    window,
                    cx,
                );
                name_fields(view, ["Username", "Password"], cx);
                if let Some(field) = view.sub.fields.get(1).cloned() {
                    field.update(cx, |input, cx| input.set_secure(!shown, cx));
                }
            }
        }
        "pwCancelEdit" => {
            let Some(Sheet::Password {
                editing,
                error,
                busy: false,
                ..
            }) = view.sub.sheet.as_mut()
            else {
                return;
            };
            *editing = false;
            *error = None;
            view.sub.fields.clear();
            cx.notify();
        }
        "pwDelete" => {
            let Some(Sheet::Password {
                profile: opener,
                saved,
                ..
            }) = view.sub.sheet.clone()
            else {
                return;
            };
            ask_delete(
                view,
                format!(
                    "Delete the password for {}?",
                    data::host_label(&saved.origin)
                ),
                "You won't be able to sign in with it automatically any more.",
                SettingsCall::RemovePassword {
                    profile: opener,
                    origin: saved.origin,
                    username: saved.username,
                },
                window,
                cx,
            );
        }
        "autofillDelete" => match view.sub.sheet.clone() {
            Some(Sheet::Address {
                saved: Some(saved), ..
            }) => ask_delete(
                view,
                "Delete this address?".to_owned(),
                "It won't be offered in forms any more.",
                SettingsCall::RemoveAutofill {
                    profile,
                    id: saved.id,
                },
                window,
                cx,
            ),
            Some(Sheet::Card {
                saved: Some(saved), ..
            }) => ask_delete(
                view,
                "Delete this card?".to_owned(),
                crate::i18n::t("This card will no longer be offered at checkout."),
                SettingsCall::RemoveAutofill {
                    profile,
                    id: saved.id,
                },
                window,
                cx,
            ),
            _ => {}
        },
        "cardReveal" => {
            let Some(Sheet::Card {
                saved: Some(saved), ..
            }) = view.sub.sheet.clone()
            else {
                return;
            };
            let _ = profile;
            reveal_card(view, saved, window, cx);
        }
        "cardCopy" => {
            let digits: String = field_text(view, 0, cx)
                .chars()
                .filter(char::is_ascii_digit)
                .collect();
            cx.write_to_clipboard(ClipboardItem::new_string(digits));
        }
        "siteReset" => {
            if let Some(Detail::Site(origin)) = view.sub.detail.clone() {
                fire(view, SettingsCall::ResetSite { profile, origin }, cx);
            }
        }
        "siteClear" => {
            if let Some(Detail::Site(origin)) = view.sub.detail.clone() {
                let at = origin.clone();
                call(
                    view,
                    SettingsCall::ClearSiteData { profile, origin },
                    cx,
                    move |view, result, _| {
                        let reply =
                            result.unwrap_or_else(|_| serde_json::json!({"cookies": false}));
                        view.sub.site_status = Some((at, data::cleared_status(&reply)));
                    },
                );
            }
        }
        "ext:reload" | "ext:remove" => {
            let Some(Detail::Extension(id)) = view.sub.detail.clone() else {
                return;
            };
            if rest == "ext:reload" {
                fire(view, SettingsCall::ReloadExtension { profile, id }, cx);
            } else {
                let name = extensions_of(view, &profile)
                    .and_then(|list| list.into_iter().find(|e| e.id == id))
                    .map(|e| e.name)
                    .unwrap_or_default();
                let question = crate::host::Confirmation {
                    title: format!("Remove “{name}”?"),
                    message: String::new(),
                    confirm: "Remove".to_owned(),
                    destructive: true,
                };
                confirm_then(
                    view,
                    question,
                    SettingsCall::UninstallExtension { profile, id },
                    window,
                    cx,
                );
            }
        }
        other => run_parameterised(view, other, profile, window, cx),
    }
    cx.notify();
}

fn run_parameterised(
    view: &mut SettingsWindowView,
    rest: &str,
    profile: ProfileId,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if let Some(index) = rest.strip_prefix("password:") {
        let Some(saved) = index
            .parse::<usize>()
            .ok()
            .and_then(|index| passwords_list(view, &profile).get(index).cloned())
        else {
            return;
        };
        view.sub.fields.clear();
        view.sub.open_editor(Sheet::Password {
            profile,
            saved,
            revealed: None,
            shown: false,
            editing: false,
            busy: false,
            error: None,
        });
        reveal_password(view, cx);
    } else if let Some(origin) = rest.strip_prefix("allowSaving:") {
        fire(
            view,
            SettingsCall::AllowSaving {
                profile,
                origin: origin.to_owned(),
            },
            cx,
        );
    } else if let Some(id) = rest.strip_prefix("address:") {
        let saved = (id != "new")
            .then(|| {
                value(view, SettingsQuery::Addresses(profile.clone()))
                    .map(|v| data::addresses_of(&v))
                    .unwrap_or_default()
                    .into_iter()
                    .find(|a| a.id == id)
            })
            .flatten();
        let values = saved.clone().unwrap_or_default().field_values();
        let fields: Vec<(&str, String)> = values.into_iter().map(|text| ("", text)).collect();
        let sheet = Sheet::Address {
            saved,
            busy: false,
            error: None,
        };
        open_sheet(view, sheet, &fields, window, cx);
        name_fields(view, data::ADDRESS_FIELDS.map(|(_, title)| title), cx);
        address_rows::keep_the_focused_one_in_view(view, window, cx);
    } else if let Some(id) = rest.strip_prefix("card:") {
        let saved = (id != "new")
            .then(|| {
                value(view, SettingsQuery::Cards(profile.clone()))
                    .map(|v| data::cards_of(&v))
                    .unwrap_or_default()
                    .into_iter()
                    .find(|c| c.id == id)
            })
            .flatten();
        let (month, year) = saved
            .as_ref()
            .map_or((None, None), |card| (card.exp_month, card.exp_year));
        let names = &CARD_FIELD_NAMES[usize::from(saved.is_some())..];
        let mut fields: Vec<(&str, String)> = Vec::new();
        if saved.is_none() {
            fields.push(("1234 5678 9012 3456", String::new()));
        }
        fields.push((
            "",
            saved.as_ref().map(|c| c.name.clone()).unwrap_or_default(),
        ));
        open_sheet(
            view,
            Sheet::Card {
                saved,
                number_shown: false,
                month,
                year,
                error: None,
            },
            &fields,
            window,
            cx,
        );
        name_fields(view, names.iter().copied(), cx);
    } else if let Some(month) = rest.strip_prefix("cardMonth:") {
        if let Some(Sheet::Card { month: chosen, .. }) = view.sub.sheet.as_mut() {
            *chosen = month.parse().ok().filter(|m| (1..=12).contains(m));
        }
    } else if let Some(year) = rest.strip_prefix("cardYear:") {
        if let Some(Sheet::Card { year: chosen, .. }) = view.sub.sheet.as_mut() {
            *chosen = year.parse().ok().filter(|y: &i32| *y > 0);
        }
    } else if let Some(rest) = rest.strip_prefix("siteSet:") {
        if let (Some(Detail::Site(origin)), Some((kind, value))) =
            (view.sub.detail.clone(), rest.split_once(':'))
        {
            fire(
                view,
                SettingsCall::SetSiteSetting {
                    profile,
                    origin,
                    kind: kind.to_owned(),
                    value: value.to_owned(),
                },
                cx,
            );
        }
    } else if let Some(host) = rest.strip_prefix("zoomReset:") {
        fire(
            view,
            SettingsCall::ResetZoom {
                profile,
                host: host.to_owned(),
            },
            cx,
        );
    } else if let Some(rest) = rest.strip_prefix("engine:") {
        run_engine(view, rest, window, cx);
    } else if let Some(rest) = rest.strip_prefix("siteSearch:") {
        run_site_search(view, rest, window, cx);
    } else if let Some(rest) = rest.strip_prefix("ext:enable:") {
        if let Some((on, id)) = rest.split_once(':') {
            fire(
                view,
                SettingsCall::SetExtensionEnabled {
                    profile,
                    id: id.to_owned(),
                    enabled: on == "true",
                },
                cx,
            );
        }
    } else if let Some(rest) = rest.strip_prefix("ext:configure:") {
        if let (Some(Detail::Extension(id)), Some((key, on))) =
            (view.sub.detail.clone(), rest.split_once(':'))
        {
            let mut options = serde_json::Map::new();
            options.insert(key.to_owned(), Value::Bool(on == "true"));
            fire(
                view,
                SettingsCall::ConfigureExtension {
                    profile,
                    id,
                    options: Value::Object(options),
                },
                cx,
            );
        }
    } else if let Some(choice) = rest.strip_prefix("ext:access:") {
        if let Some(Detail::Extension(id)) = view.sub.detail.clone() {
            fire(
                view,
                SettingsCall::ConfigureExtension {
                    profile,
                    id,
                    options: serde_json::json!({ "siteAccess": choice }),
                },
                cx,
            );
        }
    } else if let Some(site) = rest.strip_prefix("ext:removeSite:")
        && let Some(Detail::Extension(id)) = view.sub.detail.clone()
    {
        view.sub.site_problem = None;
        let site = site.to_owned();
        let consent = ardia_telemetry::counts::consent_in_scope();
        call(
            view,
            SettingsCall::ConfigureExtension {
                profile,
                id,
                options: serde_json::json!({ "revokeSite": site.clone() }),
            },
            cx,
            move |view, result, _| match result {
                Ok(_) => {
                    ardia_telemetry::counts::add_for(consent.as_ref(), "extension_sites_removed", 1)
                }
                Err(problem) => {
                    ardia_telemetry::counts::add_for(
                        consent.as_ref(),
                        "extension_site_change_failures",
                        1,
                    );
                    view.sub.site_problem =
                        Some((site, site_change_reason(&problem, REVOKE_FAILED)));
                }
            },
        );
    } else if rest == "ext:addSite"
        && let Some(Detail::Extension(id)) = view.sub.detail.clone()
    {
        let name = extensions_of(view, &profile)
            .unwrap_or_default()
            .into_iter()
            .find(|ext| ext.id == id)
            .map(|ext| ext.name)
            .unwrap_or_default();
        open_sheet(
            view,
            Sheet::AddSite {
                profile,
                id,
                name,
                error: None,
                saving: false,
                offer: None,
                edits: 0,
                consent: None,
                sheet: next_site_sheet(),
            },
            &[("example.com", String::new())],
            window,
            cx,
        );
    } else if rest == "ext:allowSubdomains" {
        allow_subdomains(view, cx);
    } else if rest == "ext:more" {
        crate::settings::add_extension::open_more_menu(view, profile, window, cx);
    }
}
