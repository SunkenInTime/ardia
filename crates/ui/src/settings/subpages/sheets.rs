use super::{
    COMMAND, FIELD_WIDTH, MenuItem, SEARCH_FIELD_NAMES, Sheet, address_rows, brand_swatch, button,
    cmd, glyph_button, install_sheet, menu_popup, now_year_month, profile_of, row, site_icon, sub,
};
use crate::look::Palette;
use crate::primitives::controls::{ButtonKind, text_field};
use crate::primitives::icons::Icon;
use crate::primitives::list::group;
use crate::primitives::sheets::sheet_message;
use crate::primitives::text_input::TextInput;
use crate::primitives::tokens::space;
use crate::scale::px;
use crate::settings::data::SavedCard;
use crate::settings::{SettingsWindowView, data};
use gpui::{AnyElement, Entity, SharedString, Window, div, prelude::*};

fn sheet_field(p: &Palette, input: Option<&Entity<TextInput>>, width: f32) -> AnyElement {
    match input {
        Some(input) => text_field(input, p, false).w(px(width)).into_any_element(),
        None => div().into_any_element(),
    }
}

fn sheet_row(p: &Palette, id: String, title: &str, control: AnyElement) -> AnyElement {
    row(id, p)
        .title(title.to_owned())
        .child(control)
        .into_any_element()
}

