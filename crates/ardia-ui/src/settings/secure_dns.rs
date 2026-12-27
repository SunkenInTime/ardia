use super::data::{DnsRequest, Secret, SettingsCall};
use super::{SettingsWindowView, panes, rows};
use crate::msg::Msg;
use crate::primitives::controls::{ButtonKind, PushButton, Toggle, text_field};
use crate::primitives::list::{Row, group, row_description};
use crate::primitives::text_editing::Substitutions;
use crate::primitives::text_input::{InputEvent, TextInput};
use crate::primitives::tokens::space;
use crate::scale::px;
use gpui::{
    AnyElement, Context, Entity, Focusable, IntoElement, ParentElement, Styled, Window, div,
    prelude::*,
};
use serde::Deserialize;

pub(super) const PREFIX: &str = "settings:secureDns:";
const LABEL: &str = "DNS over HTTPS URL";
const INVALID: &str = "Enter a valid DNS over HTTPS URL without credentials or a fragment.";
const FAILED: &str = "Couldn’t read the current Secure DNS settings.";
const STRICT: &str = "If this provider is unavailable, sites may not load.";

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Off,
    Automatic,
    Secure,
}

#[derive(Deserialize)]
struct Provider {
    name: String,
    value: String,
}

#[derive(Deserialize)]
struct Config {
    mode: Mode,
    address: String,
    managed: bool,
    invalid: bool,
    providers: Vec<Provider>,
}

impl Config {
    fn provider(&self) -> Option<&Provider> {
        self.providers.iter().find(|p| p.value == self.address)
    }

    fn custom(&self) -> bool {
        self.mode == Mode::Secure && self.provider().is_none()
    }
}

pub(super) struct Editor {
    pub input: Entity<TextInput>,
    config: Option<Config>,
    draft: Option<String>,
    busy: bool,
    error: Option<&'static str>,
}

impl Editor {
    pub fn new(cx: &mut impl gpui::AppContext) -> Self {
        let input = cx.new(|cx| {
            let mut input = TextInput::exact("https://dns.example/dns-query", cx)
                .tab_to_next()
                .labelled(LABEL)
                .max_len(4096);
            input.set_checks_spelling(false, cx);
            input.set_substitutions(
                Substitutions {
                    smart_insert: false,
                    ..Default::default()
                },
                cx,
            );
            input
        });
        Self {
            input,
            config: None,
            draft: None,
            busy: false,
            error: None,
        }
    }

    fn editable(&self) -> bool {
        !self.busy && self.config.as_ref().is_some_and(|c| !c.managed)
    }

    fn request(&self, action: &str) -> Option<DnsRequest> {
        let c = self.config.as_ref().filter(|_| self.editable())?;
        match action {
            "on" if c.mode == Mode::Off => Some(DnsRequest::Automatic),
            _ if c.mode == Mode::Off => None,
            "off" => Some(DnsRequest::Off),
            "automatic" => Some(DnsRequest::Automatic),
            "save" => {
                let address = self.draft.as_ref()?.trim();
                (!address.is_empty() && (!c.custom() || address != c.address))
                    .then(|| DnsRequest::Secure(Secret(address.to_owned())))
            }
            name => c
                .providers
                .iter()
                .find(|p| p.name == name)
                .map(|p| DnsRequest::Secure(Secret(p.value.clone()))),
        }
    }
}

impl SettingsWindowView {
    fn show_dns_editor(&self) {
        if self.pane == rows::Pane::General
            && self.sub.detail.is_none()
            && let Some(index) = panes::block_index(
                &self.state.settings,
                &self.rows_system(),
                self.pane,
                "general.secureDns",
            )
        {
            self.scroll.scroll_to_item_with_insets(
                index,
                px(super::TITLEBAR),
                px(panes::PANE_BOTTOM),
            );
        }
    }

