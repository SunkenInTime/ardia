use super::{
    GRANT_FAILED, address_rows, call, call_from_editor, engine_patch_with_color, exact_fields,
    profile_of, site_change_reason, site_search_patch_for, unlocked,
};
use crate::primitives::text_input::{InputEvent, TextInput, focus_input, text_field_style};
use crate::settings::data::{SavedAddress, SavedCard, SavedPassword, Secret, SettingsCall};
use crate::settings::{SettingsWindowView, data};
use ardia_state::{ProfileId, extension_rules};
use gpui::{Entity, Window, prelude::*};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {
    Password {
        profile: ProfileId,
        saved: SavedPassword,
        revealed: Option<String>,
        shown: bool,
        editing: bool,
        busy: bool,
        error: Option<String>,
    },
    Address {
        saved: Option<SavedAddress>,
        busy: bool,
        error: Option<String>,
    },
    Card {
        saved: Option<SavedCard>,
        number_shown: bool,
        month: Option<u32>,
        year: Option<i32>,
        error: Option<String>,
    },
    Engine {
        id: Option<String>,
        error: Option<String>,
    },
    SiteSearch {
        id: Option<String>,
        error: Option<String>,
    },
    ResetId {
        done: Option<String>,
    },
    ExtensionInstall {
        name: String,
        icon: Option<String>,
        warnings: Vec<String>,
        path: String,
        error: Option<String>,
        busy: bool,
    },
    AddSite {
        profile: ProfileId,
        id: String,
        name: String,
        error: Option<String>,
        saving: bool,
        offer: Option<String>,
        edits: u64,
        consent: Option<ardia_telemetry::Consent>,
        sheet: u64,
    },
    EngineRule {
        site: Option<String>,
        engine: ardia_state::model::PageEngine,
        error: Option<&'static str>,
    },
    EnginesDiffer,
    WebKitLimits,
}

const NOT_CONFIRMED: &str =
    "Couldn't confirm that the change was saved. It may still appear in the list in a moment.";

