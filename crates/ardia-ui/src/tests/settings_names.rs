use gpui::accesskit::Role;
use gpui::{AnyWindowHandle, TestAppContext, WindowHandle};
use serde_json::json;

use super::a11y_scenes::{Node, tree};
use super::a11y_scenes_settings as scenes;
use super::support::{OpenWindow, default_profile, open_settings, send_settings_command as send};
use crate::primitives::a11y::pressable;
use crate::settings::SettingsWindowView;
use crate::settings::data::SettingsQuery;
use crate::settings::rows::Pane;

fn assert_named(screen: &str, nodes: &[Node]) {
    let buttons = nodes.iter().filter(|node| pressable(node.role));
    assert!(buttons.clone().count() > 0, "{screen} shows no controls");
    let nameless: Vec<_> = buttons.filter(|node| node.label.is_empty()).collect();
    assert!(
        nameless.is_empty(),
        "{screen} has controls without a name: {nameless:#?}"
    );
}

fn assert_says(screen: &str, nodes: &[Node], names: &[&str]) {
    assert_named(screen, nodes);
    for name in names {
        assert!(
            nodes
                .iter()
                .any(|node| node.role == Role::Button && node.label == *name),
            "{screen} has no {name:?} button"
        );
    }
}

fn shown(cx: &mut TestAppContext, handle: WindowHandle<SettingsWindowView>) -> Vec<Node> {
    let window: AnyWindowHandle = handle.into();
    tree(cx, window)
}

#[gpui::test]
fn every_control_in_every_settings_pane_has_a_name(cx: &mut TestAppContext) {
    for pane in Pane::ALL {
        let (_host, handle) = open_settings(cx);
        handle.with_view(cx, |view, _, cx| view.select(pane, cx));
        cx.run_until_parked();
        let names: &[&str] = match pane {
            Pane::Shortcuts => &["Filter shortcuts"],
            Pane::Profiles => &["Password manager"],
            _ => &[],
        };
        assert_says(pane.title(), &shown(cx, handle), names);
    }
}

#[gpui::test]
fn every_control_in_full_settings_panes_has_a_name(cx: &mut TestAppContext) {
    assert_named("General", &scenes::general_full(cx));
    assert_named("Appearance", &scenes::appearance_full(cx));
    assert_named("Profiles", &scenes::profiles_full(cx));
    assert_named("Automations", &scenes::automations_full(cx));
    assert_named("Plugins", &scenes::plugins_full(cx));
    assert_named("a plugin", &scenes::plugin_detail(cx));
}

#[gpui::test]
fn every_control_in_settings_sheets_has_a_name(cx: &mut TestAppContext) {
    let (_host, handle) = open_settings(cx);
    handle.with_view(cx, |view, window, cx| {
        view.open_clean_up_sheet(window, cx);
    });
    cx.run_until_parked();
    assert_says("Clean Up", &shown(cx, handle), &["Time unit"]);

    let (_host, handle) = open_settings(cx);
    send(cx, handle, "settings:sub:card:new");
    assert_says("Add Card", &shown(cx, handle), &["Month", "Year"]);

    let (_host, handle) = open_settings(cx);
    handle.with_view(cx, |view, window, cx| {
        crate::settings::automations::run(view, "automations:addRule", window, cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert_says(
        "Add Rule",
        &shown(cx, handle),
        &["From", "Links", "Open in", "As"],
    );
}

#[gpui::test]
fn every_control_on_site_and_extension_pages_has_a_name(cx: &mut TestAppContext) {
    let (host, handle) = open_settings(cx);
    let profile = default_profile(&host);
    host.set_settings_value(
        SettingsQuery::Site(profile.clone(), "https://maps.example".into()),
        json!({
            "location": {"value": "ask", "isDefault": true},
            "camera": {"value": "block", "isDefault": false},
        }),
    );
    host.set_settings_value(
        SettingsQuery::Extensions(profile),
        json!({"extensions": [{"id": "abc", "name": "Dark Reader", "version": "4.9", "enabled": true,
            "fromWebStore": true, "mayModify": true, "permissions": ["storage"],
            "siteAccess": "specificSites", "sites": ["https://maps.example/*"]}]}),
    );
    send(cx, handle, "settings:sub:open:site:https://maps.example");
    assert_says("a site", &shown(cx, handle), &["Location", "Camera"]);
    send(cx, handle, "settings:sub:open:extension:abc");
    assert_says("an extension", &shown(cx, handle), &["Site access"]);
}
