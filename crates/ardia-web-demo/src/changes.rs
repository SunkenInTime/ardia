use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use ardia_state::model::{Orientation, TabPin};
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::{CommandBarState, NewTabTarget, Popover};
use ardia_state::{Action, BrowserState, NewTab, PageUpdate, ProfilePatch, TabId, WindowId};
use ardia_theme::ProfileColor;
use ardia_ui::host::PendingUpdate;
use ardia_ui::{MockUiHost, UiHost};
use serde_json::Value;
use wasm_bindgen::prelude::*;

use crate::seed::{SITES, dress};

const UPDATE_BYTES: f64 = 196_000_000.0;

struct Stage {
    host: Arc<MockUiHost>,
    window: WindowId,
    opening: Arc<BrowserState>,
    scene: Option<Scene>,
}

struct Scene {
    source: String,
    before: Arc<BrowserState>,
    after: Vec<Value>,
    during: Vec<Value>,
    changed: bool,
}

thread_local! {
    static STAGE: RefCell<Option<Stage>> = const { RefCell::new(None) };
}

pub fn prepare(host: Arc<MockUiHost>, window: WindowId) {
    let opening = host.store().snapshot();
    STAGE.set(Some(Stage {
        host,
        window,
        opening,
        scene: None,
    }));
}

fn complain(message: String) {
    web_sys::console::error_1(&message.into());
}

fn steps(scene: &Value, key: &str) -> Vec<Value> {
    scene[key].as_array().cloned().unwrap_or_default()
}

fn text(step: &Value, key: &str) -> String {
    step[key].as_str().unwrap_or_default().to_owned()
}

fn popover(name: &str) -> Option<Popover> {
    Some(match name {
        "siteControls" => Popover::SiteControls,
        "downloads" => Popover::Downloads,
        "extensions" => Popover::Extensions,
        "share" => Popover::Share,
        "history" => Popover::History,
        "profileMenu" => Popover::ProfileMenu,
        "zoom" => Popover::Zoom,
        _ => return None,
    })
}

impl Stage {
    fn dispatch(&self, action: Action) -> Option<TabId> {
        match self.host.store().dispatch(action) {
            Ok(outcome) => outcome.tab,
            Err(error) => {
                complain(format!("{error:?}"));
                None
            }
        }
    }

