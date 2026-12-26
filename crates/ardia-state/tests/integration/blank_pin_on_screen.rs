use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, NewTab, PageUpdate};
use ardia_state::ids::{TabId, WindowId};
use ardia_state::model::{PageKind, TabPin};

const PAGE: &str = "https://found.example/page";

struct Blank {
    w: World,
    windows: [WindowId; 3],
    copies: [TabId; 3],
}

fn blank_pin_on_screen_in_three_windows(pin: TabPin) -> Blank {
    let mut w = World::new();
    let first = w.open();
    let tab = w
        .act(Action::NewTab {
            window: first.clone(),
            tab: NewTab::default(),
        })
        .tab
        .unwrap();
    w.set_pin(&tab, Some(pin));
    let windows = [first, w.open(), w.open()];
    let copies = windows.clone().map(|window| {
        let mut listed = w.state.windows[&window].tab_ids.iter();
        let copy = listed.find(|t| w.state.tabs[*t].pin_key() == tab.as_str());
        copy.expect("every window lists the pin").clone()
    });
    for copy in &copies {
        let tab = copy.clone();
        w.act(Action::ActivateTab { tab });
    }
    Blank { w, windows, copies }
}

impl Blank {
    fn load_in(&mut self, at: usize) {
        let tab = self.copies[at].clone();
        self.w.act(Action::Navigate {
            tab: tab.clone(),
            input: PAGE.into(),
        });
        self.w.act(Action::UpdatePage {
            tab,
            update: PageUpdate {
                url: Some(PAGE.into()),
                title: Some("Found".into()),
                ..PageUpdate::default()
            },
        });
        check_invariants(&self.w.state);
    }

    fn shown_in(&self, at: usize) -> &ardia_state::tabs::Tab {
        &self.w.state.tabs[&self.w.active(&self.windows[at])]
    }
}

#[test]
fn an_empty_pin_on_screen_becomes_a_picture_once_another_window_has_its_page() {
    for pin in [TabPin::Row, TabPin::TILE] {
        for at in 0..3 {
            let mut blank = blank_pin_on_screen_in_three_windows(pin.clone());
            blank.load_in(at);
            let holder = blank.copies[at].clone();
            for other in (0..3).filter(|other| *other != at) {
                let shown = blank.shown_in(other);
                assert_eq!(shown.url, PAGE, "{pin:?}, loaded in {at}, seen in {other}");
                assert_eq!(
                    shown.page.kind,
                    PageKind::Frozen {
                        holder: holder.clone()
                    },
                    "{pin:?}, loaded in {at}, seen in {other}"
                );
            }
        }
    }
}

#[test]
fn a_click_on_that_picture_brings_the_page_over() {
    for pin in [TabPin::Row, TabPin::TILE] {
        let mut blank = blank_pin_on_screen_in_three_windows(pin.clone());
        blank.load_in(0);
        let page = blank.copies[0].clone();
        for at in [1, 2, 0] {
            let tab = blank.w.active(&blank.windows[at]);
            blank.w.act(Action::ActivateTab { tab });
            check_invariants(&blank.w.state);
            for (n, window) in blank.windows.iter().enumerate() {
                let shown = &blank.w.state.tabs[&blank.w.active(window)];
                assert_eq!(shown.id == page, n == at, "{pin:?}, clicked in {at}");
                assert_eq!(shown.page.has_page(), n == at, "{pin:?}, clicked in {at}");
            }
        }
    }
}

#[test]
fn an_empty_pin_behind_another_tab_waits_until_it_is_opened() {
    let mut blank = blank_pin_on_screen_in_three_windows(TabPin::Row);
    let window = blank.windows[1].clone();
    blank.w.open_tab(&window, "https://rest.example/");
    blank.load_in(0);
    let hidden = blank.copies[1].clone();
    assert_eq!(blank.w.state.tabs[&hidden].page.kind, PageKind::Idle);
    blank.w.act(Action::ActivateTab { tab: hidden });
    check_invariants(&blank.w.state);
    assert_eq!(blank.shown_in(1).id, blank.copies[0]);
}