pub fn sheet(view: &SettingsWindowView, cx: &gpui::App) -> Option<AnyElement> {
    use crate::primitives::sheets::{Dialog, dialog_actions, dialog_title};
    use crate::primitives::tokens::SheetSize;
    if let Some(install) = install_sheet(view, cx) {
        return Some(install);
    }
    let sheet = view.sub.sheet.clone()?;
    let p = view.look.p;
    let profile = profile_of(view)?;
    let close = view.emit.clone();
    let dismiss =
        move |window: &mut Window, cx: &mut gpui::App| close.send(sub("sheetClose"), window, cx);
    let fields = view.sub.fields.clone();
    let save = |label: &'static str, disabled: bool| {
        div()
            .debug_selector(move || "sub-sheet-save".into())
            .child(
                button(view, "sub-sheet-save", label, sub("sheetSave"))
                    .kind(ButtonKind::Primary)
                    .disabled(disabled),
            )
            .into_any_element()
    };
    let cancel = button(view, "sub-sheet-cancel", "Cancel", sub("sheetClose")).into_any_element();
    let element = match sheet {
        Sheet::ResetId { done } => crate::settings::general_subpages::reset_sheet(view, done),
        Sheet::ExtensionInstall { .. } => return None,
        Sheet::AddSite {
            name,
            error,
            saving,
            offer,
            ..
        } => {
            let empty = fields
                .first()
                .is_none_or(|field| field.read(cx).text().trim().is_empty());
            let offered = offer.is_some();
            let cancel_site = button(view, "site-sheet-cancel", "Cancel", sub("sheetClose"))
                .disabled(saving)
                .into_any_element();
            Dialog::sheet("add-site-sheet", SheetSize::M, &p)
                .on_dismiss(dismiss)
                .child(dialog_title(
                    "Add Site",
                    Some(SharedString::from(format!(
                        "{name} reads and changes only the sites you add."
                    ))),
                    None,
                    &p,
                ))
                .child(crate::primitives::sheets::sheet_label(&p).child(crate::i18n::t("Site")))
                .child(
                    text_field(fields.first(), &p, false)
                        .debug_selector(|| "add-site-field".into()),
                )
                .when_some(error, |this, error| {
                    this.child(sheet_message(
                        if offered { p.text } else { p.destructive },
                        "add-site-error",
                        error,
                    ))
                })
                .child(dialog_actions(
                    offered.then(|| {
                        div()
                            .debug_selector(|| "add-site-subdomains".into())
                            .child(
                                button(
                                    view,
                                    "add-site-subdomains",
                                    "Allow Subdomains",
                                    sub("ext:allowSubdomains"),
                                )
                                .disabled(saving),
                            )
                            .into_any_element()
                    }),
                    None,
                    [cancel_site, save("Add", saving || empty || offered)],
                    &p,
                ))
                .into_any_element()
        }
        Sheet::EngineRule {
            site,
            engine,
            error,
        } => crate::settings::engines::rule_sheet(view, site.as_deref(), engine, error),
        Sheet::EnginesDiffer => crate::settings::engines::differ_sheet(view),
        Sheet::WebKitLimits => crate::settings::engines::limits_sheet(view),
        Sheet::Password {
            saved,
            revealed,
            shown,
            editing,
            busy,
            error,
            ..
        } => {
            let username = if editing {
                sheet_field(&p, fields.first(), 220.)
            } else {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(space::XS))
                    .child(
                        div()
                            .text_size(px(crate::primitives::tokens::type_size::body()))
                            .child(if saved.username.is_empty() {
                                crate::i18n::text("(no username)")
                            } else {
                                SharedString::from(saved.username.clone())
                            }),
                    )
                    .when(!saved.username.is_empty(), |this| {
                        this.child(glyph_button(
                            view,
                            "pw-copy-user",
                            Icon::Copy,
                            "Copy Username",
                            sub("pwCopyUser"),
                        ))
                    })
                    .into_any_element()
            };
            let password = if editing {
                sheet_field(&p, fields.get(1), 220.)
            } else {
                let text = match &revealed {
                    None => "…".to_owned(),
                    Some(secret) if shown => secret.clone(),
                    Some(secret) => "•".repeat(secret.chars().count().min(12)),
                };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(space::XS))
                    .child(
                        div()
                            .debug_selector(|| "pw-shown".into())
                            .text_size(px(crate::primitives::tokens::type_size::body()))
                            .when(shown, |this| this.font_family(crate::look::mono_font()))
                            .child(text),
                    )
                    .child(
                        glyph_button(
                            view,
                            "pw-reveal",
                            if shown { Icon::EyeSlash } else { Icon::Eye },
                            if shown {
                                "Hide Password"
                            } else {
                                "Show Password"
                            },
                            sub("pwReveal"),
                        )
                        .disabled(revealed.is_none()),
                    )
                    .child(
                        glyph_button(view, "pw-copy", Icon::Copy, "Copy Password", sub("pwCopy"))
                            .disabled(revealed.is_none()),
                    )
                    .into_any_element()
            };
            let delete = button(view, "pw-delete", "Delete", sub("pwDelete"))
                .kind(ButtonKind::Destructive)
                .disabled(busy)
                .into_any_element();
            let buttons = if editing {
                let typed = fields.get(1).is_some_and(|f| !f.read(cx).text().is_empty());
                vec![
                    button(view, "pw-cancel-edit", "Cancel", sub("pwCancelEdit"))
                        .disabled(busy)
                        .into_any_element(),
                    save("Save", !typed || busy),
                ]
            } else {
                vec![
                    button(view, "pw-edit", "Edit", sub("pwEdit")).into_any_element(),
                    button(view, "pw-done", "Done", sub("sheetClose"))
                        .kind(ButtonKind::Primary)
                        .into_any_element(),
                ]
            };
            Dialog::sheet("password-sheet", SheetSize::M, &p)
                .on_dismiss(dismiss)
                .child(dialog_title(
                    data::host_label(&saved.origin),
                    None,
                    Some(site_icon(view, &profile, &saved.origin, 20.)),
                    &p,
                ))
                .child(
                    div().mt(px(space::XXL)).child(group(
                        &p,
                        [
                            row("pw-website", &p)
                                .title("Website")
                                .description(saved.origin.clone())
                                .into_any_element(),
                            sheet_row(&p, "pw-username".into(), "Username", username),
                            sheet_row(&p, "pw-password".into(), "Password", password),
                        ],
                    )),
                )
                .when_some(error, |this, error| {
                    this.child(sheet_message(p.destructive, "password-error", error))
                })
                .child(dialog_actions(Some(delete), None, buttons, &p))
                .into_any_element()
        }
        Sheet::Address { saved, busy, error } => {
            let empty = fields.iter().all(|f| f.read(cx).text().trim().is_empty());
            let rows: Vec<AnyElement> = data::ADDRESS_FIELDS
                .iter()
                .enumerate()
                .map(|(index, (key, title))| {
                    sheet_row(
                        &p,
                        format!("address-field:{key}"),
                        title,
                        sheet_field(&p, fields.get(index), FIELD_WIDTH),
                    )
                })
                .collect();
            let delete = saved.as_ref().map(|_| {
                button(view, "autofill-delete", "Delete", sub("autofillDelete"))
                    .kind(ButtonKind::Destructive)
                    .into_any_element()
            });
            Dialog::sheet("address-sheet", SheetSize::L, &p)
                .selector("address-sheet")
                .on_dismiss(dismiss)
                .child(dialog_title(
                    if saved.is_some() {
                        "Edit Address"
                    } else {
                        "Add Address"
                    },
                    None,
                    None,
                    &p,
                ))
                .child(address_rows::draw(view, &p, rows))
                .when_some(error, |this, error| {
                    this.child(sheet_message(p.destructive, "address-error", error))
                })
                .child(dialog_actions(
                    delete,
                    None,
                    [cancel, save("Save", empty || busy)],
                    &p,
                ))
                .into_any_element()
        }
        Sheet::Card {
            saved,
            number_shown,
            month,
            year,
            error,
        } => {
            let number_field = saved.is_none() || number_shown;
            let number = if number_field {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(space::XS))
                    .child(sheet_field(
                        &p,
                        fields.first(),
                        if saved.is_some() {
                            FIELD_WIDTH - 28.
                        } else {
                            FIELD_WIDTH
                        },
                    ))
                    .when(saved.is_some(), |this| {
                        this.child(glyph_button(
                            view,
                            "card-copy",
                            Icon::Copy,
                            "Copy Card Number",
                            sub("cardCopy"),
                        ))
                    })
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(space::XS))
                    .child(
                        div()
                            .text_size(px(crate::primitives::tokens::type_size::body()))
                            .child(format!(
                                "•••• •••• •••• {}",
                                saved.as_ref().map(|c| c.last4.clone()).unwrap_or_default()
                            )),
                    )
                    .child(glyph_button(
                        view,
                        "card-reveal",
                        Icon::Eye,
                        "Show Card Number",
                        sub("cardReveal"),
                    ))
                    .into_any_element()
            };
            let name_index = if number_field { 1 } else { 0 };
            let digits = if number_field {
                fields.first().map_or(0, |f| {
                    f.read(cx)
                        .text()
                        .chars()
                        .filter(char::is_ascii_digit)
                        .count()
                })
            } else {
                12
            };
            let (now_year, _) = now_year_month();
            let mut years: Vec<i32> = (0..16).map(|i| now_year + i).collect();
            if let Some(current) = saved.as_ref().and_then(|c| c.exp_year)
                && !years.contains(&current)
            {
                years.insert(0, current);
            }
            let month_items = std::iter::once((String::new(), "Month".to_owned()))
                .chain((1..=12).map(|m| (m.to_string(), format!("{m:02}"))))
                .map(|(v, title)| MenuItem {
                    checked: month.map(|m| m.to_string()).unwrap_or_default() == v,
                    label: SharedString::from(title),
                    command: format!("{COMMAND}cardMonth:{v}"),
                })
                .collect();
            let year_items = std::iter::once((String::new(), "Year".to_owned()))
                .chain(years.iter().map(|y| (y.to_string(), y.to_string())))
                .map(|(v, title)| MenuItem {
                    checked: year.map(|y| y.to_string()).unwrap_or_default() == v,
                    label: SharedString::from(title),
                    command: format!("{COMMAND}cardYear:{v}"),
                })
                .collect();
            let expiry = div()
                .flex()
                .flex_row()
                .gap(px(space::M))
                .child(menu_popup(
                    view,
                    ("cardMonth", "Month"),
                    month.map_or("Month".to_owned(), |m| format!("{m:02}")),
                    90.,
                    month_items,
                ))
                .child(menu_popup(
                    view,
                    ("cardYear", "Year"),
                    year.map_or("Year".to_owned(), |y| y.to_string()),
                    90.,
                    year_items,
                ))
                .into_any_element();
            let delete = saved.as_ref().map(|_| {
                button(view, "autofill-delete", "Delete", sub("autofillDelete"))
                    .kind(ButtonKind::Destructive)
                    .into_any_element()
            });
            let leading = saved
                .as_ref()
                .map(|card| crate::site::parts::network_badge(view.host.as_ref(), &card.network));
            Dialog::sheet("card-sheet", SheetSize::L, &p)
                .on_dismiss(dismiss)
                .child(dialog_title(
                    saved
                        .as_ref()
                        .map_or("Add Card".to_owned(), SavedCard::title),
                    None,
                    leading,
                    &p,
                ))
                .child(div().mt(px(space::XXL)).child(group(
                    &p,
                    [
                        sheet_row(&p, "card-number".into(), "Card Number", number),
                        sheet_row(
                            &p,
                            "card-name".into(),
                            "Name on Card",
                            sheet_field(&p, fields.get(name_index), FIELD_WIDTH),
                        ),
                        sheet_row(&p, "card-expiry".into(), "Expiration Date", expiry),
                    ],
                )))
                .when_some(error, |this, error| {
                    this.child(sheet_message(p.destructive, "card-error", error))
                })
                .child(dialog_actions(
                    delete,
                    None,
                    [cancel, save("Save", number_field && digits < 12)],
                    &p,
                ))
                .into_any_element()
        }
        Sheet::Engine { id, error } | Sheet::SiteSearch { id, error } => {
            let is_site = matches!(view.sub.sheet, Some(Sheet::SiteSearch { .. }));
            let label = |text: &'static str| {
                crate::primitives::sheets::sheet_label(&p).child(crate::i18n::t(text))
            };
            let field = |index: usize| text_field(fields.get(index), &p, false);
            let color_preview = fields
                .get(3)
                .and_then(|input| brand_swatch(input.read(cx).text(), 14., &p));
            let color_field = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(space::M))
                .child(div().flex_1().min_w_0().child(field(3)))
                .when_some(color_preview, |this, swatch| this.child(swatch));
            let delete_cmd = if is_site {
                format!("{COMMAND}siteSearch:delete")
            } else {
                format!("{COMMAND}engine:delete")
            };
            let delete_id = if is_site {
                "site-search-delete"
            } else {
                "engine-delete"
            };
            let delete = id.as_ref().map(|_| {
                button(view, delete_id, "Delete", cmd(delete_cmd))
                    .kind(ButtonKind::Destructive)
                    .into_any_element()
            });
            let sheet_id = if is_site {
                "site-search-sheet"
            } else {
                "engine-sheet"
            };
            let error_id = if is_site {
                "site-search-error"
            } else {
                "engine-error"
            };
            let title = match (is_site, id.is_some()) {
                (true, true) => "Edit Site Search",
                (true, false) => "Add Site Search",
                (false, true) => "Edit Search Engine",
                (false, false) => "Add Search Engine",
            };
            Dialog::sheet(sheet_id, SheetSize::M, &p)
                .on_dismiss(dismiss)
                .child(dialog_title(title, None, None, &p))
                .child(label(SEARCH_FIELD_NAMES[0]))
                .child(field(0))
                .child(label(SEARCH_FIELD_NAMES[1]))
                .child(field(1))
                .child(label(SEARCH_FIELD_NAMES[2]))
                .child(field(2))
                .child(label(SEARCH_FIELD_NAMES[3]))
                .child(color_field)
                .when_some(error, |this, error| {
                    this.child(sheet_message(p.destructive, error_id, error))
                })
                .child(dialog_actions(
                    delete,
                    None,
                    [
                        cancel,
                        save(if id.is_some() { "Save" } else { "Add" }, false),
                    ],
                    &p,
                ))
                .into_any_element()
        }
    };
    Some(element)
}
