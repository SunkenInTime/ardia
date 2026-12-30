use gpui::{TestAppContext, point, px};
use state::model::{Orientation, TabPin};
use state::settings::{BookmarksBar, SettingsPatch};
use state::{Action, GroupId, TabId};

use super::support::{Browser, remove_default_containers, window_of};
use crate::icon_picker::symbols::{assert_draws_own_bundled_glyph, fallback_icon};
use crate::msg::{MenuTarget, Msg};
use crate::popovers::context_menu::{MenuEntry, find, titles};
use crate::popovers::menu_items::{
    GROUP_SYMBOLS, SIDEBAR_SYMBOLS, group_menu, multi_tab_menu, profile_menu, sidebar_menu,
    tab_or_selection, with_symbols,
};
use crate::primitives::icons::Icon;

fn tab_titles(browser: &Browser, tab: &TabId) -> Vec<String> {
    let state = browser.state();
    titles(&tab_or_selection(&state, &window_of(browser, &state), tab))
}

fn submenu_titles(entries: &[MenuEntry], path: &[&str]) -> Vec<String> {
    match find(entries, path) {
        Some(MenuEntry::Submenu(sub)) => titles(&sub.children),
        other => panic!("{path:?} is not a submenu: {other:?}"),
    }
}

#[gpui::test]
fn the_tab_menu_matches_the_old_sections(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    remove_default_containers(&browser, cx);
    let tab = browser.active();
    assert_eq!(
        tab_titles(&browser, &tab),
        [
            "Copy Link",
            "Duplicate",
            "Open in Split View",
            "Mute Tab",
            "Mute Site",
            "-",
            "Pin Tab",
            "Move to",
            "Bookmark Tab…",
            "-",
            "Customize",
            "Sleep Other Tabs",
            "-",
            "Close Tab",
            "Close Tabs",
        ]
    );
    match find(
        &tab_or_selection(
            &browser.state(),
            &window_of(&browser, &browser.state()),
            &tab,
        ),
        &["Sleep Other Tabs"],
    ) {
        Some(MenuEntry::Item(item)) => assert!(!item.enabled),
        other => panic!("sleep others: {other:?}"),
    }
    let state = browser.state();
    let entries = tab_or_selection(&state, &window_of(&browser, &state), &tab);
    assert_eq!(
        submenu_titles(&entries, &["Move to"]),
        ["Top Apps", "-", "New Group", "-", "Profile", "Window"]
    );
    let customize: &[&str] = if cfg!(target_os = "macos") {
        &["Rename…", "Change Icon…", "-", "Open in WebKit"]
    } else {
        &["Rename…", "Change Icon…"]
    };
    assert_eq!(submenu_titles(&entries, &["Customize"]), customize);
    assert_eq!(
        submenu_titles(&entries, &["Close Tabs"]),
        ["Close Other Tabs", "Close Tabs Below", "Close Tabs Above"]
    );
    match find(&entries, &["Close Tabs", "Close Other Tabs"]) {
        Some(MenuEntry::Item(item)) => assert!(!item.enabled),
        other => panic!("close others: {other:?}"),
    }
}

#[gpui::test]
fn a_top_app_offers_its_pinned_section_and_no_split(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.set_pin(cx, &tab, Some(TabPin::TILE));
    let list = tab_titles(&browser, &tab);
    assert!(list.contains(&"Unpin from Top Apps".to_owned()));
    assert!(!list.contains(&"Open in Split View".to_owned()));
    assert!(!list.contains(&"Sleep Other Tabs".to_owned()));
    assert!(!list.contains(&"Close Tab".to_owned()));
    let state = browser.state();
    let entries = tab_or_selection(&state, &window_of(&browser, &state), &tab);
    let moves = submenu_titles(&entries, &["Move to"]);
    assert!(moves[0].starts_with("Pinned in "), "{moves:?}");
}

#[gpui::test]
fn the_layout_menu_checks_auto_hide_while_the_window_hides_its_tabs(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    for layout in ["sidebar", "top"] {
        browser.patch(cx, SettingsPatch::new().set("tabLayout", layout));
        for hides in [false, true] {
            browser.act(cx, Action::SetAutoHideTabs { hides });
            let state = browser.state();
            let window = window_of(&browser, &state);
            let entries = crate::popovers::menu_items::browser_layout_items(&state, &window);
            let Some(MenuEntry::Item(item)) = find(&entries, &["Auto-Hide Tabs"]) else {
                panic!("the layout menu offers Auto-Hide Tabs");
            };
            assert_eq!(item.checked, hides, "{layout}");
        }
    }
}