    pub(super) fn dns_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = &command[PREFIX.len()..];
        if action != "custom" {
            return self.dns_action(action, cx);
        }
        if self.dns.editable()
            && self
                .dns
                .config
                .as_ref()
                .is_some_and(|c| c.mode != Mode::Off)
        {
            self.dns.draft.get_or_insert_default();
            self.show_dns_editor();
            window.focus(&self.dns.input.read(cx).focus_handle(cx), cx);
            cx.notify();
        }
    }

    pub(super) fn dns_action(&mut self, action: &str, cx: &mut Context<Self>) {
        let dns = &mut self.dns;
        if dns.busy {
            return;
        }
        let request = if action == "read" {
            DnsRequest::Read
        } else if let Some(request) = dns.request(action) {
            request
        } else {
            return;
        };
        dns.busy = true;
        let before = dns.draft.clone();
        let read = action == "read";
        let enabling = action == "on";
        let reply = self.host.settings_call(SettingsCall::SecureDns(request));
        cx.spawn(async move |this, cx| {
            let response = reply
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|v| serde_json::from_value::<Config>(v).ok());
            let _ = this.update(cx, |view, cx| {
                let dns = &mut view.dns;
                dns.busy = false;
                if let Some(config) = response {
                    let refresh =
                        read && dns.draft.is_some()
                            && dns.config.as_ref().is_none_or(|c| {
                                c.mode == config.mode && c.address == config.address
                            });
                    let keep_edit = !config.managed
                        && config.mode != Mode::Off
                        && (config.invalid || refresh || before != dns.draft);
                    if !keep_edit {
                        dns.draft =
                            (config.custom() && !config.managed).then(|| config.address.clone());
                        dns.input.update(cx, |input, cx| {
                            input.reset_text(dns.draft.clone().unwrap_or_default(), cx)
                        });
                    }
                    if !read || !keep_edit || dns.config.is_none() {
                        dns.error = (config.invalid && before == dns.draft).then_some(INVALID);
                    }
                    dns.config = Some(config);
                    if enabling {
                        view.show_dns_editor();
                    }
                } else {
                    dns.error = Some(FAILED);
                    dns.config = None;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn dns_input(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Changed { .. } if self.dns.draft.is_some() => {
                self.dns.draft = Some(input.read(cx).text().to_owned());
                self.dns.error = None;
                cx.notify();
            }
            InputEvent::Submit(_) => self.dns_action("save", cx),
            _ => {}
        }
    }
}

fn command(action: &str) -> Msg {
    Msg::Command(format!("{PREFIX}{action}").into())
}

pub(super) fn section(view: &SettingsWindowView, row: &'static rows::Row) -> AnyElement {
    let dns = &view.dns;
    let p = &view.look.p;
    let mut main = Row::new("secure-dns", p).title(row.title);
    let mut controls = Vec::new();
    if let Some(config) = &dns.config {
        let enabled = config.mode != Mode::Off;
        let description = if config.managed {
            "This setting is managed by your organization or parental controls."
        } else if view.system.webkit {
            "Applies to Chromium tabs in all profiles and private windows. WebKit and Ardia’s own requests use system DNS."
        } else {
            "Applies to Chromium tabs in all profiles and private windows. Ardia’s own requests use system DNS."
        };
        let emit = view.emit.clone();
        main = main.description(description).child(
            Toggle::new("toggle:secureDns", enabled, p)
                .label(row.title)
                .disabled(!dns.editable())
                .on_toggle(move |on, window, cx| {
                    emit.send(command(if on { "on" } else { "off" }), window, cx)
                }),
        );
        controls.push(main.into_any_element());
        if enabled {
            controls.push(provider_row(view, config));
            if let Some(typed) = &dns.draft {
                controls.push(address_row(view, config, typed));
            }
        }
    } else {
        controls.push(
            main.description(dns.error.unwrap_or("Loading…"))
                .when(!dns.busy, |r| {
                    r.child(
                        PushButton::new("retry-dns", "Try Again", p)
                            .on_click(view.emit.click(command("read"))),
                    )
                })
                .into_any_element(),
        );
    }
    panes::revealed_block(view, row, div().child(group(p, controls)))
}

fn provider_row(view: &SettingsWindowView, config: &Config) -> AnyElement {
    let custom = view.dns.draft.is_some() || config.custom();
    let (selected, label) = if custom {
        ("custom", "Custom")
    } else if config.mode == Mode::Automatic {
        ("automatic", "Automatic")
    } else {
        let name = config.provider().map_or("Custom", |p| p.name.as_str());
        (name, name)
    };
    let items = std::iter::once(("automatic", "Automatic"))
        .chain(
            config
                .providers
                .iter()
                .map(|p| (p.name.as_str(), p.name.as_str())),
        )
        .chain([("custom", "Custom")])
        .map(|(id, title)| panes::PopupItem {
            value: Some(id.to_owned().into()),
            label: title.to_owned().into(),
            checked: selected == id,
            verbatim: id == title,
            msgs: vec![command(id)],
        })
        .collect();
    let provider = panes::popup_sized(
        view,
        ("secureDnsProvider", "DNS provider"),
        label.to_owned(),
        150.,
        !view.dns.editable(),
        items,
        false,
    );
    Row::new("dns-provider", &view.look.p)
        .title("DNS provider")
        .when(!custom, |r| {
            r.description(if config.mode == Mode::Automatic {
                "Use your current provider. Lookups can fall back to unencrypted DNS."
            } else {
                STRICT
            })
        })
        .child(provider)
        .into_any_element()
}

fn address_row(view: &SettingsWindowView, config: &Config, typed: &str) -> AnyElement {
    let dns = &view.dns;
    let p = &view.look.p;
    let dirty = config.address != typed.trim() || !config.custom();
    let label = dns.error.unwrap_or(if dirty {
        "Save to use this address. Until then, your current setting stays in effect."
    } else {
        STRICT
    });
    let input = div()
        .flex()
        .items_center()
        .gap(px(space::M))
        .child(
            text_field(&dns.input, p, dns.error.is_some())
                .flex_1()
                .min_w_0(),
        )
        .child(
            PushButton::new("save-dns", "Save", p)
                .kind(ButtonKind::Primary)
                .disabled(!dns.editable() || !dirty || typed.trim().is_empty())
                .on_click(view.emit.click(command("save"))),
        );
    Row::new("dns-address", p)
        .title(LABEL)
        .description_element(div().mt(px(space::XS)).child(input).child(
            row_description(label, p).when(dns.error.is_some(), |d| d.text_color(p.destructive)),
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockUiHost;
    use crate::tests::support::{OpenWindow, send_settings_command, settings_window};
    use gpui::TestAppContext;
    use serde_json::json;

    const PRESET: &str = "https://resolver.example/dns-query{?dns}";
    const CUSTOM: &str = "https://dns.example/my-id";

    fn config(mode: &str, address: &str, managed: bool) -> serde_json::Value {
        json!({"mode":mode,"address":address,"managed":managed,"invalid":false,
            "providers":[{"name":"Example DNS","value":PRESET}]})
    }

    #[gpui::test]
    fn secure_dns_preserves_edits_made_while_choosing_a_provider(cx: &mut TestAppContext) {
        let host = MockUiHost::fresh();
        host.reply_to_settings("SecureDns", config("automatic", "", false));
        let handle = settings_window(cx, host.clone());
        cx.run_until_parked();
        handle.with_view(cx, |view, _, cx| view.reveal("general.secureDns", cx));
        let send = |cx: &mut TestAppContext, action: &str| {
            send_settings_command(cx, handle, &format!("{PREFIX}{action}"))
        };
        send(cx, "custom");
        host.hold_settings();
        send(cx, "Example DNS");
        cx.simulate_input(handle.into(), CUSTOM);
        handle.read_view(cx, |v, _| {
            assert!(v.dns.busy);
            assert_eq!(v.dns.draft.as_deref(), Some(CUSTOM));
        });
        host.answer_held_settings(0, Ok(config("secure", PRESET, false)));
        cx.run_until_parked();
        handle.read_view(cx, |v, cx| {
            assert_eq!(v.dns.config.as_ref().unwrap().address, PRESET);
            assert_eq!(v.dns.input.read(cx).text(), CUSTOM);
            assert!(v.dns.request("save").is_some());
        });
        send(cx, "automatic");
        host.answer_held_settings(0, Ok(config("automatic", "", false)));
        cx.run_until_parked();
        handle.read_view(cx, |v, _| assert!(v.dns.draft.is_none()));
    }

    #[gpui::test]
    fn secure_dns_preserves_custom_input_through_a_failed_refresh(cx: &mut TestAppContext) {
        let host = MockUiHost::fresh();
        host.reply_to_settings("SecureDns", config("automatic", "", false));
        let handle = settings_window(cx, host.clone());
        cx.run_until_parked();
        handle.with_view(cx, |view, _, cx| view.reveal("general.secureDns", cx));
        let send = |cx: &mut TestAppContext, action: &str| {
            send_settings_command(cx, handle, &format!("{PREFIX}{action}"))
        };
        send(cx, "custom");
        cx.simulate_input(handle.into(), CUSTOM);
        host.refuse_settings("SecureDns", "unavailable");
        send(cx, "read");
        handle.read_view(cx, |v, _| {
            assert_eq!(v.dns.error, Some(FAILED));
            assert!(!v.dns.editable());
            assert_eq!(v.dns.draft.as_deref(), Some(CUSTOM));
        });
        host.reply_to_settings("SecureDns", config("automatic", "", false));
        send(cx, "read");
        handle.read_view(cx, |v, cx| {
            assert_eq!(v.dns.input.read(cx).text(), CUSTOM);
            assert_eq!(v.dns.error, None);
            assert!(v.dns.request("save").is_some());
        });
        host.reply_to_settings("SecureDns", config("off", "", false));
        send(cx, "read");
        handle.read_view(cx, |v, _| assert!(v.dns.draft.is_none()));
    }

    #[gpui::test]
    fn secure_dns_requests_obey_mode_management_and_pending_writes(cx: &mut TestAppContext) {
        let mut editor = Editor::new(cx);
        for (mode, value) in [
            ("off", ""),
            ("automatic", ""),
            ("secure", PRESET),
            ("secure", CUSTOM),
        ] {
            for managed in [true, false] {
                for busy in [true, false] {
                    for draft in [None, Some("  "), Some(CUSTOM)] {
                        editor.config =
                            Some(serde_json::from_value(config(mode, value, managed)).unwrap());
                        editor.busy = busy;
                        editor.draft = draft.map(str::to_owned);
                        for action in [
                            "off",
                            "on",
                            "automatic",
                            "Example DNS",
                            "custom",
                            "save",
                            "missing",
                        ] {
                            let expected = match action {
                                _ if managed || busy => None,
                                "on" if mode == "off" => Some(DnsRequest::Automatic),
                                _ if mode == "off" => None,
                                "off" => Some(DnsRequest::Off),
                                "automatic" => Some(DnsRequest::Automatic),
                                "Example DNS" => {
                                    Some(DnsRequest::Secure(Secret(PRESET.to_owned())))
                                }
                                "save" if draft == Some(CUSTOM) && value != CUSTOM => {
                                    Some(DnsRequest::Secure(Secret(CUSTOM.to_owned())))
                                }
                                _ => None,
                            };
                            assert_eq!(editor.request(action), expected, "{mode} {action}");
                        }
                    }
                }
            }
        }
    }

    #[gpui::test]
    fn secure_dns_custom_edits_wait_for_save_and_survive_invalid_replies(cx: &mut TestAppContext) {
        let host = MockUiHost::fresh();
        host.reply_to_settings("SecureDns", config("automatic", "", false));
        let handle = settings_window(cx, host.clone());
        cx.run_until_parked();
        let send = |cx: &mut TestAppContext, action: &str| {
            send_settings_command(cx, handle, &format!("{PREFIX}{action}"))
        };
        let before = host.settings_calls();
        handle.with_view(cx, |view, _, cx| view.reveal("general.secureDns", cx));
        cx.run_until_parked();
        send(cx, "custom");
        handle.with_view(cx, |view, window, cx| {
            assert!(view.dns.input.read(cx).focus_handle(cx).is_focused(window));
        });
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), cx);
        visual.run_until_parked();
        let viewport = visual.debug_bounds("settings-content").unwrap();
        let block = visual.debug_bounds("setting:general.secureDns").unwrap();
        assert!(block.bottom() <= viewport.bottom());
        assert_eq!(host.settings_calls(), before);
        handle.with_view(cx, |v, _, _| {
            assert_eq!(v.dns.draft.as_deref(), Some(""));
            v.dns.draft = Some("http://bad.example".into());
        });
        let mut rejected = config("automatic", "", false);
        rejected["invalid"] = json!(true);
        host.reply_to_settings("SecureDns", rejected);
        send(cx, "save");
        handle.with_view(cx, |v, _, _| {
            assert_eq!(v.dns.error, Some(INVALID));
            assert_eq!(v.dns.draft.as_deref(), Some("http://bad.example"));
            v.dns.draft = Some(format!(" {CUSTOM} "));
        });
        host.reply_to_settings("SecureDns", config("secure", CUSTOM, false));
        send(cx, "save");
        let saved = SettingsCall::SecureDns(DnsRequest::Secure(Secret(CUSTOM.into())));
        assert!(saved.profile().is_none());
        assert!(!format!("{saved:?}").contains(CUSTOM));
        assert_eq!(host.settings_calls().last(), Some(&saved));
        handle.read_view(cx, |v, cx| {
            assert_eq!(v.dns.input.read(cx).text(), CUSTOM);
            assert_eq!(v.dns.error, None);
        });
        host.reply_to_settings("SecureDns", config("secure", PRESET, true));
        send(cx, "read");
        let before = host.settings_calls();
        send(cx, "off");
        send(cx, "custom");
        assert_eq!(host.settings_calls(), before);
        handle.read_view(cx, |v, _| assert_eq!(v.dns.draft, None));
    }
}
