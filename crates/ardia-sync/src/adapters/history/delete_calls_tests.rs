use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ardia_state::history::{HistoryEntry, page_key};
use ardia_state::{BrowserState, ProfileId};
use parking_lot::Mutex;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::ENGINE_BATCH;
use super::same_page_tests::{
    Device, START, STEP, all_redirects, closed_tab, redirects, type_redirect, with_closed_tabs,
};
use crate::adapters::data_engine::{DataEngine, install};
use crate::adapters::tests_support::MemoryTransport;
use crate::host::SyncHost;

const PAGES: usize = 130;
const PARTS_OF_THE_LONGEST: usize = 70;
const CALLS: usize = 4;
const SECOND: i64 = 1_000;

#[derive(Clone, Copy, Debug)]
enum Fate {
    Done,
    Refused,
    Unanswered,
}

const FATES: [Fate; 3] = [Fate::Done, Fate::Refused, Fate::Unanswered];

#[derive(Default)]
struct Rows {
    kept: Mutex<BTreeSet<String>>,
    reported: Mutex<Vec<String>>,
    fates: Mutex<VecDeque<Fate>>,
    host: Mutex<Option<SyncHost>>,
    delete_calls: AtomicUsize,
}

impl Rows {
    fn close_a_tab_and_type_a_redirect_to(&self, url: &str) {
        let host = self.host.lock().clone().unwrap();
        let call = self.delete_calls.fetch_add(1, Ordering::Relaxed);
        let typed = format!("https://typed-{call}.example/");
        host.update_state(|state| {
            let mut next = state.clone();
            let closed = Arc::make_mut(&mut next.closed);
            closed.tabs.push(closed_tab(url));
            type_redirect(&mut next, &typed, url);
            (Some(next), ())
        });
    }
}

impl DataEngine for Rows {
    fn call(&self, _profile: &ProfileId, name: &str, args: Value) -> Option<Value> {
        if name == "ac_history_add" {
            let pages = args["pages"].as_array().unwrap().iter();
            let added = pages.map(|page| page["u"].as_str().unwrap().to_owned());
            self.kept.lock().extend(added);
        }
        if name == "ac_history_delete_urls" {
            let urls: Vec<&str> = args["urls"]
                .as_array()
                .unwrap()
                .iter()
                .map(|url| url.as_str().unwrap())
                .collect();
            let pages: BTreeSet<_> = urls.iter().map(|url| page_key(url)).collect();
            assert!(urls.len() <= ENGINE_BATCH || pages.len() == 1);
            self.close_a_tab_and_type_a_redirect_to(urls[0]);
            let fate = self.fates.lock().pop_front().unwrap_or(Fate::Done);
            if !matches!(fate, Fate::Refused) {
                let mut kept = self.kept.lock();
                let gone = urls.into_iter().filter(|url| kept.remove(*url));
                self.reported.lock().extend(gone.map(str::to_owned));
            }
            if !matches!(fate, Fate::Done) {
                return None;
            }
        }
        Some(json!({}))
    }

    fn call_secret(&self, _: &ProfileId, _: &str, _: Value) -> Option<Zeroizing<String>> {
        None
    }
}

fn page(number: usize) -> String {
    format!("https://a.example/{number}")
}

fn parts() -> Vec<String> {
    let every_tenth = (0..PAGES)
        .step_by(10)
        .map(|number| format!("{}#part", page(number)));
    let of_one = (0..PARTS_OF_THE_LONGEST).map(|part| format!("{}#{part}", page(5)));
    every_tenth.chain(of_one).collect()
}

fn left_after(fates: &[Fate]) -> [usize; 5] {
    let listed: Vec<HistoryEntry> = (0..PAGES)
        .map(|number| HistoryEntry {
            url: format!("{}/", page(number)),
            title: "Page".into(),
            favicon: None,
            visits: 1,
            last_visit: START,
            visit_times: vec![START],
            earlier_visit: None,
        })
        .collect();
    let rows = Arc::new(Rows::default());
    for number in 0..PAGES {
        rows.kept.lock().insert(page(number));
        rows.kept.lock().insert(format!("{}/", page(number)));
    }
    let mut keys: Vec<String> = listed.iter().map(|e| format!("h:{}", e.url)).collect();
    let (mut device, _): (Device, _) = with_closed_tabs(listed);
    install(&device.cx, rows.clone());
    *rows.host.lock() = Some(device.cx.host.clone());
    let transport = MemoryTransport::default();
    let part_keys: Vec<String> = parts().iter().map(|url| format!("h:{url}")).collect();
    let visits = (START + SECOND..).step_by(SECOND as usize);
    let visits = part_keys.iter().zip(visits).map(|(key, at)| {
        let visit = json!({ "t": "Page", "n": 1, "vt": [at] });
        (key.as_str(), visit)
    });
    transport.inject_at("p:x", "BBBB", START + STEP, visits.collect());
    device.sync(&transport, START + 2 * STEP);
    device.sync(&transport, START + 3 * STEP);
    assert_eq!(rows.kept.lock().len(), 2 * PAGES + part_keys.len());

    keys.extend(part_keys);
    let deletions = keys.iter().map(|key| (key.as_str(), Value::Null));
    transport.inject_at("p:x", "BBBB", START + 4 * STEP, deletions.collect());
    rows.fates.lock().extend(fates);
    for round in 5..=(5 + CALLS as i64) {
        device.sync(&transport, START + round * STEP);
        let reported = std::mem::take(&mut *rows.reported.lock());
        device.edit(|history| {
            for url in &reported {
                history.remove(url);
            }
        });
    }
    let state: Arc<BrowserState> = device.cx.host.state();
    let history = state.history_of(&ProfileId::default_profile()).unwrap();
    let kept = rows.kept.lock().len();
    let typed = redirects(&device).difference(&all_redirects()).count();
    let unused = rows.fates.lock().len();
    [kept, state.closed.tabs.len(), typed, history.len(), unused]
}

#[test]
fn no_failed_delete_call_leaves_an_address_a_closed_tab_or_a_typed_redirect() {
    let cases: Vec<Vec<Fate>> = (0..FATES.len().pow(CALLS as u32))
        .map(|case| {
            let nth = |call| FATES[case / FATES.len().pow(call) % FATES.len()];
            (0..CALLS as u32).map(nth).collect()
        })
        .collect();
    let mut left = [(0, 0); 5];
    for fates in &cases {
        for (found, count) in left.iter_mut().zip(left_after(fates)) {
            *found = (found.0 + usize::from(count > 0), found.1.max(count));
        }
    }
    let [engine, closed, typed, listed, unused] = left;
    let report = format!(
        "{} cases: addresses left in the engine in {} (up to {}), closed tabs in {} (up to {}), typed redirects in {}, history in {}, fewer calls than planned in {}",
        cases.len(),
        engine.0,
        engine.1,
        closed.0,
        closed.1,
        typed.0,
        listed.0,
        unused.0
    );
    println!("{report}");
    assert_eq!(left, [(0, 0); 5], "{report}");
}
