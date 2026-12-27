use std::collections::BTreeMap;
use std::time::Duration;

use ardia_engine::Rect;
use ardia_state::tabs::Tab;
use ardia_state::{TabId, WindowId};
use ardia_ui::msg::Msg;
use ardia_ui::popovers::context_menu::{MenuEntry, MenuItem};
use ardia_webkit::context_menu::{Act, Entry, MenuAsk, MenuCommand, OpenMode, build};
use ardia_webkit::page::{
    action_command, answer_menu, lists, native_command, offers, responder_command,
};
use gpui::SharedString;

use crate::control_scope::PerScope;
use crate::coordinator::{AppCoordinator, ShellEffect};

const PICK_GRACE: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq)]
enum Choice {
    Engine(&'static str),
    Correction(String),
    Edit(&'static str),
    App(MenuCommand),
    Search { text: String, engine: String },
    Copy(String),
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
enum Line {
    Item {
        title: String,
        choice: Choice,
        enabled: bool,
        checked: bool,
    },
    Group {
        title: String,
        lines: Vec<Line>,
    },
    Separator,
}

struct Open {
    tab: TabId,
    lines: Vec<Line>,
}

static OPEN: PerScope<BTreeMap<u64, Open>> = PerScope::new();

fn with_open<R>(run: impl FnOnce(&mut BTreeMap<u64, Open>) -> R) -> R {
    OPEN.with(run)
}

fn engine_line(title: &str, command: Option<&'static str>, allowed: &dyn Fn(&str) -> bool) -> Line {
    Line::Item {
        title: title.to_owned(),
        enabled: command.is_some_and(allowed),
        choice: command.map_or(Choice::Nothing, Choice::Engine),
        checked: false,
    }
}

trait Offered {
    fn lists(&self, command: &str) -> bool;
    fn allows(&self, command: &str) -> bool;
}

struct Asked(u64);

impl Offered for Asked {
    fn lists(&self, command: &str) -> bool {
        lists(self.0, command)
    }

    fn allows(&self, command: &str) -> bool {
        offers(self.0, command)
    }
}

fn edit_without_the_engine(command: &str) -> Option<&'static str> {
    match command {
        "undo" => Some("document.execCommand('undo')"),
        "redo" => Some("document.execCommand('redo')"),
        "selectAll" => Some("document.execCommand('selectAll')"),
        _ => None,
    }
}

fn line(entry: Entry, offered: &dyn Offered) -> Option<Line> {
    let allowed = &|command: &str| offered.allows(command);
    Some(match entry {
        Entry::Separator => Line::Separator,
        Entry::Submenu {
            title: "Writing Direction",
            ..
        } => return None,
        Entry::Item {
            act: Act::Page(action),
            ..
        } if !allowed(action_command(action)) => return None,
        Entry::Submenu { title, children } => Line::Group {
            title: title.to_owned(),
            lines: children
                .into_iter()
                .filter_map(|child| line(child, offered))
                .collect(),
        },
        Entry::Native { id, title, enabled } => {
            let command = native_command(id);
            let mut made = engine_line(title.unwrap_or(id), command, allowed);
            if let Line::Item { enabled: on, .. } = &mut made {
                *on &= enabled != Some(false);
            }
            made
        }
        Entry::Responder {
            title,
            selector,
            enabled,
        } => {
            let command = selector.to_str().ok().and_then(responder_command);
            let title = match title {
                "Emoji & Symbols" => "Emoji",
                "Paste and Match Style" => "Paste as Plain Text",
                other => other,
            };
            if let Some(missing) = command.filter(|command| !offered.lists(command)) {
                return Some(Line::Item {
                    title: title.to_owned(),
                    choice: Choice::Edit(edit_without_the_engine(missing)?),
                    enabled: true,
                    checked: false,
                });
            }
            let mut made = engine_line(title, command, allowed);
            if let Line::Item { enabled: on, .. } = &mut made {
                *on &= enabled;
            }
            made
        }
        Entry::Item {
            title,
            act,
            enabled,
            checked,
        } => {
            let (choice, enabled) = match act {
                Act::Command(MenuCommand::SavePage) => {
                    (Choice::Engine("saveAs"), enabled && allowed("saveAs"))
                }
                Act::Command(MenuCommand::Inspect) => {
                    (Choice::Engine("inspectElement"), allowed("inspectElement"))
                }
                Act::Command(command) => (Choice::App(command), enabled),
                Act::Page(action) => {
                    let command = action_command(action);
                    (Choice::Engine(command), enabled && allowed(command))
                }
                Act::Search { text, engine } => (Choice::Search { text, engine }, enabled),
                Act::CopyAddress(address) => {
                    let known = !address.is_empty();
                    (Choice::Copy(address), enabled && known)
                }
                Act::Nothing => (Choice::Nothing, false),
            };
            Line::Item {
                title,
                choice,
                enabled,
                checked: checked == Some(true),
            }
        }
    })
}

fn lines_for(ask: &MenuAsk, offered: &dyn Offered) -> Vec<Line> {
    let mut lines: Vec<Line> = ask
        .corrections
        .iter()
        .map(|correction| Line::Item {
            title: correction.clone(),
            choice: Choice::Correction(correction.clone()),
            enabled: true,
            checked: false,
        })
        .collect();
    if !lines.is_empty() {
        lines.push(Line::Separator);
    }
    for made in build(&ask.target)
        .into_iter()
        .filter_map(|entry| line(entry, offered))
    {
        let doubled =
            made == Line::Separator && lines.last().is_none_or(|last| *last == Line::Separator);
        if !doubled {
            lines.push(made);
        }
    }
    while lines.last() == Some(&Line::Separator) {
        lines.pop();
    }
    lines
}

fn entries(lines: &[Line], menu: u64, next: &mut usize) -> Vec<MenuEntry> {
    lines
        .iter()
        .map(|line| match line {
            Line::Separator => MenuEntry::Separator,
            Line::Group { title, lines } => MenuEntry::submenu(
                SharedString::from(format!("web-page:{title}")),
                title.clone(),
                None,
                entries(lines, menu, next),
            ),
            Line::Item {
                title,
                enabled,
                checked,
                ..
            } => {
                let item = *next;
                *next += 1;
                MenuItem::new(
                    SharedString::from(format!("web-page:{item}")),
                    title.clone(),
                )
                .verbatim()
                .enabled(*enabled)
                .checked(*checked)
                .msg(Msg::WebPageMenu { menu, item })
                .entry()
            }
        })
        .collect()
}

fn choice_at<'a>(lines: &'a [Line], wanted: usize, next: &mut usize) -> Option<&'a Choice> {
    for line in lines {
        match line {
            Line::Separator => {}
            Line::Group { lines, .. } => {
                if let Some(found) = choice_at(lines, wanted, next) {
                    return Some(found);
                }
            }
            Line::Item {
                choice, enabled, ..
            } => {
                let at = *next;
                *next += 1;
                if at == wanted {
                    return enabled.then_some(choice);
                }
            }
        }
    }
    None
}

