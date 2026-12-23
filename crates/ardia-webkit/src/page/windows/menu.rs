use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use ardia_state::TabId;
use webview2_com::ContextMenuRequestedEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::POINT;
use windows::core::Interface as _;

use super::{Page, WebKitEvent, flag, text};
use crate::context_menu::{MediaKind, MenuAsk, PageAction, Target};

struct Waiting {
    tab: TabId,
    args: ICoreWebView2ContextMenuRequestedEventArgs,
    later: ICoreWebView2Deferral,
    commands: HashMap<String, (i32, bool)>,
}

thread_local! {
    static WAITING: RefCell<HashMap<u64, Waiting>> = RefCell::default();
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

const SPELLING: &str = "spellcheck";
const SPELLING_WAIT_MS: u32 = 300;

const NATIVE: [(&str, &str); 9] = [
    ("saveLinkAs", "DownloadLinkedFile"),
    ("saveImageAs", "DownloadImage"),
    ("copyImage", "CopyImage"),
    ("saveMediaAs", "DownloadMedia"),
    ("pictureInPicture", "TogglePictureInPicture"),
    ("copy", "Copy"),
    ("copyLinkToHighlight", "CopyLinkWithHighlight"),
    ("paste", "Paste"),
    ("inspectElement", "InspectElement"),
];

pub fn native_command(id: &str) -> Option<&'static str> {
    NATIVE
        .iter()
        .find(|(_, native)| *native == id)
        .map(|(command, _)| *command)
}

pub fn responder_command(selector: &str) -> Option<&'static str> {
    Some(match selector {
        "orderFrontCharacterPalette:" => "emoji",
        "undo:" => "undo",
        "redo:" => "redo",
        "cut:" => "cut",
        "copy:" => "copy",
        "paste:" => "paste",
        "pasteAsPlainText:" => "pasteAndMatchStyle",
        "selectAll:" => "selectAll",
        _ => return None,
    })
}

pub fn action_command(action: PageAction) -> &'static str {
    match action {
        PageAction::ToggleLoop => "loop",
        PageAction::ToggleControls => "showAllControls",
        PageAction::CopyVideoFrame => "copyVideoFrame",
        PageAction::SaveVideoFrame => "saveVideoFrameAs",
        PageAction::Print => "print",
    }
}

pub(super) unsafe fn listen(page: &Rc<Page>, web: &ICoreWebView2) -> windows::core::Result<()> {
    let web = web.cast::<ICoreWebView2_11>()?;
    let me = Rc::downgrade(page);
    let mut token = 0i64;
    unsafe {
        web.add_ContextMenuRequested(
            &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                let (Some(page), Some(args)) = (me.upgrade(), args) else {
                    return Ok(());
                };
                let later = args.GetDeferral()?;
                args.SetHandled(true)?;
                ask_with_spelling(Rc::downgrade(&page), args, later);
                Ok(())
            })),
            &mut token,
        )
    }
}

fn collect(
    items: &ICoreWebView2ContextMenuItemCollection,
    commands: &mut HashMap<String, (i32, bool)>,
    checked: &mut Vec<String>,
    spelling: &mut bool,
) -> windows::core::Result<()> {
    let mut count = 0;
    unsafe {
        items.Count(&mut count)?;
        for at in 0..count {
            let item = items.GetValueAtIndex(at)?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
            item.Kind(&mut kind)?;
            if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
                continue;
            }
            if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU {
                continue;
            }
            let name = text(|out| item.Name(out));
            let mut command = 0;
            item.CommandId(&mut command)?;
            if flag(|out| item.IsChecked(out)) {
                checked.push(name.clone());
            }
            if name.to_ascii_lowercase().starts_with(SPELLING) {
                *spelling = true;
                continue;
            }
            commands.insert(name, (command, flag(|out| item.IsEnabled(out))));
        }
    }
    Ok(())
}

