use state::Action;
use state::WindowId;
use state::windows::WindowKind;

use super::{Lab, LabOptions};

fn tab_book_sizes(lab: &Lab) -> [usize; 4] {
    let bridge = lab.app.bridge.lock();
    [
        bridge.tab_runtime.len(),
        bridge.site.tab_count(),
        bridge.typed_redirects.len(),
        bridge.new_tab_pages.override_tab_count(),
    ]
}

fn window_book_sizes(lab: &Lab) -> [usize; 3] {
    let bridge = lab.app.bridge.lock();
    [
        bridge.toolbar_snapshots.len(),
        bridge.snapshots_pending.len(),
        bridge.pin_dialogs.len(),
    ]
}

#[test]
fn closing_a_hundred_tabs_returns_every_tab_keyed_book_to_its_baseline() {
    let lab = Lab::new(LabOptions::default());
    lab.settle();
    let baseline = tab_book_sizes(&lab);
    let tabs: Vec<_> = (0..100)
        .map(|i| lab.open(&format!("https://site{i}.example/")))
        .collect();
    {
        let mut bridge = lab.app.bridge.lock();
        for tab in &tabs {
            let runtime = bridge.runtime_mut(tab);
            runtime.media_access = Some(Default::default());
            runtime.scrolled_down = true;
            runtime.back_to_new_tab = true;
            runtime.new_tab_shown = Some(Default::default());
            runtime.replace_note = Some(ui::host::ReplaceNote {
                text: String::new(),
                error: false,
                at_ms: 0,
            });
            runtime.action_states = Some(Default::default());
            bridge.new_tab_pages.note_opened(
                tab,
                &state::new_tab_extensions::NewTabChoice {
                    url: Some(
                        "chrome-extension://abcdefghijklmnopabcdefghijklmnop/newtab.html".into(),
                    ),
                    via: Some(state::new_tab_extensions::NewTabVia::Override),
                    waits: false,
                },
            );
        }
    }
    for tab in &tabs {
        lab.app.note_typed_intent(tab, "https://typed.example/");
    }
    assert_eq!(lab.app.bridge.lock().typed_redirects.len(), 100);
    for tab in &tabs {
        lab.close(tab);
    }
    lab.settle();
    lab.app.mark_dirty();
    lab.settle();
    assert_eq!(tab_book_sizes(&lab), baseline);
}

#[test]
fn closing_a_hundred_windows_returns_every_window_keyed_book_to_its_baseline() {
    let lab = Lab::new(LabOptions::default());
    lab.settle();
    let baseline = window_book_sizes(&lab);
    let windows: Vec<WindowId> = (0..100)
        .map(|_| {
            lab.app
                .dispatch_action(Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: None,
                    url: Some("https://a.example/".into()),
                    frame: None,
                })
                .expect("a window")
                .window
                .expect("its id")
        })
        .collect();
    lab.settle();
    {
        let mut bridge = lab.app.bridge.lock();
        for window in &windows {
            bridge
                .toolbar_snapshots
                .insert(window.clone(), (None, Default::default()));
            bridge.snapshots_pending.insert(window.clone());
            bridge.pin_dialogs.insert(window.clone());
        }
    }
    for window in &windows {
        let _ = lab.app.dispatch_action(Action::CloseWindow {
            window: window.clone(),
        });
    }
    lab.settle();
    assert_eq!(window_book_sizes(&lab), baseline);
}