impl AppCoordinator {
    pub(crate) fn webkit_page_slot(&self, window: &WindowId, tab: &TabId) -> Option<Rect> {
        self.bridge
            .lock()
            .page_slots
            .get(window)?
            .iter()
            .find(|(shown, _)| shown == tab)
            .map(|(_, slot)| *slot)
    }

    pub(crate) fn webkit_menu_asked(&self, listed: &Tab, mut ask: MenuAsk) {
        let state = self.store().snapshot();
        let engine = state.default_search_engine(&listed.profile_id);
        ask.target.search_engine = engine.name;
        ask.target.search_engine_id = engine.id;
        ask.target.can_go_back |= listed.live.can_go_back;
        let id = ask.id;
        let Some(slot) = self.webkit_page_slot(&listed.window_id, &listed.id) else {
            return answer_menu(id, None);
        };
        let lines = lines_for(&ask, &Asked(id));
        if self.config().background {
            log::info!(
                "page menu in Edge: {}",
                lines
                    .iter()
                    .filter_map(|line| match line {
                        Line::Item { title, enabled, .. } =>
                            Some(format!("{title}{}", if *enabled { "" } else { " (off)" })),
                        Line::Group { title, .. } => Some(format!("{title} >")),
                        Line::Separator => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
        }
        with_open(|open| {
            open.insert(
                id,
                Open {
                    tab: listed.id.clone(),
                    lines,
                },
            )
        });
        self.effect(ShellEffect::WebPageMenu {
            window: listed.window_id.clone(),
            tab: listed.id.clone(),
            menu: id,
            slot,
            at: ask.target.point,
        });
    }

    pub(crate) fn web_page_menu_entries(&self, menu: u64) -> Vec<MenuEntry> {
        with_open(|open| {
            open.get(&menu)
                .map(|shown| entries(&shown.lines, menu, &mut 0))
                .unwrap_or_default()
        })
    }

    pub(crate) fn pick_from_web_page_menu(&self, menu: u64, item: usize) {
        self.post(move |app| {
            let Some(shown) = with_open(|open| open.remove(&menu)) else {
                return;
            };
            let choice = choice_at(&shown.lines, item, &mut 0).cloned();
            let _ = crate::webkit::page::focus(&shown.tab);
            match &choice {
                Some(Choice::Engine(command)) => answer_menu(menu, Some(command)),
                _ => answer_menu(menu, None),
            }
            let state = app.store().snapshot();
            let Some(listed) = state.tab(shown.tab.as_str()) else {
                return;
            };
            match choice {
                Some(Choice::App(command)) => app.on_webkit_menu(listed, command),
                Some(Choice::Search { text, engine }) => app.on_webkit_menu(
                    listed,
                    MenuCommand::Search {
                        text,
                        engine,
                        mode: OpenMode::Foreground,
                    },
                ),
                Some(Choice::Correction(word)) => {
                    let code = format!(
                        "document.execCommand('insertText', false, {})",
                        serde_json::Value::from(word)
                    );
                    crate::webkit::services::run(&shown.tab, None, &code, None);
                }
                Some(Choice::Edit(code)) => {
                    crate::webkit::services::run(&shown.tab, None, code, None);
                }
                Some(Choice::Copy(address)) => app.effect(ShellEffect::Copy(address)),
                _ => {}
            }
        });
    }

    pub(crate) fn close_web_page_menu(&self, menu: u64) {
        crate::webkit::services::later(self, PICK_GRACE, move |_| {
            if let Some(shown) = with_open(|open| open.remove(&menu)) {
                answer_menu(menu, None);
                let _ = crate::webkit::page::focus(&shown.tab);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_webkit::context_menu::Target;

    struct All;

    impl Offered for All {
        fn lists(&self, _: &str) -> bool {
            true
        }

        fn allows(&self, _: &str) -> bool {
            true
        }
    }

    struct Without {
        off: &'static str,
        gone: &'static str,
    }

    impl Offered for Without {
        fn lists(&self, command: &str) -> bool {
            command != self.gone
        }

        fn allows(&self, command: &str) -> bool {
            command != self.off && command != self.gone
        }
    }

    fn ask(target: Target) -> MenuAsk {
        MenuAsk {
            id: 7,
            target,
            corrections: Vec::new(),
        }
    }

    fn titles(lines: &[Line]) -> Vec<&str> {
        lines
            .iter()
            .filter_map(|line| match line {
                Line::Item { title, .. } | Line::Group { title, .. } => Some(title.as_str()),
                Line::Separator => None,
            })
            .collect()
    }

    #[test]
    fn a_plain_page_offers_what_a_chromium_page_does() {
        let lines = lines_for(
            &ask(Target {
                page: Some("https://a.com/x".into()),
                native: vec!["InspectElement".into()],
                ..Target::default()
            }),
            &All,
        );
        assert_eq!(
            titles(&lines),
            [
                "Back",
                "Forward",
                "Reload",
                "Save As…",
                "Print…",
                "Share…",
                "View Page Source",
                "Inspect"
            ]
        );
    }

    #[test]
    fn a_text_field_starts_with_its_corrections_and_has_no_mac_only_items() {
        let mut asked = ask(Target {
            editable: true,
            pasteable: true,
            native: vec!["Paste".into()],
            ..Target::default()
        });
        asked.corrections = vec!["receive".into()];
        let lines = lines_for(
            &asked,
            &Without {
                off: "undo",
                gone: "emoji",
            },
        );
        let shown = titles(&lines);
        assert_eq!(shown[0], "receive");
        assert!(!shown.contains(&"Writing Direction"));
        assert!(shown.contains(&"Paste as Plain Text"));
        assert_eq!(
            choice_at(&lines, 0, &mut 0),
            Some(&Choice::Correction("receive".into()))
        );
        let undo = lines.iter().any(
            |line| matches!(line, Line::Item { title, enabled: false, .. } if title == "Undo"),
        );
        assert!(undo, "an item the page can't do is shown off");
        assert!(!shown.contains(&"Emoji"), "an item Edge lacks isn't shown");
        let short = lines_for(
            &asked,
            &Without {
                off: "",
                gone: "selectAll",
            },
        );
        let select = short.iter().any(|line| {
            matches!(line, Line::Item { title, enabled: true, choice: Choice::Edit(_), .. } if title == "Select All")
        });
        assert!(select, "an edit Edge lacks is done by the page");
    }

    #[test]
    fn every_drawn_item_picks_its_own_choice_even_in_a_submenu() {
        let lines = lines_for(
            &ask(Target {
                link: Some("https://a.com/x".into()),
                native: vec!["DownloadLinkedFile".into()],
                ..Target::default()
            }),
            &All,
        );
        fn walk(drawn: &[MenuEntry], lines: &[Line]) {
            for entry in drawn {
                match entry {
                    MenuEntry::Submenu(sub) => walk(&sub.children, lines),
                    MenuEntry::Item(item) if item.enabled => {
                        let [Msg::WebPageMenu { item: at, .. }] = item.msgs.as_slice() else {
                            panic!("{:?}", item.msgs);
                        };
                        assert!(choice_at(lines, *at, &mut 0).is_some(), "{}", item.title);
                    }
                    _ => {}
                }
            }
        }
        walk(&entries(&lines, 7, &mut 0), &lines);
        let copy = choice_at(&lines, 5, &mut 0);
        assert_eq!(copy, Some(&Choice::Copy("https://a.com/x".into())));
    }
}
