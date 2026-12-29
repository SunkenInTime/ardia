use super::{Sheet, sub};
use crate::scale::px;
use crate::settings::SettingsWindowView;
use gpui::{AnyElement, SharedString, Window, div, prelude::*};

thread_local! {
    static INSTALL_SHEET: std::cell::RefCell<crate::primitives::presence::Presence<Sheet>> =
        std::cell::RefCell::new(Default::default());
}

pub(super) fn install_sheet(view: &SettingsWindowView, cx: &gpui::App) -> Option<AnyElement> {
    let installing = view
        .sub
        .sheet
        .as_ref()
        .filter(|sheet| matches!(sheet, Sheet::ExtensionInstall { .. }));
    let now = crate::sidebar::motion_clock::now_in(cx);
    let still = crate::sidebar::motion_clock::still();
    let (present, running) = INSTALL_SHEET.with_borrow_mut(|presence| {
        let present = presence.update(installing, now, still);
        (present, presence.running(now))
    });
    let present = present.filter(|_| installing.is_some() || view.sub.sheet.is_none())?;
    Some(
        div()
            .size_full()
            .child(install_dialog(view, present)?)
            .child(crate::primitives::presence::ticking(running))
            .into_any_element(),
    )
}

fn install_dialog(
    view: &SettingsWindowView,
    install: crate::primitives::presence::Present<Sheet>,
) -> Option<AnyElement> {
    let showing = install.showing;
    let Sheet::ExtensionInstall {
        name,
        icon,
        warnings,
        path,
        error,
        busy,
    } = install.item
    else {
        return None;
    };
    use crate::popovers::extension_dialogs::{
        EXTENSION_ICON, NO_PERMISSIONS, PERMISSIONS_MAX_HEIGHT,
    };
    use crate::popovers::panel::{pill, primary_pill};
    use crate::primitives::sheets::{Dialog, dialog_actions, dialog_title};
    use crate::primitives::tokens::SheetSize;
    use ardia_theme::tokens::{TypeSize, space};
    let p = view.look.p;
    let emit = view.emit.clone();
    let send = move |command: &'static str| {
        let emit = emit.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
            emit.send(sub(format_args!("{command}")), window, cx)
        }
    };
    let close_emit = view.emit.clone();
    let dialog = Dialog::new("extension-install-sheet", SheetSize::S, &p)
        .showing(showing)
        .on_dismiss(move |window, cx| {
            if !busy {
                close_emit.send(sub("sheetClose"), window, cx)
            }
        });
    if let Some(error) = error {
        return dialog
            .child(dialog_title("Couldn't add the extension", None, None, &p))
            .child(
                div()
                    .debug_selector(|| "extension-install-error".into())
                    .mt(px(space::S))
                    .text_size(px(TypeSize::Body.points()))
                    .text_color(p.text_secondary)
                    .child(error),
            )
            .child(dialog_actions(
                None,
                None,
                [primary_pill("install-ok", "OK", &p, send("sheetClose"))],
                &p,
            ))
            .into_any_element()
            .into();
    }
    let glyph = icon
        .as_deref()
        .and_then(crate::primitives::favicon::cached_data_uri)
        .map(|image| {
            gpui::img(image)
                .size(px(EXTENSION_ICON))
                .flex_none()
                .object_fit(gpui::ObjectFit::Contain)
                .into_any_element()
        });
    let body = if warnings.is_empty() {
        div()
            .mt(px(space::XL))
            .text_size(px(TypeSize::Body.points()))
            .text_color(p.text_secondary)
            .child(NO_PERMISSIONS)
            .into_any_element()
    } else {
        div()
            .child(
                div()
                    .mt(px(space::XL))
                    .mb(px(space::S))
                    .text_size(px(TypeSize::Body.points()))
                    .child(crate::i18n::t("It can:")),
            )
            .child(
                div()
                    .id("settings-install-permissions")
                    .max_h(px(PERMISSIONS_MAX_HEIGHT))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(warnings.iter().map(|warning| {
                        div()
                            .mb(px(space::XS))
                            .flex()
                            .gap(px(space::M))
                            .text_size(px(TypeSize::Body.points()))
                            .text_color(p.text_secondary)
                            .child("•")
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(SharedString::from(warning.clone())),
                            )
                    })),
            )
            .into_any_element()
    };
    let cancel = pill("install-cancel", "Cancel", &p, {
        let close = send("sheetClose");
        move |event: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
            if !busy {
                close(event, window, cx)
            }
        }
    });
    let add = primary_pill(
        "install-accept",
        if busy { "Adding…" } else { "Add Extension" },
        &p,
        send("sheetSave"),
    );
    dialog
        .child(dialog_title(format!("Add “{name}”?"), None, glyph, &p))
        .child(body)
        .child(
            div()
                .debug_selector(|| "extension-install-path".into())
                .mt(px(space::ML))
                .text_size(px(TypeSize::Caption.points()))
                .text_color(p.text_tertiary)
                .overflow_hidden()
                .line_clamp(2)
                .text_ellipsis()
                .child(format!("Loaded from {path}")),
        )
        .child(dialog_actions(None, None, [cancel, add], &p))
        .into_any_element()
        .into()
}