fn new_field(
    view: &mut SettingsWindowView,
    placeholder: &str,
    text: &str,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Entity<TextInput> {
    let style = text_field_style(&view.look);
    let placeholder = placeholder.to_owned();
    let input = cx.new(|cx| TextInput::new(placeholder, cx).tab_to_next());
    let text = text.to_owned();
    input.update(cx, |input, cx| {
        input.set_style(style, cx);
        input.set_text(text, false, cx);
    });
    view.sub.subscriptions.push(cx.subscribe_in(
        &input,
        window,
        |view, _, event: &InputEvent, window, cx| match event {
            InputEvent::Submit(_) => save_sheet(view, window, cx),
            InputEvent::Cancel => view.dismiss_top(window, cx),
            InputEvent::Changed { .. } => {
                match view.sub.sheet.as_mut() {
                    Some(Sheet::Address { error, .. })
                    | Some(Sheet::Card { error, .. })
                    | Some(Sheet::Engine { error, .. })
                    | Some(Sheet::SiteSearch { error, .. }) => *error = None,
                    Some(Sheet::AddSite {
                        error,
                        offer,
                        edits,
                        ..
                    }) => {
                        *error = None;
                        *offer = None;
                        *edits += 1;
                    }
                    _ => {}
                }
                cx.notify();
            }
            _ => {}
        },
    ));
    input
}

pub(crate) fn open_sheet(
    view: &mut SettingsWindowView,
    sheet: Sheet,
    fields: &[(&str, String)],
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    view.sub.open_editor(sheet.clone());
    change_fields(view, sheet, fields, window, cx);
}

pub(super) fn change_fields(
    view: &mut SettingsWindowView,
    sheet: Sheet,
    fields: &[(&str, String)],
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    view.sub.fields.clear();
    view.sub.subscriptions.clear();
    let made: Vec<Entity<TextInput>> = fields
        .iter()
        .map(|(placeholder, text)| new_field(view, placeholder, text, window, cx))
        .collect();
    exact_fields::keep_words(&sheet, &made, cx);
    view.sub.fields = made;
    view.sub.sheet = Some(sheet);
    if let Some(first) = view.sub.fields.first().cloned() {
        cx.defer_in(window, move |_, window, cx| focus_input(&first, window, cx));
    }
    cx.notify();
}

pub fn close_password_sheet_when_locked(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(Sheet::Password { profile, .. }) = &view.sub.sheet else {
        return;
    };
    if unlocked(view, profile) {
        return;
    }
    close_sheet(view, window, cx);
}

pub fn close_sheet(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    view.sub.reveal_ticket += 1;
    view.sub.sheet = None;
    view.sub.fields.clear();
    window.focus(&view.focus, cx);
    cx.notify();
}

pub(crate) fn field_text(
    view: &SettingsWindowView,
    index: usize,
    cx: &Context<SettingsWindowView>,
) -> String {
    view.sub
        .fields
        .get(index)
        .map(|field| field.read(cx).text().to_owned())
        .unwrap_or_default()
}

pub(super) fn save_sheet(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if matches!(view.sub.sheet, Some(Sheet::EngineRule { .. })) {
        crate::settings::engines::save_rule(view, window, cx);
        return;
    }
    let Some(profile) = profile_of(view) else {
        return;
    };
    match view.sub.sheet.clone() {
        Some(Sheet::ExtensionInstall { error: Some(_), .. }) => close_sheet(view, window, cx),
        Some(Sheet::ExtensionInstall {
            path, busy: false, ..
        }) => {
            if let Some(Sheet::ExtensionInstall { busy, .. }) = view.sub.sheet.as_mut() {
                *busy = true;
            }
            call_from_editor(
                view,
                SettingsCall::InstallUnpackedExtension { profile, path },
                cx,
                |view, result, _| match result {
                    Ok(_) => {
                        view.sub.sheet = None;
                        view.sub.fields.clear();
                    }
                    Err(problem) => {
                        if let Some(Sheet::ExtensionInstall { error, busy, .. }) =
                            view.sub.sheet.as_mut()
                        {
                            *error = Some(problem);
                            *busy = false;
                        }
                    }
                },
            );
            cx.notify();
        }
        Some(Sheet::AddSite {
            profile,
            id,
            saving: false,
            offer: None,
            edits: asked,
            sheet: asked_sheet,
            ..
        }) => {
            let typed = field_text(view, 0, cx);
            if typed.trim().is_empty() {
                return;
            }
            let Some(site) = extension_rules::extension_site_pattern(&typed) else {
                if let Some(Sheet::AddSite { error, .. }) = view.sub.sheet.as_mut() {
                    *error = Some(extension_rules::INVALID_SITE.to_owned());
                }
                cx.notify();
                return;
            };
            let consent = ardia_telemetry::counts::consent_in_scope();
            if let Some(Sheet::AddSite {
                saving,
                consent: kept,
                ..
            }) = view.sub.sheet.as_mut()
            {
                *saving = true;
                *kept = consent.clone();
            }
            call(
                view,
                SettingsCall::ConfigureExtension {
                    profile,
                    id,
                    options: serde_json::json!({ "siteAccess": "specificSites", "grantSite": site }),
                },
                cx,
                move |view, result, _| {
                    let offered = match &result {
                        Ok(_) => None,
                        Err(problem) => (extension_rules::engine_refusal(problem)
                            == extension_rules::NOT_ASKED)
                            .then(|| extension_rules::extension_site_with_subdomains(&site))
                            .flatten(),
                    };
                    match (&result, &offered) {
                        (Ok(_), _) => ardia_telemetry::counts::add_for(
                            consent.as_ref(),
                            "extension_sites_added",
                            1,
                        ),
                        (Err(_), None) => ardia_telemetry::counts::add_for(
                            consent.as_ref(),
                            "extension_site_change_failures",
                            1,
                        ),
                        (Err(_), Some(_)) => {}
                    }
                    let Some(Sheet::AddSite {
                        error,
                        saving,
                        offer,
                        edits,
                        sheet,
                        ..
                    }) = view.sub.sheet.as_mut()
                    else {
                        return;
                    };
                    if *sheet != asked_sheet {
                        return;
                    }
                    *saving = false;
                    if *edits != asked {
                        return;
                    }
                    match result {
                        Ok(_) => {
                            view.sub.sheet = None;
                            view.sub.fields.clear();
                        }
                        Err(problem) => {
                            if offered.is_some() {
                                ardia_telemetry::counts::add_for(
                                    consent.as_ref(),
                                    "extension_site_subdomain_offers",
                                    1,
                                );
                            }
                            *error = Some(match offered {
                                Some(_) => extension_rules::subdomain_offer(
                                    &extension_rules::extension_site_label(&site),
                                ),
                                None => site_change_reason(&problem, GRANT_FAILED),
                            });
                            *offer = offered;
                        }
                    }
                },
            );
            cx.notify();
        }
        Some(Sheet::Password {
            profile,
            saved,
            editing: true,
            busy: false,
            ..
        }) => {
            let username = field_text(view, 0, cx);
            let password = field_text(view, 1, cx);
            if password.is_empty() {
                return;
            }
            if let Some(Sheet::Password { busy, error, .. }) = view.sub.sheet.as_mut() {
                *busy = true;
                *error = None;
            }
            let new_username = (username != saved.username).then_some(username);
            call_from_editor(
                view,
                SettingsCall::UpdatePassword {
                    profile,
                    origin: saved.origin.clone(),
                    username: saved.username,
                    new_username,
                    password: Secret(password),
                },
                cx,
                |view, result, cx| match result {
                    Ok(_) => {
                        view.sub.sheet = None;
                        view.sub.fields.clear();
                        cx.notify();
                    }
                    Err(_) => {
                        if let Some(Sheet::Password { busy, error, .. }) = view.sub.sheet.as_mut() {
                            *busy = false;
                            *error = Some(crate::i18n::t(NOT_CONFIRMED).to_owned());
                        }
                    }
                },
            );
        }
        Some(Sheet::Address {
            saved, busy: false, ..
        }) => {
            let values = address_rows::typed(view, cx);
            if values.iter().all(|v| v.trim().is_empty()) {
                return;
            }
            let address = data::address_input(saved.as_ref().map(|s| s.id.as_str()), &values);
            if let Some(Sheet::Address { busy, error, .. }) = view.sub.sheet.as_mut() {
                *busy = true;
                *error = None;
            }
            let editor = view.sub.editor;
            let reply = view
                .host
                .settings_call(SettingsCall::SaveAddress { profile, address });
            cx.spawn_in(window, async move |this, cx| {
                let result = reply.await;
                let _ = this.update_in(cx, |view, window, cx| {
                    if view.sub.editor != editor
                        || !matches!(view.sub.sheet, Some(Sheet::Address { .. }))
                    {
                        return;
                    }
                    let unchanged = address_rows::typed(view, cx) == values;
                    let answer = result.ok().and_then(Result::ok);
                    if answer.is_some() && unchanged {
                        return close_sheet(view, window, cx);
                    }
                    let Some(Sheet::Address { saved, busy, error }) = view.sub.sheet.as_mut()
                    else {
                        return;
                    };
                    *busy = false;
                    match answer.as_ref().and_then(|answer| answer["id"].as_str()) {
                        Some(id) => saved.get_or_insert_default().id = id.to_owned(),
                        None => *error = Some(crate::i18n::t(NOT_CONFIRMED).to_owned()),
                    }
                    address_rows::show_the_focused_one(view, window, cx);
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
        }
        Some(Sheet::Card {
            saved,
            number_shown,
            month,
            year,
            ..
        }) => {
            let number_field = saved.is_none() || number_shown;
            let digits: String = if number_field {
                field_text(view, 0, cx)
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect()
            } else {
                String::new()
            };
            if number_field && digits.len() < 12 {
                return;
            }
            let name = field_text(view, usize::from(number_field), cx);
            let holds_a_card_number = name.chars().filter(char::is_ascii_digit).count() >= 12;
            if let Some(Sheet::Card { error, .. }) = view.sub.sheet.as_mut() {
                *error = holds_a_card_number
                    .then(|| crate::i18n::t("The name can't contain a card number.").to_owned());
            }
            cx.notify();
            if holds_a_card_number {
                return;
            }
            let card = data::card_input(saved.as_ref().map(|s| s.id.as_str()), &name, month, year);
            let number = number_field.then_some(Secret(digits));
            call_from_editor(
                view,
                SettingsCall::SaveCard {
                    profile,
                    card,
                    number,
                },
                cx,
                move |view, result, cx| {
                    let problem = match &result {
                        Err(refusal) if refusal == "invalid number" => {
                            "That isn't a valid card number."
                        }
                        _ => NOT_CONFIRMED,
                    };
                    let saved = result
                        .ok()
                        .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_owned))
                        .is_some_and(|id| !id.is_empty());
                    if saved {
                        view.sub.sheet = None;
                        view.sub.fields.clear();
                    } else if let Some(Sheet::Card { error, .. }) = view.sub.sheet.as_mut() {
                        *error = Some(crate::i18n::t(problem).to_owned());
                    }
                    cx.notify();
                },
            );
        }
        Some(Sheet::Engine { id, .. }) => {
            let name = field_text(view, 0, cx);
            let keyword = field_text(view, 1, cx);
            let url = field_text(view, 2, cx);
            let brand_color = field_text(view, 3, cx);
            match engine_patch_with_color(
                &view.state.settings,
                id.as_deref(),
                &name,
                &keyword,
                &url,
                &brand_color,
            ) {
                Ok(patch) => {
                    view.host
                        .dispatch(crate::settings::panes::update_settings(patch));
                    close_sheet(view, window, cx);
                }
                Err(message) => {
                    if let Some(Sheet::Engine { error, .. }) = view.sub.sheet.as_mut() {
                        *error = Some(message);
                    }
                    cx.notify();
                }
            }
        }
        Some(Sheet::SiteSearch { id, .. }) => {
            let name = field_text(view, 0, cx);
            let keyword = field_text(view, 1, cx);
            let url = field_text(view, 2, cx);
            let brand_color = field_text(view, 3, cx);
            match site_search_patch_for(
                &view.state.settings,
                id.as_deref(),
                &name,
                &keyword,
                &url,
                &brand_color,
            ) {
                Ok(patch) => {
                    view.host
                        .dispatch(crate::settings::panes::update_settings(patch));
                    close_sheet(view, window, cx);
                }
                Err(message) => {
                    if let Some(Sheet::SiteSearch { error, .. }) = view.sub.sheet.as_mut() {
                        *error = Some(message);
                    }
                    cx.notify();
                }
            }
        }
        _ => {}
    }
}

pub(super) fn name_fields(
    view: &SettingsWindowView,
    names: impl IntoIterator<Item = &'static str>,
    cx: &mut Context<SettingsWindowView>,
) {
    for (field, name) in view.sub.fields.iter().zip(names) {
        field.update(cx, |input, _| input.set_label(crate::i18n::t(name)));
    }
}