#[gpui::test]
fn a_pinned_tabs_customize_menu_offers_reopen_at_pinned_url_and_toggles_its_own_choice(
    cx: &mut TestAppContext,
) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.set_pin(cx, &tab, Some(TabPin::TILE));
    let reopen = |browser: &Browser| {
        let state = browser.state();
        let entries = tab_or_selection(&state, &window_of(browser, &state), &tab);
        match find(&entries, &["Customize", "Reopen at Pinned URL"]) {
            Some(MenuEntry::Item(item)) => item.clone(),
            other => panic!("reopen item: {other:?}"),
        }
    };
    let item = reopen(&browser);
    assert!(item.checked, "on by default, from the setting");
    let Some(Msg::Store(toggle)) = item.msgs.first().cloned() else {
        panic!("the item toggles through the store: {:?}", item.msgs);
    };
    assert_eq!(toggle, Action::ToggleReopenAtPinnedUrl { tab: tab.clone() });
    browser.act(cx, toggle.clone());
    assert!(!reopen(&browser).checked, "the tab's own choice wins");
    browser.act(cx, toggle);
    assert!(
        reopen(&browser).checked,
        "a choice made from a stale menu still flips what is there now"
    );
}

#[gpui::test]
fn a_selection_gets_the_multi_tab_menu(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let first = browser.active();
    let second = browser.new_tab(cx, "https://example.org/b");
    browser.new_tab(cx, "https://example.net/c");
    browser.select_tabs(cx, vec![first.clone(), second.clone()]);
    assert_eq!(
        tab_titles(&browser, &second),
        [
            "Copy 2 Links",
            "Duplicate 2 Tabs",
            "-",
            "Pin 2 Tabs",
            "New Group with 2 Tabs",
            "Move to",
            "-",
            "Sleep Selected Tabs",
            "Sleep Other Tabs",
            "-",
            "Close 2 Tabs",
            "Close Other Tabs",
        ]
    );
    let state = browser.state();
    let entries = multi_tab_menu(&state, &window_of(&browser, &state), &[first, second]);
    match find(&entries, &["Copy 2 Links"]) {
        Some(MenuEntry::Item(item)) => {
            let alternate = item.alternate.as_ref().expect("markdown alternate");
            assert_eq!(&*alternate.title, "Copy 2 Links as Markdown");
            match &alternate.msgs[0] {
                Msg::Copy(text) => assert!(text.starts_with("- ["), "{text}"),
                other => panic!("{other:?}"),
            }
        }
        other => panic!("{other:?}"),
    }
}

#[gpui::test]
fn unpin_on_a_tab_in_a_nested_pinned_folder_moves_it_to_the_tab_list(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let outer = browser.new_tab(cx, "https://outer.example/");
    let inner = browser.new_tab(cx, "https://inner.example/");
    let tab = browser.new_tab(cx, "https://unpin.example/");
    browser.act(
        cx,
        Action::GroupTabs {
            tabs: vec![outer.clone(), inner.clone(), tab.clone()],
            name: "Parent".into(),
            pinned: true,
        },
    );
    let parent = browser.state().group_of(outer.as_str()).unwrap().id.clone();
    browser.act(
        cx,
        Action::GroupTabs {
            tabs: vec![inner.clone(), tab.clone()],
            name: "Child".into(),
            pinned: true,
        },
    );
    let state = browser.state();
    let child = state.group_of(tab.as_str()).unwrap().id.clone();
    assert_eq!(state.groups[&child].parent_id.as_ref(), Some(&parent));
    assert!(state.in_pinned_container(tab.as_str()));

    let entries = tab_or_selection(&state, &window_of(&browser, &state), &tab);
    let Some(MenuEntry::Item(item)) = find(&entries, &["Unpin"]) else {
        panic!("the tab offers Unpin");
    };
    assert!(item.enabled);
    let [Msg::Store(action)] = item.msgs.as_slice() else {
        panic!("Unpin sends one store action");
    };
    browser.act(cx, action.clone());

    let state = browser.state();
    assert!(state.tab(tab.as_str()).is_some());
    assert!(!state.in_pinned_container(tab.as_str()));
    assert!(state.group_of(tab.as_str()).is_none());
    assert_eq!(
        state.group_of(inner.as_str()).map(|g| &g.id),
        Some(&child),
        "its neighbour stays in the nested folder"
    );
    assert_eq!(state.groups[&parent].tab_ids, vec![outer, inner]);
}

#[gpui::test]
fn unpin_on_a_split_pane_in_a_pinned_folder_moves_the_split_to_the_tab_list(
    cx: &mut TestAppContext,
) {
    let browser = Browser::open(cx);
    let left = browser.new_tab(cx, "https://left.example/");
    let right = browser.new_tab(cx, "https://right.example/");
    let other = browser.new_tab(cx, "https://other.example/");
    browser.act(
        cx,
        Action::SplitTabs {
            tabs: vec![left.clone(), right.clone()],
            orientation: Orientation::Horizontal,
        },
    );
    browser.act(
        cx,
        Action::GroupTabs {
            tabs: vec![left.clone(), right.clone(), other.clone()],
            name: "Work".into(),
            pinned: true,
        },
    );
    let folder = browser.state().group_of(other.as_str()).unwrap().id.clone();

    let state = browser.state();
    let entries = tab_or_selection(&state, &window_of(&browser, &state), &right);
    let Some(MenuEntry::Item(item)) = find(&entries, &["Unpin"]) else {
        panic!("the pane offers Unpin");
    };
    let [Msg::Store(action)] = item.msgs.as_slice() else {
        panic!("Unpin sends one store action");
    };
    browser.act(cx, action.clone());

    let state = browser.state();
    for pane in [&left, &right] {
        assert!(!state.in_pinned_container(pane.as_str()));
        assert!(state.group_of(pane.as_str()).is_none());
    }
    assert!(state.split_of(right.as_str()).is_some());
    assert_eq!(state.groups[&folder].tab_ids, vec![other]);
}

