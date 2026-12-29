use std::cell::RefCell;
use std::sync::Arc;

use state::actions::{Action, NewTab};
use state::{BrowserState, TabId};

use super::{Broken, Invariant, Lab, LabOptions, Scenario, expect_only, explore};

pub(super) struct StoreRun {
    base: RefCell<Option<Arc<BrowserState>>>,
    user_tab: RefCell<Option<TabId>>,
    retries: RefCell<usize>,
}

fn sync_reads(lab: &Lab) {
    let base = lab.app.store().snapshot();
    lab.add_worker("sync installs its edit", move |lab| {
        let mut base = base;
        for _ in 0..3 {
            let mut next = (*base).clone();
            let settings = Arc::make_mut(&mut next.settings);
            settings.show_cli_pill = !settings.show_cli_pill;
            if lab
                .app
                .store()
                .replace_settled_if_current(&base, next)
                .is_ok()
            {
                return;
            }
            base = lab.app.store().snapshot();
        }
    });
}

fn store_start() -> (Lab, StoreRun) {
    let lab = Lab::new(LabOptions::default());
    lab.add_worker("sync reads the store", sync_reads);
    (
        lab,
        StoreRun {
            base: RefCell::new(None),
            user_tab: RefCell::new(None),
            retries: RefCell::new(0),
        },
    )
}

fn store_compare_replace() -> Scenario<StoreRun> {
    Scenario {
        name: "store.rs compare and replace",
        start: store_start,
        injections: vec![("user opens a tab", |lab, run| {
            let window = lab.main_window();
            let tab = lab
                .app
                .dispatch_action(Action::NewTab {
                    window,
                    tab: NewTab {
                        url: Some("https://kept.race.example/".into()),
                        ..NewTab::default()
                    },
                })
                .ok()
                .and_then(|outcome| outcome.tab);
            *run.user_tab.borrow_mut() = tab;
        })],
        max_injections: 1,
        cancels: false,
        check: |lab, run, at_end| {
            let _ = (&run.base, &run.retries);
            match run.user_tab.borrow().as_ref() {
                Some(tab) if at_end && lab.state().tab(tab.as_str()).is_none() => {
                    vec![Broken::new(
                        Invariant::StoreWriteKept,
                        format!("the user's new tab {tab} was replaced away"),
                    )]
                }
                _ => Vec::new(),
            }
        },
    }
}

#[test]
fn class4_store_compare_and_replace() {
    let report = explore(&store_compare_replace());
    expect_only(&report, &[]);
}
