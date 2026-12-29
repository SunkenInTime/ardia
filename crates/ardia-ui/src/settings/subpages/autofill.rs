use super::{
    COMMAND, Sheet, TitleLine, button, change_fields, cmd, collection_card, field_text,
    name_fields, profile_of, row, sub,
};
use crate::primitives::icons::{Icon, icon};
use crate::scale::px;
use crate::settings::data::{SavedCard, SettingsCall, SettingsQuery};
use crate::settings::{SettingsWindowView, data};
use ardia_state::ProfileId;
use gpui::{AnyElement, Window, div, prelude::*};
use serde_json::Value;

pub(super) fn addresses_page(view: &SettingsWindowView, profile: &ProfileId) -> AnyElement {
    let p = view.look.p;
    let list = view.sub.memo.addresses.get(
        view.host.as_ref(),
        SettingsQuery::Addresses(profile.clone()),
        |value| value.as_ref().map(data::addresses_of),
    );
    let rows: Vec<AnyElement> = match list.as_ref() {
        Some(list) if list.is_empty() => vec![
            row("addresses-none", &p)
                .title_line("No saved addresses")
                .description("Addresses you enter in forms can be saved here.")
                .into_any_element(),
        ],
        _ => list
            .iter()
            .flatten()
            .map(|address| {
                let emit = view.emit.clone();
                let open = format!("{COMMAND}address:{}", address.id);
                row(format!("address:{}", address.id), &p)
                    .icon(
                        div()
                            .flex_none()
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(Icon::PersonCropCircle, 15., p.icon)),
                    )
                    .title_line(address.title())
                    .description(address.summary())
                    .on_click(move |_, window, cx| emit.send(cmd(open.clone()), window, cx))
                    .into_any_element()
            })
            .collect(),
    };
    collection_card(
        &p,
        "Addresses",
        Some(crate::i18n::t(
            "Names, addresses, email addresses and phone numbers.",
        )),
        button(view, "address-add", "Add Address…", sub("address:new")),
        rows,
    )
}

pub(super) fn now_year_month() -> (i32, u32) {
    use chrono::Datelike;
    let now = chrono::Local::now();
    (now.year(), now.month())
}

pub(super) fn cards_page(view: &SettingsWindowView, profile: &ProfileId) -> AnyElement {
    let p = view.look.p;
    let (year, month) = now_year_month();
    let list = view.sub.memo.cards.get(
        view.host.as_ref(),
        SettingsQuery::Cards(profile.clone()),
        |value| value.as_ref().map(data::cards_of),
    );
    let rows: Vec<AnyElement> = match list.as_ref() {
        Some(list) if list.is_empty() => vec![
            row("cards-none", &p)
                .title("No saved cards")
                .description("Cards you enter at checkout can be saved here.")
                .into_any_element(),
        ],
        _ => list
            .iter()
            .flatten()
            .map(|card| {
                let emit = view.emit.clone();
                let open = format!("{COMMAND}card:{}", card.id);
                row(format!("card:{}", card.id), &p)
                    .icon(crate::site::parts::network_badge(
                        view.host.as_ref(),
                        &card.network,
                    ))
                    .title_line(card.title())
                    .description(card.summary(year, month))
                    .on_click(move |_, window, cx| emit.send(cmd(open.clone()), window, cx))
                    .into_any_element()
            })
            .collect(),
    };
    collection_card(
        &p,
        "Cards",
        Some(crate::i18n::t(
            "Verify your identity to show a saved card number.",
        )),
        button(view, "card-add", "Add Card…", sub("card:new")),
        rows,
    )
}

pub(super) const CARD_FIELD_NAMES: [&str; 2] = ["Card Number", "Name on Card"];

pub(super) fn reveal_card(
    view: &mut SettingsWindowView,
    saved: SavedCard,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(profile) = profile_of(view) else {
        return;
    };
    let reply = view.host.settings_call(SettingsCall::CardNumber {
        profile,
        id: saved.id,
    });
    let editor = view.sub.editor;
    let window_handle = window.window_handle();
    cx.spawn(async move |this, cx| {
        let number = reply
            .await
            .ok()
            .and_then(Result::ok)
            .and_then(|v| v.get("number").and_then(Value::as_str).map(str::to_owned))
            .filter(|n| !n.is_empty());
        let _ = cx.update_window(window_handle, |_, window, cx| {
            let _ = this.update(cx, |view, cx| {
                if view.sub.editor != editor {
                    return;
                }
                let Some(Sheet::Card {
                    saved: Some(open),
                    number_shown: false,
                    month,
                    year,
                    error,
                }) = view.sub.sheet.clone()
                else {
                    return;
                };
                let Some(number) = number else {
                    if let Some(Sheet::Card { error, .. }) = view.sub.sheet.as_mut() {
                        *error = Some(
                            crate::i18n::t("Couldn’t show the card number. Try again.").to_owned(),
                        );
                        cx.notify();
                    }
                    return;
                };
                let name = field_text(view, 0, cx);
                change_fields(
                    view,
                    Sheet::Card {
                        saved: Some(open),
                        number_shown: true,
                        month,
                        year,
                        error,
                    },
                    &[
                        ("1234 5678 9012 3456", data::format_card_number(&number)),
                        ("", name),
                    ],
                    window,
                    cx,
                );
                name_fields(view, CARD_FIELD_NAMES, cx);
            });
        });
    })
    .detach();
}