#[gpui::test]
fn the_group_menu_matches_the_old_sections(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.create_group(cx, vec![tab.clone()], "Work");
    let state = browser.state();
    let group: GroupId = state.group_of(tab.as_str()).expect("grouped").id.clone();
    let entries = group_menu(&state, &window_of(&browser, &state), &group, false);
    assert_eq!(
        titles(&entries),
        [
            "New Tab in Group",
            "Rename…",
            "Copy All Links",
            "Duplicate Group",
            "-",
            "Pin Group",
            "Move to",
            "Customize",
            "Sort Tabs",
            "-",
            "Sleep Tabs",
            "Ungroup",
            "Close Group",
        ]
    );
    assert_eq!(
        submenu_titles(&entries, &["Customize"]),
        ["Add Icon…", "Color", "-", "New Nested Group"]
    );
    assert_eq!(
        submenu_titles(&entries, &["Customize", "Color"])[..4],
        ["None", "Neutral", "Match Site Color", "-"]
    );
}

#[gpui::test]
fn match_site_color_picks_the_group_colour_nearest_its_page(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.create_group(cx, vec![tab.clone()], "Work");
    let state = browser.state();
    let group: GroupId = state.group_of(tab.as_str()).expect("grouped").id.clone();
    let matched = |state: &state::BrowserState| {
        let entries = group_menu(state, &window_of(&browser, state), &group, false);
        let Some(crate::popovers::context_menu::MenuEntry::Submenu(customize)) =
            crate::popovers::context_menu::find(&entries, &["Customize"])
        else {
            panic!("no Customize menu");
        };
        let Some(crate::popovers::context_menu::MenuEntry::Item(item)) =
            crate::popovers::context_menu::find(
                &customize.children,
                &["Color", "Match Site Color"],
            )
        else {
            panic!("no Match Site Color item");
        };
        item.clone()
    };
    assert!(!matched(&state).enabled, "no site colour yet");
    browser.act(
        cx,
        Action::UpdatePage {
            tab,
            update: state::actions::PageUpdate {
                theme_color: Some(Some(theme::color::RgbaColor::hex(0x1DA1F2))),
                ..Default::default()
            },
        },
    );
    let item = matched(&browser.state());
    assert!(item.enabled);
    assert!(item.msgs.iter().any(|msg| matches!(
        msg,
        crate::msg::Msg::Store(Action::UpdateGroup { patch, .. })
            if patch.color == Some(Some(state::groups::GroupColor::Blue))
    )));
    use crate::popovers::menu_items::nearest_group_color;
    use state::groups::GroupColor;
    use theme::color::RgbaColor;
    assert_eq!(
        nearest_group_color(RgbaColor::hex(0xFF0000)),
        Some(GroupColor::Red)
    );
    assert_eq!(
        nearest_group_color(RgbaColor::hex(0x808080)),
        None,
        "grey has no hue"
    );
    assert_eq!(
        nearest_group_color(RgbaColor::hex(0x050505)),
        None,
        "too dark"
    );
}

#[gpui::test]
fn the_sidebar_and_profile_menus_match_the_old_ones(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    remove_default_containers(&browser, cx);
    let state = browser.state();
    let window = window_of(&browser, &state);
    let sidebar = sidebar_menu(&state, &window);
    assert_eq!(
        titles(&sidebar),
        [
            "New Tab",
            "New Tab in Split View",
            "Reopen Closed Tab",
            "-",
            "New Group",
            "New Live Folder",
            "Sort Tabs",
            "-",
            "Browser Layout",
            "-",
            "Close Duplicate Tabs",
            "Close All Tabs",
        ]
    );
    let layout = submenu_titles(&sidebar, &["Browser Layout"]);
    assert_eq!(
        layout[..3],
        ["Sidebar on Left", "Sidebar on Right", "Top Tab Bar"]
    );
    assert!(layout.contains(&"Minimalism Mode".to_owned()));
    assert_eq!(
        submenu_titles(&sidebar, &["New Live Folder"]),
        ["Pull Requests", "Documents"]
    );
    let profiles = titles(&profile_menu(&state, &window));
    assert_eq!(
        profiles[profiles.len() - 3..],
        ["-", "New Profile…", "Manage Profiles…"]
    );
}

#[gpui::test]
fn the_incognito_sidebar_menu_has_no_live_folder(cx: &mut TestAppContext) {
    let browser = Browser::open_kind(cx, state::windows::WindowKind::Incognito, |_| {});
    let state = browser.state();
    let window = window_of(&browser, &state);
    let sidebar = sidebar_menu(&state, &window);
    assert!(!titles(&sidebar).contains(&"New Live Folder".to_owned()));
}