fn in_main_frame(over: &ICoreWebView2ContextMenuTarget) -> bool {
    let frame = text(|out| unsafe { over.FrameUri(out) });
    let page = text(|out| unsafe { over.PageUri(out) });
    frame.is_empty() || frame == page
}

fn misspelled(args: &ICoreWebView2ContextMenuRequestedEventArgs) -> Option<String> {
    let mut spelling = false;
    unsafe {
        let over = args.ContextMenuTarget().ok()?;
        if !flag(|out| over.IsEditable(out)) || !in_main_frame(&over) {
            return None;
        }
        collect(
            &args.MenuItems().ok()?,
            &mut HashMap::new(),
            &mut Vec::new(),
            &mut spelling,
        )
        .ok()?;
        spelling
            .then(|| super::spelling::one_word(&text(|out| over.SelectionText(out))))
            .flatten()
    }
}

fn ask_with_spelling(
    page: Weak<Page>,
    args: ICoreWebView2ContextMenuRequestedEventArgs,
    later: ICoreWebView2Deferral,
) {
    let word = misspelled(&args);
    let show = move |corrections: Vec<String>| {
        let shown = page
            .upgrade()
            .filter(|page| !page.closed.get())
            .is_some_and(|page| {
                page.menu_asked(args, later.clone(), corrections)
                    .is_ok_and(|shown| shown)
            });
        if !shown {
            let _ = unsafe { later.Complete() };
        }
    };
    let Some(word) = word else {
        return show(Vec::new());
    };
    let first = Rc::new(RefCell::new(Some(show)));
    let late = first.clone();
    super::jobs::off_the_main_thread(
        "edge-spelling",
        move || super::spelling::suggestions(&word),
        move |found| {
            let show = first.borrow_mut().take();
            if let Some(show) = show {
                show(found.unwrap_or_default());
            }
        },
    );
    super::jobs::after(SPELLING_WAIT_MS, move || {
        let show = late.borrow_mut().take();
        if let Some(show) = show {
            show(Vec::new());
        }
    });
}

impl Page {
    fn menu_asked(
        &self,
        args: ICoreWebView2ContextMenuRequestedEventArgs,
        later: ICoreWebView2Deferral,
        corrections: Vec<String>,
    ) -> windows::core::Result<bool> {
        let Some(tab) = self.tab.borrow().clone() else {
            return Ok(false);
        };
        let mut commands = HashMap::new();
        let mut checked = Vec::new();
        unsafe {
            collect(&args.MenuItems()?, &mut commands, &mut checked, &mut false)?;
            let over = args.ContextMenuTarget()?;
            let mut at = POINT::default();
            args.Location(&mut at)?;
            let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND::default();
            over.Kind(&mut kind)?;
            let some = |value: String| (!value.is_empty()).then_some(value);
            let source = some(text(|out| over.SourceUri(out)));
            let media_kind = match kind {
                COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO => Some(MediaKind::Video),
                COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_AUDIO => Some(MediaKind::Audio),
                _ => None,
            };
            let image = kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE;
            let allowed = |name: &str| commands.get(name).is_some_and(|(_, enabled)| *enabled);
            let present = |wanted: bool| {
                NATIVE
                    .iter()
                    .filter(|(command, _)| {
                        commands
                            .get(*command)
                            .is_some_and(|(_, enabled)| *enabled || !wanted)
                    })
                    .map(|(_, native)| (*native).to_owned())
                    .collect::<Vec<_>>()
            };
            let link = some(text(|out| over.LinkUri(out)));
            let main = in_main_frame(&over);
            let target = Target {
                link_text: text(|out| over.LinkText(out)),
                link_frame: (!main && link.is_some())
                    .then(|| text(|out| over.FrameUri(out)))
                    .and_then(some),
                link,
                image: source.clone().filter(|_| image),
                media: source.filter(|_| media_kind.is_some()),
                media_kind,
                media_loops: media_kind.map(|_| checked.iter().any(|name| name == "loop")),
                media_shows_controls: media_kind
                    .map(|_| checked.iter().any(|name| name == "showAllControls")),
                editable: flag(|out| over.IsEditable(out)),
                selection: text(|out| over.SelectionText(out)),
                page: some(self.source()),
                page_title: self
                    .live()
                    .map(|live| text(|out| live.web.DocumentTitle(out)))
                    .unwrap_or_default(),
                point: (f64::from(at.x), f64::from(at.y)),
                can_go_back: self
                    .live()
                    .is_some_and(|live| flag(|out| live.web.CanGoBack(out))),
                can_go_forward: self
                    .live()
                    .is_some_and(|live| flag(|out| live.web.CanGoForward(out))),
                can_undo: allowed("undo"),
                can_redo: allowed("redo"),
                pasteable: allowed("paste"),
                native: present(false),
                native_enabled: present(true),
                ..Target::default()
            };
            let id = NEXT.get();
            NEXT.set(id + 1);
            let earlier: Vec<u64> = WAITING.with_borrow(|waiting| {
                waiting
                    .iter()
                    .filter(|(_, asked)| asked.tab == tab)
                    .map(|(id, _)| *id)
                    .collect()
            });
            for stale in earlier {
                answer_menu(stale, None);
            }
            WAITING.with_borrow_mut(|waiting| {
                waiting.insert(
                    id,
                    Waiting {
                        tab,
                        args,
                        later,
                        commands,
                    },
                )
            });
            self.emit(WebKitEvent::MenuAsked(Box::new(MenuAsk {
                id,
                target,
                corrections,
            })));
        }
        Ok(true)
    }
}

