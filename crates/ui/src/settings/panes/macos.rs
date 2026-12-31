use std::collections::HashMap;

use engine::macos::menu::{Menu, MenuContext, MenuItem, app_menu_bar};

use super::MenuLayout;
use crate::settings::shortcut_rows::listed_per_variant;

pub(super) fn build_menu_paths() -> MenuLayout {
    fn shortcut_id(id: &str, arg: Option<&str>) -> String {
        match (id, arg) {
            ("quit", _) => "std:quit:".to_owned(),
            (id, Some(arg)) if listed_per_variant(id) => format!("{id}:{arg}"),
            _ => id.to_owned(),
        }
    }

    fn walk(
        menu: &Menu,
        hidden: bool,
        path: &mut Vec<String>,
        out: &mut HashMap<String, Vec<String>>,
    ) {
        path.push(menu.title.clone());
        for item in &menu.items {
            match item {
                MenuItem::Command(command)
                    if (command.hidden == hidden && command.arg.is_none())
                        || (!hidden && listed_per_variant(&command.command)) =>
                {
                    let id = shortcut_id(&command.command, command.arg.as_deref());
                    out.entry(id).or_insert_with(|| path.clone());
                }
                MenuItem::Standard(standard)
                    if !hidden && !standard.hidden && !standard.alternate =>
                {
                    out.entry(format!("std:{}", standard.action))
                        .or_insert_with(|| path.clone());
                }
                MenuItem::Submenu(menu) => walk(menu, hidden, path, out),
                _ => {}
            }
        }
        path.pop();
    }
    let bar = app_menu_bar(&MenuContext {
        app_name: "Ardia".to_owned(),
        ..MenuContext::default()
    });
    let mut out = HashMap::new();
    for hidden in [false, true] {
        for menu in &bar.menus {
            walk(menu, hidden, &mut Vec::new(), &mut out);
        }
    }
    let order = bar.menus.iter().map(|menu| menu.title.clone()).collect();
    let mut positions = HashMap::new();
    fn standards(items: &[MenuItem], positions: &mut HashMap<String, usize>, at: &mut usize) {
        for item in items {
            match item {
                MenuItem::Command(command) => {
                    let id = shortcut_id(&command.command, command.arg.as_deref());
                    positions.entry(id).or_insert(*at);
                    *at += 1;
                }
                MenuItem::Standard(standard) => {
                    positions
                        .entry(format!("std:{}", standard.action))
                        .or_insert(*at);
                    *at += 1;
                }
                MenuItem::Submenu(menu) => standards(&menu.items, positions, at),
                MenuItem::Held(_) | MenuItem::Separator => {}
            }
        }
    }
    let mut at = 0;
    for menu in &bar.menus {
        standards(&menu.items, &mut positions, &mut at);
    }
    (out, order, positions)
}