fn pins(msg: &Msg) -> bool {
    let pins = |action: &Action| match action {
        Action::SetPin { pin, .. } | Action::PinTabs { pin, .. } => pin.is_some(),
        Action::UpdateGroup { patch, .. } => patch.pinned == Some(true),
        _ => false,
    };
    match msg {
        Msg::Store(action) => pins(action),
        Msg::Stores(actions) => actions.iter().any(pins),
        _ => false,
    }
}

fn pinning_items(entries: &[MenuEntry], out: &mut Vec<(String, bool)>) {
    for entry in entries {
        match entry {
            MenuEntry::Item(item) => {
                let alternates = std::iter::successors(Some(item), |i| i.alternate.as_deref());
                out.extend(
                    alternates
                        .filter(|i| i.msgs.iter().any(pins))
                        .map(|i| (i.key.to_string(), i.enabled)),
                );
            }
            MenuEntry::Submenu(sub) => pinning_items(&sub.children, out),
            _ => {}
        }
    }
}

#[gpui::test]
fn private_window_menus_show_every_pinning_item_disabled(cx: &mut TestAppContext) {
    let browser = Browser::open_kind(cx, state::windows::WindowKind::Incognito, |_| {});
    let first = browser.active();
    let second = browser.new_tab(cx, "https://example.org/b");
    let grouped = browser.new_tab(cx, "https://example.net/c");
    browser.create_group(cx, vec![grouped.clone()], "Work");
    let state = browser.state();
    let window = window_of(&browser, &state);
    let group = state
        .group_of(grouped.as_str())
        .expect("grouped")
        .id
        .clone();
    for (menu, expected) in [
        (
            tab_or_selection(&state, &window, &first),
            vec!["pinRow", "pinTile"],
        ),
        (
            multi_tab_menu(&state, &window, &[first.clone(), second]),
            vec!["pinRows", "pinTiles"],
        ),
        (group_menu(&state, &window, &group, false), vec!["pin"]),
    ] {
        let mut found = Vec::new();
        pinning_items(&menu, &mut found);
        let expected: Vec<_> = expected
            .into_iter()
            .map(|key| (key.to_owned(), false))
            .collect();
        assert_eq!(found, expected);
    }
}

#[gpui::test]
fn clicking_a_menu_item_runs_it_and_closes_the_menu(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    let before = browser.tab_count();
    browser.update(cx, |view, window, cx| {
        view.handle(
            Msg::Menu(Some((
                MenuTarget::Tab(tab.clone()),
                point(px(60.), px(80.)),
            ))),
            window,
            cx,
        )
    });
    browser.redraw(cx);
    assert!(browser.bounds(cx, "context-menu").is_some());
    browser.click(cx, "menu-duplicate");
    assert_eq!(browser.tab_count(), before + 1);
    assert!(browser.bounds(cx, "context-menu").is_none());
}

#[gpui::test]
fn commands_follow_the_old_handlers(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let first = browser.active();
    let second = browser.new_tab(cx, "https://example.org/b");
    let run = |cx: &mut TestAppContext, id: &'static str| {
        browser.update(cx, |view, window, cx| view.run_command(id, window, cx));
        cx.run_until_parked();
    };
    run(cx, "toggleBookmarksBar");
    assert_eq!(browser.state().settings.bookmarks_bar, BookmarksBar::Always);
    run(cx, "setBookmarksBar:never");
    assert_eq!(browser.state().settings.bookmarks_bar, BookmarksBar::Never);
    run(cx, "toggleMinimalism");
    assert!(browser.state().settings.minimalism_mode);
    let compact = browser.state().settings.compact_toolbar;
    run(cx, "toggleCompactToolbar");
    assert_eq!(browser.state().settings.compact_toolbar, compact);
    run(cx, "toggleMinimalism");
    let count = browser.tab_count();
    run(cx, "cleanUpTabs");
    assert_eq!(browser.tab_count(), count);
    browser.select_tabs(cx, vec![first.clone(), second.clone()]);
    run(cx, "closeTab");
    let state = browser.state();
    assert!(state.tab(first.as_str()).is_none() && state.tab(second.as_str()).is_none());
    assert!(
        state
            .window(browser.window.as_str())
            .is_none_or(|w| w.chrome.selection.is_empty())
    );
}

#[gpui::test]
fn prompt_buttons_send_the_answers_the_host_understands(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.act(
        cx,
        Action::SetPrompts {
            tab: tab.clone(),
            prompts: vec![state::tabs::SitePrompt::Autofill {
                kind: state::tabs::AutofillKind::Address,
            }],
        },
    );
    browser.redraw(cx);
    browser.click(cx, "autofill-fill");
    assert!(browser.host.calls().iter().any(|call| matches!(
        call,
        crate::mock::HostCall::Autofill {
            action: engine::AutofillPromptAction::Accept,
            ..
        }
    )));
    browser.act(
        cx,
        Action::SetPrompts {
            tab,
            prompts: vec![state::tabs::SitePrompt::SavePassword {
                origin: "https://login.example".into(),
                username: "ada".into(),
            }],
        },
    );
    browser.redraw(cx);
    browser.click(cx, "password-not-now");
    assert!(browser.host.calls().iter().any(|call| matches!(
        call,
        crate::mock::HostCall::Password {
            action: engine::PasswordPromptAction::Dismiss,
            ..
        }
    )));
}