    fn set(&self, key: &str, value: Value) {
        self.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set(key, value),
            from_sync: false,
        });
    }

    fn tab(&self, url: &str) -> Option<TabId> {
        let state = self.host.store().snapshot();
        let here = state
            .active_tab(self.window.as_str())
            .map(|tab| tab.profile_id.clone());
        let found = state
            .tabs
            .values()
            .filter(|tab| tab.url.contains(url))
            .max_by_key(|tab| here.as_ref() == Some(&tab.profile_id));
        if found.is_none() {
            complain(format!("no tab for {url}"));
        }
        found.map(|tab| tab.id.clone())
    }

    fn tabs(&self, step: &Value) -> Vec<TabId> {
        step["tabs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|url| self.tab(url.as_str()?))
            .collect()
    }

    fn open(&self, step: &Value) {
        let url = text(step, "url");
        let tab = self.dispatch(Action::NewTab {
            window: self.window.clone(),
            tab: NewTab {
                url: (!url.is_empty()).then(|| url.clone()),
                background: step["background"].as_bool().unwrap_or(false),
                pin: (step["pin"] == "tile").then_some(TabPin::TILE),
                after: step["after"].as_str().and_then(|url| self.tab(url)),
                ..Default::default()
            },
        });
        let Some(tab) = tab else { return };
        let icon = text(step, "icon");
        if let Some(site) = SITES.iter().find(|site| site.key == icon) {
            site.load(&self.host, tab.clone());
        }
        if let Some(title) = step["title"].as_str() {
            self.dispatch(Action::UpdatePage {
                tab,
                update: PageUpdate {
                    title: Some(title.into()),
                    loading: Some(false),
                    ..Default::default()
                },
            });
        }
    }

    fn icon(&self, step: &Value) {
        let Some(tab) = self.tab(&text(step, "tab")) else {
            return;
        };
        let picture = text(step, "png");
        let bytes = picture.split_once(',').and_then(|(_, encoded)| {
            let decoded = web_sys::window()?.atob(encoded).ok()?;
            Some(
                decoded
                    .chars()
                    .map(|byte| byte as u32 as u8)
                    .collect::<Vec<u8>>(),
            )
        });
        if let Some(bytes) = bytes {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            let key = format!("https://ardia.dev/icons/{:x}.png", hasher.finish());
            dress(&self.host, tab, &key, &bytes);
        }
    }

    fn profile(&self, step: &Value) {
        let state = self.host.store().snapshot();
        let Some(profile) = state
            .active_tab(self.window.as_str())
            .map(|tab| tab.profile_id.clone())
        else {
            return;
        };
        let wanted = text(step, "color");
        self.dispatch(Action::UpdateProfile {
            profile,
            patch: ProfilePatch {
                name: step["name"].as_str().map(Into::into),
                icon: step["icon"].as_str().map(|icon| Some(icon.into())),
                color: ProfileColor::from_key(&wanted),
                ..Default::default()
            },
        });
    }

    fn run(&self, step: &Value) {
        let window = self.window.clone();
        match step["do"].as_str().unwrap_or_default() {
            "set" => self.set(&text(step, "key"), step["value"].clone()),
            "open" => self.open(step),
            "icon" => self.icon(step),
            "profile" => self.profile(step),
            "close" => {
                self.dispatch(Action::CloseTabs {
                    tabs: self.tabs(step),
                    last_closes_window: false,
                });
            }
            "sleep" => {
                self.dispatch(Action::SleepTabs {
                    tabs: self.tabs(step),
                });
            }
            "activate" => {
                if let Some(tab) = self.tab(&text(step, "tab")) {
                    self.dispatch(Action::ActivateTab { tab });
                }
            }
            "pin" => {
                if let Some(tab) = self.tab(&text(step, "tab")) {
                    let pin = (step["as"] == "tile").then_some(TabPin::TILE);
                    self.dispatch(Action::SetPin { tab, pin });
                }
            }
            "group" => {
                self.dispatch(Action::GroupTabs {
                    tabs: self.tabs(step),
                    name: text(step, "name"),
                    pinned: false,
                });
            }
            "split" => {
                let tabs = self.tabs(step);
                self.dispatch(Action::RemoveFromGroups { tabs: tabs.clone() });
                let orientation = if step["stacked"] == true {
                    Orientation::Vertical
                } else {
                    Orientation::Horizontal
                };
                self.dispatch(Action::SplitTabs { tabs, orientation });
            }
            "commandBar" => {
                self.dispatch(Action::SetCommandBar {
                    window,
                    state: CommandBarState {
                        open: true,
                        initial_text: text(step, "text"),
                        new_tab: (step["newTab"] == true).then_some(NewTabTarget::List),
                        ..Default::default()
                    },
                });
            }
            "popover" => {
                self.dispatch(Action::SetPopover {
                    window,
                    popover: popover(&text(step, "name")),
                });
            }
            "download" => match serde_json::from_value(step["file"].clone()) {
                Ok(download) => {
                    self.dispatch(Action::UpsertDownload {
                        download: Box::new(download),
                    });
                }
                Err(error) => complain(error.to_string()),
            },
            "find" => {
                if let Some(tab) = self.tab(&text(step, "tab")) {
                    let find = ardia_state::tabs::FindState {
                        open: true,
                        query: text(step, "query"),
                        count: step["count"].as_u64().map(|count| count as u32),
                        active: 1,
                        replace: step["replace"] == true,
                    };
                    self.dispatch(Action::SetFind { tab, find });
                }
            }
            other => complain(format!("unknown step {other}")),
        }
    }

    fn scrub(&self, step: &Value, amount: f64) {
        match step["do"].as_str().unwrap_or_default() {
            "range" => {
                let from = step["from"].as_f64().unwrap_or_default();
                let to = step["to"].as_f64().unwrap_or_default();
                self.set(
                    &text(step, "key"),
                    (from + (to - from) * amount).round().into(),
                );
            }
            "update" => {
                let version = text(step, "version");
                let received = (UPDATE_BYTES * amount) as u64;
                self.host.set_pending_update(Some(if amount <= 0.0 {
                    PendingUpdate::available(version)
                } else {
                    PendingUpdate::downloading(version, received, Some(UPDATE_BYTES as u64))
                }));
            }
            other => complain(format!("unknown moving step {other}")),
        }
    }

    fn show(&mut self, source: &str, amount: f64) {
        if self
            .scene
            .as_ref()
            .is_none_or(|scene| scene.source != source)
        {
            let scene: Value = serde_json::from_str(source).unwrap_or_default();
            self.host.set_pending_update(None);
            self.host.store().replace((*self.opening).clone());
            for step in steps(&scene, "before") {
                self.run(&step);
            }
            self.scene = Some(Scene {
                source: source.to_owned(),
                before: self.host.store().snapshot(),
                after: steps(&scene, "after"),
                during: steps(&scene, "during"),
                changed: false,
            });
        }
        let Some(scene) = &self.scene else { return };
        for step in &scene.during {
            self.scrub(step, amount);
        }
        let after = amount >= 0.5;
        if scene.changed == after || scene.after.is_empty() {
            return;
        }
        if after {
            for step in &scene.after {
                self.run(step);
            }
        } else {
            self.host.store().replace((*scene.before).clone());
        }
        if let Some(scene) = &mut self.scene {
            scene.changed = after;
        }
    }
}

#[wasm_bindgen]
pub fn show_change(scene: &str, amount: f64) {
    STAGE.with_borrow_mut(|stage| {
        if let Some(stage) = stage {
            stage.show(scene, amount.clamp(0.0, 1.0));
        }
    });
}
