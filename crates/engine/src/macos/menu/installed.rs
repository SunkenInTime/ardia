use std::ffi::c_char;

use serde::Serialize;

use super::{MenuBar, MenuItem};
use crate::error::{EngineError, EngineResult};
use crate::macos::{call_json, ensure_bridge_host, ffi};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ItemEnabled {
    pub menu: Vec<String>,
    pub command: String,
    pub arg: Option<String>,
    pub every: bool,
    pub enabled: bool,
}

const SAME_FOR_EVERY_ARG: &[&str] = &["openBookmark", "addFolderToSidebar", "restoreArcFolders"];

pub fn set_items_enabled(items: &[ItemEnabled]) -> EngineResult<()> {
    call_json(
        |json: *const c_char, _| unsafe { ffi::ardia_bridge_menu_set_enabled(json) },
        &serde_json::json!({ "items": items }),
        false,
        || EngineError::NotStarted,
    )
    .map(|_| ())
}

impl MenuBar {
    pub fn install(&self) -> EngineResult<()> {
        ensure_bridge_host()?;
        call_json(
            |json: *const c_char, _| unsafe { ffi::ardia_bridge_menu_install(json) },
            self,
            false,
            || EngineError::NotStarted,
        )
        .map(|_| ())
    }

    pub fn command_places(&self) -> Vec<ItemEnabled> {
        fn walk(items: &[MenuItem], at: &[String], out: &mut Vec<ItemEnabled>) {
            for item in items {
                match item {
                    MenuItem::Command(c) if c.command != "noop" => {
                        let every = SAME_FOR_EVERY_ARG.contains(&c.command.as_str());
                        let menu = if every { &at[..1] } else { at };
                        let listed = |place: &ItemEnabled| {
                            place.every && place.menu == menu && place.command == c.command
                        };
                        if !every || !out.iter().any(listed) {
                            out.push(ItemEnabled {
                                menu: menu.to_vec(),
                                command: c.command.clone(),
                                arg: c.arg.clone().filter(|_| !every),
                                every,
                                enabled: c.enabled,
                            });
                        }
                    }
                    MenuItem::Submenu(menu) => {
                        let inside = [at, std::slice::from_ref(&menu.title)].concat();
                        walk(&menu.items, &inside, out);
                    }
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        for menu in &self.menus {
            walk(&menu.items, std::slice::from_ref(&menu.title), &mut out);
        }
        out
    }
}