#[gpui::test]
fn site_controls_show_more_in_a_native_menu(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.update(cx, |view, window, cx| {
        view.handle(
            Msg::TogglePopover(state::windows::Popover::SiteControls),
            window,
            cx,
        )
    });
    browser.redraw(cx);
    assert_eq!(
        browser.bounds(cx, "site-share").is_some(),
        state::commands::Command::Share.refusal().is_none()
    );
    assert!(browser.bounds(cx, "site-blocker").is_some());
    let more = browser.pick_from_menu(cx, "site-more", None);
    assert!(more.iter().any(|item| item.title == "Site Settings…"));
    assert!(
        browser.bounds(cx, "site-controls").is_some(),
        "the panel stays open under the menu"
    );
}

#[gpui::test]
fn the_group_move_menu_keeps_the_group_together(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.create_group(cx, vec![tab.clone()], "Work");
    let state = browser.state();
    let group: GroupId = state.group_of(tab.as_str()).expect("grouped").id.clone();
    let entries = group_menu(&state, &window_of(&browser, &state), &group, false);
    assert_eq!(
        submenu_titles(&entries, &["Move to"]),
        ["Profile", "Window", "Bookmarks Bar"]
    );
    match find(&entries, &["Move to", "Window", "New Window"]) {
        Some(MenuEntry::Item(item)) => assert_eq!(
            item.msgs,
            [Msg::MoveGroupToWindow {
                group: group.clone(),
                window: None
            }]
        ),
        other => panic!("{other:?}"),
    }
    match find(&entries, &["Move to", "Bookmarks Bar"]) {
        Some(MenuEntry::Item(item)) => {
            assert_eq!(item.msgs, [Msg::GroupToBookmarksBar(group)])
        }
        other => panic!("{other:?}"),
    }
}

#[gpui::test]
fn the_group_profile_menu_moves_the_whole_group(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.create_profile(cx, "Work", None);
    browser.create_group(cx, vec![tab.clone()], "Shared");
    let state = browser.state();
    let group: GroupId = state.group_of(tab.as_str()).expect("grouped").id.clone();
    let work = state.profile_order[1].clone();
    let entries = group_menu(&state, &window_of(&browser, &state), &group, false);
    for id in state.profile_order.iter() {
        let profile = state.profile(id.as_str()).unwrap();
        let Some(MenuEntry::Item(item)) = find(&entries, &["Move to", "Profile", &profile.name])
        else {
            panic!("missing profile {id}")
        };
        let accent = theme::profile_accent(profile.look());
        assert_eq!(
            item.swatch,
            Some(crate::primitives::theme_bridge::hsla(accent))
        );
    }
    match find(&entries, &["Move to", "Profile", "Work"]) {
        Some(MenuEntry::Item(item)) => assert_eq!(
            item.msgs,
            [Msg::Store(Action::MoveGroupToProfile {
                group,
                profile: work,
                background: false,
                place: None,
            })]
        ),
        other => panic!("{other:?}"),
    }
}

#[gpui::test]
fn an_open_reload_menu_follows_the_content_blocker(cx: &mut TestAppContext) {
    use crate::site::model::{BlockerStats, ContentBlockerView};
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.update(cx, |view, window, cx| {
        view.handle(
            Msg::Menu(Some((
                MenuTarget::Reload(tab.clone()),
                point(px(60.), px(80.)),
            ))),
            window,
            cx,
        )
    });
    browser.redraw(cx);
    assert!(browser.bounds(cx, "menu-blocking").is_some());
    browser.host.set_content_blocker(Some(ContentBlockerView {
        enabled: true,
        stats: BlockerStats {
            ready: true,
            enabled: true,
            ..BlockerStats::default()
        },
        ..ContentBlockerView::default()
    }));
    browser.redraw(cx);
    browser.click(cx, "menu-blocking");
    assert!(
        browser
            .host
            .calls()
            .iter()
            .any(|call| matches!(call, crate::mock::HostCall::SiteAnswer(..))),
        "the item turned on once the blocker became ready"
    );
}