pub fn offers(id: u64, command: &str) -> bool {
    WAITING.with_borrow(|waiting| {
        waiting
            .get(&id)
            .and_then(|asked| asked.commands.get(command))
            .is_some_and(|(_, enabled)| *enabled)
    })
}

pub fn lists(id: u64, command: &str) -> bool {
    WAITING.with_borrow(|waiting| {
        waiting
            .get(&id)
            .is_some_and(|asked| asked.commands.contains_key(command))
    })
}

pub fn answer_menu(id: u64, pick: Option<&str>) {
    let Some(asked) = WAITING.with_borrow_mut(|waiting| waiting.remove(&id)) else {
        return;
    };
    let command = pick.and_then(|name| asked.commands.get(name).map(|(command, _)| *command));
    unsafe {
        if let Some(command) = command {
            let _ = asked.args.SetSelectedCommandId(command);
        }
        let _ = asked.later.Complete();
    }
}

pub(super) fn forget(tab: &TabId) {
    let gone: Vec<u64> = WAITING.with_borrow(|waiting| {
        waiting
            .iter()
            .filter(|(_, asked)| asked.tab == *tab)
            .map(|(id, _)| *id)
            .collect()
    });
    for id in gone {
        answer_menu(id, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_the_shared_menu_hands_to_the_engine_has_an_edge_command() {
        use crate::context_menu::{Act, Entry, build};
        fn check(entries: &[Entry]) {
            for entry in entries {
                match entry {
                    Entry::Native { id, .. } => {
                        assert!(native_command(id).is_some(), "{id}");
                    }
                    Entry::Item {
                        act: Act::Page(action),
                        ..
                    } => assert!(!action_command(*action).is_empty()),
                    _ => {}
                }
            }
        }
        let native: Vec<String> = NATIVE.iter().map(|(_, id)| (*id).to_owned()).collect();
        for target in [
            Target {
                link: Some("https://a.com".into()),
                native: native.clone(),
                ..Target::default()
            },
            Target {
                image: Some("https://a.com/i.png".into()),
                native: native.clone(),
                ..Target::default()
            },
            Target {
                media_kind: Some(MediaKind::Video),
                native: native.clone(),
                ..Target::default()
            },
            Target {
                selection: "words".into(),
                native: native.clone(),
                ..Target::default()
            },
            Target {
                editable: true,
                native,
                ..Target::default()
            },
        ] {
            check(&build(&target));
        }
    }
}