#[gpui::test]
fn move_to_pinned_on_a_top_apps_tile_unpins_it(cx: &mut gpui::TestAppContext) {
    let browser = super::support::Browser::open(cx);
    let tab = browser.active();
    browser.act(
        cx,
        state::Action::SetPin {
            tab: tab.clone(),
            pin: Some(state::model::TabPin::TILE),
        },
    );
    browser.keys(cx, "alt-shift-cmd-d");
    assert_eq!(
        browser
            .state()
            .tab(tab.as_str())
            .and_then(|t| t.pin.clone()),
        None,
        "a tile is unpinned, not made a row"
    );
    browser.keys(cx, "alt-shift-cmd-d");
    assert!(
        browser
            .state()
            .tab(tab.as_str())
            .and_then(|t| t.pin.clone())
            .is_some_and(|pin| !pin.is_tile())
    );
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn holding_option_in_the_profiles_menu_opens_a_profile_in_a_new_window(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.create_profile(cx, "Work", Some(theme::ProfileColor::Green));
    let state = browser.state();
    let window = window_of(&browser, &state);
    let menu = profile_menu(&state, &window);
    let alternates: Vec<(String, Option<String>, Option<String>)> = state
        .profile_order
        .iter()
        .map(|id| {
            let name = state
                .profile(id.as_str())
                .map(|p| p.name.clone())
                .unwrap_or_default();
            let Some(MenuEntry::Item(item)) = find(&menu, &[name.as_str()]) else {
                panic!("no item for {name}");
            };
            let alternate = item.alternate.as_deref().expect("an Option alternate");
            let runs = alternate.msgs.iter().find_map(|msg| match msg {
                Msg::Command(id) => Some(id.to_string()),
                _ => None,
            });
            (
                alternate.title.to_string(),
                alternate.shortcut.clone(),
                runs,
            )
        })
        .collect();
    let ids: Vec<String> = state
        .profile_order
        .iter()
        .map(|id| id.to_string())
        .collect();
    assert_eq!(
        alternates,
        [
            (
                "Personal \u{2197}".to_owned(),
                Some("⌃⌥1".to_owned()),
                Some(format!("newWindow:{}", ids[0])),
            ),
            (
                "Work \u{2197}".to_owned(),
                Some("⌃⌥2".to_owned()),
                Some(format!("newWindow:{}", ids[1])),
            ),
        ]
    );
    let little = crate::popovers::menu_items::profile_switch_items(&state, &window, false);
    assert!(
        little
            .iter()
            .all(|entry| matches!(entry, MenuEntry::Item(item) if item.alternate.is_none())),
        "Little Ardia's profile menu has no new-window alternates, as before"
    );
}

#[gpui::test]
fn sleep_other_and_selected_tabs_target_live_background_tabs(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let active = browser.active();
    let other_a = browser.new_tab(cx, "https://example.org/a");
    let other_b = browser.new_tab(cx, "https://example.net/b");
    let pinned = browser.new_tab(cx, "https://example.com/pin");
    browser.set_pin(cx, &pinned, Some(TabPin::Row));
    browser.activate_tab(cx, &active);
    for (idx, tab) in [&active, &other_a, &other_b, &pinned].iter().enumerate() {
        browser.update_page(
            cx,
            tab,
            state::PageUpdate {
                engine_tab_id: Some(Some(format!("engine-{idx}"))),
                ..Default::default()
            },
        );
    }

    let sleep_targets = |entries: &[MenuEntry], title: &str| -> (bool, Vec<TabId>, bool) {
        let Some(MenuEntry::Item(item)) = find(entries, &[title]) else {
            panic!("{title} missing");
        };
        let targets = item
            .msgs
            .iter()
            .find_map(|msg| match msg {
                Msg::SleepFromMenu(tabs) => Some(tabs.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let clears = item.msgs.iter().any(|msg| {
            matches!(
                msg,
                Msg::Store(Action::SelectTabs { tabs, .. }) if tabs.is_empty()
            )
        });
        (item.enabled, targets, clears)
    };

    let state = browser.state();
    let window = window_of(&browser, &state);
    let single = tab_or_selection(&state, &window, &active);
    let (enabled, targets, _) = sleep_targets(&single, "Sleep Other Tabs");
    assert!(enabled);
    assert_eq!(targets, vec![other_a.clone(), other_b.clone()]);

    let selected = vec![active.clone(), other_a.clone(), pinned.clone()];
    let multi = multi_tab_menu(&state, &window, &selected);
    let (sel_enabled, sel_targets, sel_clears) = sleep_targets(&multi, "Sleep Selected Tabs");
    assert!(sel_enabled);
    assert!(sel_clears);
    assert_eq!(sel_targets, vec![other_a.clone(), pinned.clone()]);

    let (other_enabled, other_targets, other_clears) = sleep_targets(&multi, "Sleep Other Tabs");
    assert!(other_enabled);
    assert!(other_clears);
    assert_eq!(other_targets, vec![other_b.clone()]);

    browser.sleep_tabs(cx, vec![other_a, other_b, pinned]);
    let state = browser.state();
    let window = window_of(&browser, &state);
    assert!(
        !sleep_targets(
            &tab_or_selection(&state, &window, &active),
            "Sleep Other Tabs"
        )
        .0
    );
    let multi = multi_tab_menu(&state, &window, &selected);
    assert!(!sleep_targets(&multi, "Sleep Selected Tabs").0);
    assert!(!sleep_targets(&multi, "Sleep Other Tabs").0);
}

#[gpui::test]
fn a_private_tab_offers_sleep_in_either_engine(cx: &mut TestAppContext) {
    use state::model::PageEngine;
    use state::windows::WindowKind;
    let browser = Browser::open(cx);
    let open = |cx: &mut TestAppContext, url: &str, kind| {
        browser.act(
            cx,
            Action::OpenWindow {
                kind,
                profile: None,
                url: Some(url.into()),
                frame: None,
            },
        );
    };
    open(cx, "https://private.example/", WindowKind::Incognito);
    let state = browser.state();
    let window = state
        .windows
        .values()
        .find(|window| window.kind == WindowKind::Incognito)
        .expect("the private window")
        .id
        .clone();
    let hidden = state.windows[&window].active_tab().expect("a tab").clone();
    browser.act(
        cx,
        Action::NewTab {
            window: window.clone(),
            tab: state::actions::NewTab {
                url: Some("https://front.example/".into()),
                ..Default::default()
            },
        },
    );
    for engine in [PageEngine::Webkit, PageEngine::Chromium] {
        let loaded = (engine == PageEngine::Chromium).then(|| "1".to_owned());
        browser.act(
            cx,
            Action::SetEngine {
                tab: hidden.clone(),
                engine: Some(engine),
            },
        );
        browser.act(
            cx,
            Action::UpdatePage {
                tab: hidden.clone(),
                update: state::PageUpdate {
                    engine_tab_id: Some(loaded),
                    ..Default::default()
                },
            },
        );
        let state = browser.state();
        assert!(state.tabs[&hidden].is_incognito());
        let menu = tab_or_selection(&state, &state.windows[&window], &hidden);
        assert!(find(&menu, &["Sleep Tab"]).is_some(), "{engine:?}");
    }
}

#[gpui::test]
fn sleep_menus_reach_webkit_tabs_like_chromium_tabs(cx: &mut TestAppContext) {
    use state::model::PageEngine;
    let browser = Browser::open(cx);
    let active = browser.active();
    let first = browser.new_tab(cx, "https://webkit-a.example/");
    let second = browser.new_tab(cx, "https://webkit-b.example/");
    for tab in [&first, &second] {
        browser.act(
            cx,
            Action::SetEngine {
                tab: tab.clone(),
                engine: Some(PageEngine::Webkit),
            },
        );
    }
    browser.create_group(cx, vec![first.clone()], "Work");
    browser.activate_tab(cx, &active);

    let targets = |entries: &[MenuEntry], title: &str| -> Option<(bool, Vec<TabId>)> {
        let MenuEntry::Item(item) = find(entries, &[title])? else {
            panic!("{title} is no item");
        };
        let tabs = item.msgs.iter().find_map(|msg| match msg {
            Msg::SleepFromMenu(tabs) => Some(tabs.clone()),
            _ => None,
        });
        Some((item.enabled, tabs.expect("it sleeps tabs")))
    };
    let menus = |awake: &[&TabId]| {
        let state = browser.state();
        let window = window_of(&browser, &state);
        let group = state.group_of(first.as_str()).expect("grouped").id.clone();
        let among = |tabs: &[&TabId]| {
            let left: Vec<TabId> = tabs
                .iter()
                .filter(|tab| awake.contains(tab))
                .map(|tab| (*tab).clone())
                .collect();
            Some((!left.is_empty(), left))
        };
        let single = tab_or_selection(&state, &window, &active);
        assert_eq!(
            targets(&single, "Sleep Other Tabs"),
            among(&[&first, &second])
        );
        let selected = [active.clone(), first.clone()];
        let multi = multi_tab_menu(&state, &window, &selected);
        assert_eq!(targets(&multi, "Sleep Selected Tabs"), among(&[&first]));
        assert_eq!(targets(&multi, "Sleep Other Tabs"), among(&[&second]));
        let grouped = group_menu(&state, &window, &group, false);
        assert_eq!(targets(&grouped, "Sleep Tabs"), among(&[&first]));
        let own = tab_or_selection(&state, &window, &second);
        let sleeps = awake.contains(&&second);
        assert_eq!(
            targets(&own, "Sleep Tab"),
            sleeps.then(|| (true, vec![second.clone()]))
        );
    };
    let state = browser.state();
    for tab in [&first, &second] {
        assert_eq!(state.tabs[tab].live.engine_tab_id, None);
        assert!(state.tabs[tab].page.has_page());
    }
    menus(&[&first, &second]);
    browser.sleep_tabs(cx, vec![first.clone()]);
    menus(&[&second]);
    browser.sleep_tabs(cx, vec![second.clone()]);
    menus(&[]);
}

fn drawn_and_named_glyphs(
    entries: &[MenuEntry],
    out: &mut Vec<(String, Option<Icon>, Option<Icon>)>,
) {
    for entry in entries {
        match entry {
            MenuEntry::Item(item) => {
                if let Some(symbol) = &item.symbol {
                    out.push((symbol.to_string(), item.icon, fallback_icon(symbol)));
                }
            }
            MenuEntry::Submenu(sub) => {
                if let Some(symbol) = &sub.symbol {
                    out.push((symbol.to_string(), sub.icon, fallback_icon(symbol)));
                }
                drawn_and_named_glyphs(&sub.children, out);
            }
            _ => {}
        }
    }
}

#[test]
fn new_tab_and_new_group_symbols_draw_their_own_bundled_glyph() {
    for name in ["plus.app", "folder.badge.plus"] {
        assert!(SIDEBAR_SYMBOLS.iter().any(|(_, symbol)| *symbol == name));
        assert_draws_own_bundled_glyph(name);
    }
}

#[gpui::test]
fn off_macos_menu_rows_draw_the_bundled_glyph_their_symbol_names(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let first = browser.active();
    let second = browser.new_tab(cx, "https://example.org/b");
    browser.create_group(cx, vec![first.clone()], "Work");
    let state = browser.state();
    let window = window_of(&browser, &state);
    let group: GroupId = state.group_of(first.as_str()).expect("grouped").id.clone();
    let mut rows = Vec::new();
    drawn_and_named_glyphs(
        &with_symbols(sidebar_menu(&state, &window), SIDEBAR_SYMBOLS),
        &mut rows,
    );
    drawn_and_named_glyphs(
        &with_symbols(group_menu(&state, &window, &group, false), GROUP_SYMBOLS),
        &mut rows,
    );
    drawn_and_named_glyphs(&tab_or_selection(&state, &window, &first), &mut rows);
    drawn_and_named_glyphs(&tab_or_selection(&state, &window, &second), &mut rows);
    browser.select_tabs(cx, vec![first, second.clone()]);
    let state = browser.state();
    drawn_and_named_glyphs(
        &tab_or_selection(&state, &window_of(&browser, &state), &second),
        &mut rows,
    );
    for symbol in ["plus.app", "folder.badge.plus"] {
        assert!(
            rows.iter().any(|(name, _, _)| name == symbol),
            "no menu row names {symbol}"
        );
    }
    let mismatched: Vec<_> = rows
        .into_iter()
        .filter(|(_, drawn, named)| named.is_some() && drawn != named)
        .collect();
    assert!(mismatched.is_empty(), "{mismatched:?}");
}

#[gpui::test]
fn show_profiles_menu_opens_under_the_profile_button(cx: &mut TestAppContext) {
    for (side, layout) in [("left", "sidebar"), ("right", "sidebar"), ("left", "top")] {
        let browser = Browser::open_with(cx, |host| {
            crate::UiHost::dispatch(
                host,
                Action::CreateProfile {
                    name: "Markets".into(),
                    color: None,
                    icon: None,
                },
            );
        });
        browser.patch(
            cx,
            state::settings::SettingsPatch::new()
                .set("sidebarSide", side)
                .set("tabLayout", layout),
        );
        browser.redraw(cx);
        let button = browser.drawn(cx, "profile-indicator");
        browser.run(cx, "openProfileMenu");
        browser.redraw(cx);
        let menu = browser.drawn(cx, "context-menu");
        let case = format!("{side} sidebar, {layout} tabs");
        assert!(
            menu.top() >= button.bottom() && menu.top() <= button.bottom() + px(8.),
            "{case}: the menu {menu:?} hangs just below the profile button {button:?}"
        );
        assert!(
            menu.left() < button.right() && menu.right() > button.left(),
            "{case}: the menu {menu:?} sits under the profile button {button:?}"
        );
    }
}

fn choices(entries: &[MenuEntry]) -> Vec<(String, Vec<Msg>)> {
    let mut out = Vec::new();
    for entry in entries {
        match entry {
            MenuEntry::Item(item) => {
                let mut next = Some(item);
                while let Some(item) = next {
                    out.push((item.title.to_string(), item.msgs.clone()));
                    next = item.alternate.as_deref();
                }
            }
            MenuEntry::Submenu(sub) => out.extend(choices(&sub.children)),
            MenuEntry::Header(_) | MenuEntry::Separator => {}
        }
    }
    out
}

#[gpui::test]
fn every_choice_on_a_tab_out_of_view_names_that_tab(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let clicked = browser.active();
    let window = window_of(&browser, &browser.state()).id;
    browser.act(
        cx,
        Action::NewTab {
            window,
            tab: state::NewTab {
                url: Some("https://in-view.example/".into()),
                ..Default::default()
            },
        },
    );
    assert_ne!(browser.active(), clicked);
    for pin in [None, Some(TabPin::Row), Some(TabPin::TILE)] {
        browser.set_pin(cx, &clicked, pin.clone());
        let state = browser.state();
        let entries = tab_or_selection(&state, &window_of(&browser, &state), &clicked);
        for (title, msgs) in choices(&entries) {
            for msg in &msgs {
                let acts_on_the_tab_in_view = match msg {
                    Msg::Command(id) => id != "manageBookmarks" && !id.contains(clicked.as_str()),
                    Msg::Store(Action::OpenSplitPane { .. } | Action::ActivateTab { .. }) => true,
                    _ => false,
                };
                assert!(
                    !acts_on_the_tab_in_view,
                    "{title} ({pin:?}) relies on the tab in view: {msgs:?}"
                );
            }
        }
    }
}
