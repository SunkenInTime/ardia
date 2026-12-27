use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_app::control_scope::{ControlScope, Entered};
use ardia_app::{AppCoordinator, CoordinatorConfig};
use ardia_engine::mock::MockCall;
use ardia_engine::mock_gate::HeldKind;
use ardia_engine::{BrowserEngine, MockBrowserEngine, TabCommand};
use ardia_state::actions::Action;
use ardia_state::ids::IdGen;
use ardia_state::model::{Orientation, TabPage, TabPin};
use ardia_state::settings::SettingsPatch;
use ardia_state::tabs::Tab;
use ardia_state::windows::{BrowserWindow, WindowKind};
use ardia_state::{BrowserStore, TabId, WindowId};
use ardia_ui::UiHost;
use serde_json::{Value, json};

use crate::pin_handoff::shared_pin_state;

const HOME: &str = "https://mail.example.com/";
const LETTER: &str = "https://mail.example.com/letter";
const STEPS: usize = 30;
const GARDEN: &str = "https://garden.example.com/";

struct Pins {
    app: Arc<AppCoordinator>,
    engine: Arc<MockBrowserEngine>,
    _scope: Entered,
}

impl Pins {
    fn open(as_row: bool) -> Self {
        let scope = ControlScope::isolated();
        let (mut state, _, w2) = shared_pin_state();
        let profile = state.windows[&w2].profile_id.clone();
        let w3 = WindowId::new("w-third");
        let mut copy = (*state.tabs[&TabId::new("pin-b")]).clone();
        copy.id = TabId::new("pin-c");
        copy.window_id = w3.clone();
        copy.page = TabPage::ASLEEP;
        let other = Tab::new(
            TabId::new("third"),
            w3.clone(),
            profile.clone(),
            "https://z.example.com/",
            0,
        );
        let tabs = Arc::make_mut(&mut state.tabs);
        for tab in [copy, other] {
            tabs.insert(tab.id.clone(), Arc::new(tab));
        }
        for id in ["pin-a", "pin-b", "pin-c"].map(TabId::new) {
            let mut pin = (*tabs[&id]).clone();
            pin.pinned_url = Some(HOME.into());
            if as_row {
                pin.pin = Some(TabPin::Row);
            }
            tabs.insert(id, Arc::new(pin));
        }
        let mut third = BrowserWindow::new(w3.clone(), WindowKind::Main, profile.clone(), 0);
        third.tab_ids = vec![TabId::new("pin-c"), TabId::new("third")];
        third.active_tab_ids.insert(profile, TabId::new("third"));
        Arc::make_mut(&mut state.windows).insert(w3.clone(), Arc::new(third));
        Arc::make_mut(&mut state.window_order).push(w3.clone());
        Arc::make_mut(&mut state.focus_order).push(w3);
        let store = Arc::new(BrowserStore::in_memory(
            state,
            IdGen::with_launch("answers"),
        ));
        let engine = Arc::new(MockBrowserEngine::started());
        let shared: Arc<dyn BrowserEngine> = engine.clone();
        let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
        app.set_waker(|| {});
        app.start();
        let pins = Self {
            app,
            engine,
            _scope: scope,
        };
        pins.act(Action::UpdateSettings {
            patch: SettingsPatch::new().set("cliControl", true),
            from_sync: false,
        });
        pins.ask("tabs.navigate", json!({ "tab": "pin-a", "url": LETTER }));
        pins
    }

    fn pump(&self) {
        for _ in 0..16 {
            self.app.poll_parked();
            if self.app.pump().rounds == 0 && self.app.poll_parked() == 0 {
                break;
            }
        }
    }

    fn act(&self, action: Action) {
        self.app.dispatch_action(action).expect("the action runs");
        self.pump();
    }

    fn show(&self, tab: &str) {
        self.act(Action::ActivateTab {
            tab: TabId::new(tab),
        });
    }

    fn ask_before_pump(&self, method: &str, params: Value) -> Value {
        self.app
            .answer_control(method, &params)
            .unwrap_or_else(|problem| panic!("{method}: {problem:?}"))
    }

    fn ask(&self, method: &str, params: Value) -> Value {
        let answer = self.ask_before_pump(method, params);
        self.pump();
        answer
    }

    fn window_of(&self, tab: &str) -> String {
        self.app.store().snapshot().tabs[&TabId::new(tab)]
            .window_id
            .to_string()
    }

    fn page(&self) -> String {
        let state = self.app.store().snapshot();
        let mut live = state
            .tabs
            .values()
            .filter(|tab| tab.id.as_str().starts_with("pin-") && tab.page.has_page());
        let page = live.next().expect("a pin has the page").id.to_string();
        assert!(live.next().is_none(), "one pin has the page");
        page
    }

    fn copy_in_view(&self) -> String {
        self.show("pin-c");
        self.show("pin-b");
        assert_eq!(self.page(), "pin-a");
        assert_eq!(self.window_of("pin-a"), "w-second");
        assert_eq!(self.window_of("pin-b"), "w-third");
        "pin-b".into()
    }

    fn copy_out_of_view(&self) -> String {
        let copy = self.copy_in_view();
        self.show("third");
        assert_eq!(self.page(), "pin-a");
        copy
    }
}

fn asked(method: &str, tab: &str) -> Value {
    match method {
        "tabs.navigate" | "navigate" | "tabs.setPinnedUrl" => json!({ "tab": tab, "url": GARDEN }),
        _ => json!({ "tab": tab }),
    }
}

fn told(answer: &Value) -> String {
    answer
        .get("id")
        .or_else(|| answer.get("tab"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("the answer names a tab: {answer}"))
        .to_owned()
}

fn names_the_tab_with_the_page(method: &str) {
    for as_row in [false, true] {
        for in_view in [true, false] {
            let pins = Pins::open(as_row);
            let copy = if in_view {
                pins.copy_in_view()
            } else {
                pins.copy_out_of_view()
            };
            let answer = pins.ask(method, asked(method, &copy));
            let page = pins.page();
            assert_eq!(page, "pin-a");
            assert_eq!(
                told(&answer),
                page,
                "{method}, row {as_row}, in view {in_view}"
            );
            if answer.get("id").is_some() {
                assert_eq!(answer["window"], json!(pins.window_of(&page)));
                assert_eq!(answer["page"], "loaded");
                assert_eq!(answer["active"], true);
            }
        }
    }
}

#[test]
fn tabs_navigate_names_the_tab_that_loads_the_address() {
    names_the_tab_with_the_page("tabs.navigate");
}

#[test]
fn navigate_names_the_tab_that_loads_the_address() {
    names_the_tab_with_the_page("navigate");
}

#[test]
fn activate_tab_names_the_tab_that_is_shown() {
    names_the_tab_with_the_page("activate_tab");
}

#[test]
fn returning_a_copy_to_its_pinned_address_names_the_tab_that_loads_it() {
    names_the_tab_with_the_page("tabs.returnToPinnedUrl");
}

#[test]
fn a_new_pinned_address_names_the_tab_that_has_it() {
    for as_row in [false, true] {
        for in_view in [true, false] {
            for url in [json!(GARDEN), Value::Null] {
                let pins = Pins::open(as_row);
                let copy = if in_view {
                    pins.copy_in_view()
                } else {
                    pins.copy_out_of_view()
                };
                let mut params = json!({ "tab": copy });
                if !url.is_null() {
                    params["url"] = url.clone();
                }
                let answer = pins.ask("tabs.setPinnedUrl", params);
                assert_eq!(told(&answer), "pin-a");
                let wanted = if url.is_null() { LETTER } else { GARDEN };
                assert_eq!(
                    answer["pinnedUrl"], wanted,
                    "row {as_row}, in view {in_view}, url {url}"
                );
            }
        }
    }
}

#[test]
fn a_pin_in_a_split_has_its_own_page_and_is_answered_as_named() {
    for method in ["tabs.navigate", "navigate", "tabs.returnToPinnedUrl"] {
        let pins = Pins::open(true);
        let first = pins.window_of("pin-a");
        pins.show("pin-b");
        pins.show("pin-a");
        assert_eq!(pins.window_of("pin-a"), "w-second");
        pins.act(Action::SplitTabs {
            tabs: vec![TabId::new("pin-a"), TabId::new("plain")],
            orientation: Orientation::Horizontal,
        });
        assert_eq!(pins.window_of("pin-b"), first);
        for named in ["pin-a", "pin-b"] {
            let answer = pins.ask(method, asked(method, named));
            assert_eq!(told(&answer), named, "{method}");
            let state = pins.app.store().snapshot();
            assert!(
                state.tabs[&TabId::new(named)].page.has_page()
                    || method == "tabs.returnToPinnedUrl"
            );
        }
    }
}

#[test]
fn a_pin_asleep_everywhere_is_answered_with_the_tab_that_was_named() {
    for method in ["tabs.navigate", "navigate", "activate_tab"] {
        let pins = Pins::open(false);
        pins.act(Action::CloseTabs {
            tabs: vec![TabId::new("pin-a")],
            last_closes_window: false,
        });
        let state = pins.app.store().snapshot();
        assert!(
            ["pin-a", "pin-b", "pin-c"]
                .iter()
                .all(|id| !state.tabs[&TabId::new(id)].page.has_page())
        );
        let answer = pins.ask(method, asked(method, "pin-b"));
        assert_eq!(told(&answer), "pin-b", "{method}");
        assert_eq!(pins.window_of("pin-b"), "w-second");
    }
}

impl Pins {
    fn hold_the_page(&self) {
        self.engine.gate().hold(|kind| {
            matches!(kind, HeldKind::DevTools { method, .. } if method == "Page.captureScreenshot")
        });
    }

    fn apply(&self, ops: Value) -> Value {
        self.apply_with(ops, |_| {})
    }

    fn apply_with(&self, ops: Value, mut turn: impl FnMut(usize)) -> Value {
        let app = Arc::downgrade(&self.app);
        let line = json!({ "id": 1, "method": "apply", "params": { "ops": ops } }).to_string();
        let asking = std::thread::spawn(move || {
            ardia_app::ipc::wire::answer_line_from(0, line.as_bytes(), &app)
        });
        let end = Instant::now() + Duration::from_secs(20);
        let mut turns = 0;
        while !asking.is_finished() && Instant::now() < end {
            self.pump();
            turn(turns);
            turns += 1;
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(asking.is_finished(), "the request is answered");
        let answer = asking.join().expect("the request");
        answer["result"].clone()
    }
}

fn row<'a>(answer: &'a Value, list: &str, id: &str) -> &'a Value {
    answer[list]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == id))
        .unwrap_or_else(|| panic!("{list} has {id}: {answer}"))
}

#[test]
fn an_activated_copy_is_answered_with_the_page_that_came_and_the_copy_it_left() {
    for in_view in [true, false] {
        let pins = Pins::open(true);
        let copy = if in_view {
            pins.copy_in_view()
        } else {
            pins.copy_out_of_view()
        };
        let answer = pins.apply(json!([{ "op": "tab.activate", "tab": copy }]));
        assert_eq!(answer["ok"], true, "{answer}");
        assert_eq!(answer["results"][0]["tabs"], json!(["pin-a"]), "{answer}");
        assert_eq!(answer["tabs"][0]["id"], "pin-a", "{answer}");
        assert_eq!(answer["tabs"].as_array().map(Vec::len), Some(2));
        assert_eq!(pins.window_of("pin-a"), "w-third");
        assert_eq!(row(&answer, "tabs", "pin-a")["asleep"], false);
        assert_eq!(row(&answer, "tabs", "pin-b")["asleep"], true);
        assert_eq!(answer["windows"].as_array().map(Vec::len), Some(2));
        assert_eq!(row(&answer, "windows", "w-third")["activeTab"], "pin-a");
        assert_eq!(row(&answer, "windows", "w-second")["activeTab"], "pin-b");
    }
}

#[test]
fn a_later_step_means_the_tab_with_the_page_by_the_activated_one() {
    let pins = Pins::open(true);
    let copy = pins.copy_in_view();
    let answer = pins.apply(json!([
        { "op": "tab.activate", "tab": copy },
        { "op": "tab.rename", "tab": "$0", "title": "Post" },
    ]));
    assert_eq!(answer["applied"], 2, "{answer}");
    assert_eq!(answer["results"][1]["tabs"], json!(["pin-a"]), "{answer}");
    let state = pins.app.store().snapshot();
    assert_eq!(
        state.tabs[&TabId::new("pin-a")].custom_title.as_deref(),
        Some("Post")
    );
}

#[test]
fn a_tab_that_shares_no_page_is_answered_alone() {
    let pins = Pins::open(true);
    let answer = pins.apply(json!([{ "op": "tab.activate", "tab": "plain" }]));
    assert_eq!(answer["results"][0]["tabs"], json!(["plain"]));
    assert_eq!(answer["tabs"].as_array().map(Vec::len), Some(1));
    assert_eq!(answer["windows"].as_array().map(Vec::len), Some(1));
}

#[test]
fn a_page_that_comes_late_is_in_the_answer() {
    let pins = Pins::open(true);
    let copy = pins.copy_in_view();
    pins.hold_the_page();
    let mut held_first = None;
    let answer = pins.apply_with(json!([{ "op": "tab.activate", "tab": copy }]), |turn| {
        let gate = pins.engine.gate();
        if gate.held().is_empty() || held_first.is_some_and(|first| turn < first + 10) {
            return;
        }
        if held_first.is_none() {
            held_first = Some(turn);
            assert_eq!(pins.window_of("pin-a"), "w-second");
            return;
        }
        gate.stop_holding();
        gate.release_all();
    });
    assert!(held_first.is_some(), "the page was held");
    assert_eq!(answer["results"][0]["tabs"], json!(["pin-a"]), "{answer}");
    assert_eq!(row(&answer, "windows", "w-third")["activeTab"], "pin-a");
    assert_eq!(row(&answer, "windows", "w-second")["activeTab"], "pin-b");
}

#[cfg(unix)]
#[test]
fn control_turned_off_while_the_page_comes_leaves_the_answer_from_before() {
    use std::io::{BufRead, BufReader, Write};

    let pins = Pins::open(true);
    let copy = pins.copy_in_view();
    pins.app
        .set_control_policy(ardia_app::control_peer::Policy {
            same_user_is_enough: true,
            ..Default::default()
        });
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("ArdiaControl.sock");
    let _server =
        ardia_app::ipc::socket::ControlServer::start(path.clone(), &pins.app).expect("server");
    pins.hold_the_page();
    let mut stream = std::os::unix::net::UnixStream::connect(&path).expect("connect");
    let timeout = Some(Duration::from_secs(20));
    stream.set_read_timeout(timeout).expect("a limit");
    let ops = json!([
        { "op": "open", "urls": [GARDEN], "window": "w-second" },
        { "op": "tab.activate", "tab": copy },
    ]);
    let request = json!({ "id": 1, "method": "apply", "params": { "ops": ops } });
    writeln!(stream, "{request}").expect("sent");
    let reading = std::thread::spawn(move || {
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).expect("a line");
        line
    });
    let end = Instant::now() + Duration::from_secs(20);
    let turn = || {
        assert!(Instant::now() < end, "in time");
        pins.pump();
        std::thread::sleep(Duration::from_millis(2));
    };
    let gate = pins.engine.gate();
    while gate.held().is_empty() {
        turn();
    }
    pins.act(Action::UpdateSettings {
        patch: SettingsPatch::new().set("cliControl", false),
        from_sync: false,
    });
    gate.stop_holding();
    gate.release_all();
    while !reading.is_finished() {
        turn();
    }
    let line = reading.join().expect("read");
    let reply: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("a reply: {line:?}"));
    let answer = &reply["result"];
    assert_eq!(answer["ok"], true, "{reply}");
    assert_eq!(answer["applied"], 2, "{reply}");
    let opened = answer["results"][0]["tabs"][0].as_str().expect("a tab");
    assert_eq!(pins.window_of(opened), "w-second");
    assert_eq!(answer["results"][1]["tabs"], json!(["pin-a"]), "{reply}");
    assert_eq!(pins.window_of("pin-a"), "w-third");
    assert_eq!(row(answer, "windows", "w-second")["activeTab"], "pin-a");
    assert_eq!(row(answer, "windows", "w-third")["activeTab"], "pin-b");
}

#[test]
fn a_page_that_never_comes_holds_the_answer_for_one_second_in_all() {
    let pins = Pins::open(true);
    let copy = pins.copy_in_view();
    pins.hold_the_page();
    let steps = [copy.as_str(), "pin-c"].map(|tab| json!({ "op": "tab.activate", "tab": tab }));
    let began = Instant::now();
    let answer = pins.apply(steps.iter().cycle().take(STEPS).cloned().collect());
    let waited = began.elapsed();
    assert_eq!(answer["applied"], STEPS, "{answer}");
    assert_eq!(
        answer["results"][STEPS - 1]["tabs"],
        json!(["pin-a"]),
        "{answer}"
    );
    assert!(waited >= Duration::from_millis(900), "{waited:?}");
    assert!(waited < Duration::from_secs(10), "{waited:?}");
}

#[test]
fn a_later_step_finds_the_page_in_the_window_it_was_brought_to() {
    let steps = [
        json!({ "op": "tab.unpin", "tabs": ["REF"] }),
        json!({ "op": "group.create", "tabs": ["REF"], "name": "New" }),
        json!({ "op": "tab.move", "tabs": ["REF"], "window": "w-third" }),
        json!({ "op": "tab.move", "tabs": ["REF"], "after": "third" }),
        json!({ "op": "tab.activate", "tab": "REF" }),
    ];
    for step in &steps {
        for named in ["$0", "pin-a", "pin-b"] {
            for in_view in [true, false] {
                let pins = Pins::open(true);
                let copy = if in_view {
                    pins.copy_in_view()
                } else {
                    pins.copy_out_of_view()
                };
                pins.hold_the_page();
                let text = step.to_string().replace("REF", named);
                let step: Value = serde_json::from_str(&text).expect("a step");
                let answer = pins.apply(json!([{ "op": "tab.activate", "tab": copy }, step]));
                let how = format!("{text}, in view {in_view}: {answer}");
                assert_eq!(answer["applied"], 2, "{how}");
                assert_eq!(answer["results"][1]["tabs"], json!(["pin-a"]), "{how}");
                assert_eq!(pins.window_of("pin-a"), "w-third", "{how}");
                let shown = row(&answer, "windows", "w-third");
                assert_eq!(shown["activeTab"], "pin-a", "{how}");
            }
        }
    }
}

#[test]
fn the_tab_asked_for_last_is_shown_after_a_page_was_brought_over() {
    for in_view in [true, false] {
        let pins = Pins::open(true);
        let copy = if in_view {
            pins.copy_in_view()
        } else {
            pins.copy_out_of_view()
        };
        pins.hold_the_page();
        pins.apply(json!([
            { "op": "tab.activate", "tab": copy },
            { "op": "tab.activate", "tab": "third" },
        ]));
        pins.engine.gate().stop_holding();
        pins.engine.gate().release_all();
        pins.pump();
        let state = pins.app.store().snapshot();
        let shown = state.active_tab("w-third").expect("a tab");
        assert_eq!(shown.id.as_str(), "third", "in view {in_view}");
        assert_eq!(pins.window_of("pin-a"), "w-third");
    }
}

#[test]
fn a_copy_means_itself_again_once_the_page_moved_on() {
    let pins = Pins::open(true);
    let copy = pins.copy_in_view();
    pins.hold_the_page();
    pins.apply(json!([
        { "op": "tab.activate", "tab": copy },
        { "op": "tab.activate", "tab": "pin-c" },
        { "op": "tab.activate", "tab": copy },
        { "op": "tab.rename", "tab": "$0", "title": "Post" },
    ]));
    assert_eq!(pins.window_of("pin-a"), "w-second");
    assert_eq!(pins.window_of("pin-c"), "w-third");
}

#[test]
fn an_anchor_named_by_the_copy_is_the_page_that_was_brought_over() {
    for in_view in [true, false] {
        let pins = Pins::open(true);
        let copy = if in_view {
            pins.copy_in_view()
        } else {
            pins.copy_out_of_view()
        };
        pins.hold_the_page();
        let answer = pins.apply(json!([
            { "op": "tab.activate", "tab": copy },
            { "op": "tab.move", "tabs": ["third"], "after": copy },
        ]));
        assert_eq!(answer["applied"], 2, "{answer}");
        assert_eq!(pins.window_of("third"), "w-third", "{answer}");
        assert_eq!(pins.window_of("pin-a"), "w-third", "{answer}");
        let state = pins.app.store().snapshot();
        let order = &state.windows[&WindowId::new("w-third")].tab_ids;
        let place = |id: &str| order.iter().position(|tab| tab.as_str() == id);
        assert_eq!(place("third"), place("pin-a").map(|at| at + 1), "{order:?}");
    }
}

#[test]
fn the_next_batch_means_the_copy_again() {
    let pins = Pins::open(true);
    let copy = pins.copy_in_view();
    let rename = json!({ "op": "tab.rename", "tab": copy, "title": "Post" });
    let answer = pins.apply(json!([{ "op": "tab.activate", "tab": copy }, rename]));
    assert_eq!(answer["results"][1]["tabs"], json!(["pin-a"]), "{answer}");
    let answer = pins.apply(json!([rename]));
    assert_eq!(answer["results"][0]["tabs"], json!(["pin-b"]), "{answer}");
}

#[test]
fn the_window_that_gave_the_page_up_gets_its_picture() {
    for in_view in [true, false] {
        let pins = Pins::open(true);
        let copy = if in_view {
            pins.copy_in_view()
        } else {
            pins.copy_out_of_view()
        };
        pins.engine
            .set_devtools_handler("Page.captureScreenshot", |_, _| {
                Ok(json!({ "data": "AAAA" }))
            });
        pins.apply(json!([
            { "op": "tab.activate", "tab": copy },
            { "op": "tab.rename", "tab": "$0", "title": "Post" },
        ]));
        pins.pump();
        assert_eq!(pins.window_of("pin-a"), "w-third");
        let picture = pins.app.frozen_picture(&WindowId::new("w-second"));
        assert!(picture.is_some(), "in view {in_view}");
    }
}

fn renamed_after(steps: &[Value], renamed: &str) {
    for in_view in [true, false] {
        for held in [true, false] {
            let pins = Pins::open(true);
            let copy = if in_view {
                pins.copy_in_view()
            } else {
                pins.copy_out_of_view()
            };
            if held {
                pins.hold_the_page();
            }
            let mut ops = vec![json!({ "op": "tab.activate", "tab": copy })];
            ops.extend_from_slice(steps);
            ops.push(json!({ "op": "tab.rename", "tab": copy, "title": "Post" }));
            let count = ops.len();
            let answer = pins.apply(Value::Array(ops));
            let how = format!("in view {in_view}, held {held}: {answer}");
            assert_eq!(answer["applied"], count, "{how}");
            let named = &answer["results"][count - 1]["tabs"];
            assert_eq!(*named, json!([renamed]), "{how}");
        }
    }
}

#[test]
fn the_sent_id_means_the_copy_again_once_a_step_moved_the_page_back() {
    let back = json!({ "op": "tab.move", "tabs": ["$0"], "window": "w-second" });
    renamed_after(&[back], "pin-b");
}

#[test]
fn the_sent_id_means_no_tab_once_the_copy_is_gone() {
    for in_view in [true, false] {
        let pins = Pins::open(true);
        let copy = if in_view {
            pins.copy_in_view()
        } else {
            pins.copy_out_of_view()
        };
        pins.hold_the_page();
        let answer = pins.apply(json!([
            { "op": "tab.activate", "tab": copy },
            { "op": "tab.move", "tabs": ["$0"], "after": "plain" },
            { "op": "tab.rename", "tab": copy, "title": "Post" },
        ]));
        assert_eq!(answer["applied"], 2, "{answer}");
        assert_eq!(answer["error"]["code"], "no_window", "{answer}");
        let state = pins.app.store().snapshot();
        assert!(!state.tabs.contains_key(&TabId::new("pin-b")));
        assert_eq!(state.tabs[&TabId::new("pin-a")].custom_title, None);
    }
}

#[test]
fn the_sent_id_means_the_copy_again_once_a_step_took_the_page_to_a_third_window() {
    let on = json!({ "op": "tab.move", "tabs": ["$0"], "after": "pin-c" });
    renamed_after(&[on], "pin-b");
}

#[test]
fn the_sent_id_still_means_the_page_after_it_was_unpinned_where_it_is() {
    let unpin = json!({ "op": "tab.unpin", "tabs": ["$0"] });
    renamed_after(&[unpin], "pin-a");
}

#[test]
fn the_sent_id_means_the_copy_again_once_the_tab_with_the_page_is_closed() {
    let unpin = json!({ "op": "tab.unpin", "tabs": ["$0"] });
    let close = json!({ "op": "tab.close", "tabs": ["$0"] });
    renamed_after(&[unpin, close], "pin-b");
}

#[test]
fn the_sent_id_stays_with_the_copy_after_the_page_was_away_and_came_back() {
    for in_view in [true, false] {
        let pins = Pins::open(true);
        let first = pins.window_of("pin-a");
        let copy = if in_view {
            pins.copy_in_view()
        } else {
            pins.copy_out_of_view()
        };
        pins.hold_the_page();
        let answer = pins.apply(json!([
            { "op": "tab.activate", "tab": copy },
            { "op": "tab.unpin", "tabs": ["$0"] },
            { "op": "tab.move", "tabs": ["$0"], "window": first },
            { "op": "tab.move", "tabs": ["$0"], "window": "w-third" },
            { "op": "tab.close", "tabs": [copy] },
        ]));
        assert_eq!(answer["applied"], 5, "{answer}");
        assert_eq!(answer["results"][4]["tabs"], json!(["pin-b"]), "{answer}");
        assert_eq!(pins.window_of("pin-a"), "w-third", "{answer}");
        let state = pins.app.store().snapshot();
        assert!(!state.tabs.contains_key(&TabId::new("pin-b")));
    }
}

#[test]
fn the_sent_id_stays_with_the_copy_after_the_copy_was_away_and_came_back() {
    let pins = Pins::open(true);
    let first = pins.window_of("pin-a");
    pins.act(Action::GroupTabs {
        tabs: vec![TabId::new("pin-a")],
        name: "Box".into(),
        pinned: true,
    });
    let state = pins.app.store().snapshot();
    let group = state.group_of("pin-a").expect("a group").id.to_string();
    let key = state.tabs[&TabId::new("pin-a")].pin_key().to_owned();
    let mut copies = state
        .tabs
        .values()
        .filter(|t| t.pin_key() == key && t.window_id.as_str() == "w-third");
    let copy = copies.next().expect("a copy in the group").id.to_string();
    pins.hold_the_page();
    let to = |window: &str| json!({ "op": "group.move", "group": group, "window": window });
    let answer = pins.apply(json!([
        { "op": "tab.activate", "tab": copy },
        { "op": "group.move", "group": group, "pinned": false },
        to("w-second"),
        to(&first),
        { "op": "tab.rename", "tab": copy, "title": "Post" },
    ]));
    assert_eq!(answer["applied"], 5, "{copy}: {answer}");
    assert_eq!(pins.window_of(&copy), first, "{answer}");
    assert_eq!(answer["results"][4]["tabs"], json!([copy]), "{answer}");
}

#[test]
fn an_earlier_step_that_named_the_copy_means_the_page_that_came() {
    for in_view in [true, false] {
        let pins = Pins::open(true);
        let copy = if in_view {
            pins.copy_in_view()
        } else {
            pins.copy_out_of_view()
        };
        pins.hold_the_page();
        let answer = pins.apply(json!([
            { "op": "tab.rename", "tab": copy, "title": "Post" },
            { "op": "tab.activate", "tab": "$0" },
            { "op": "tab.move", "tabs": ["$0"], "after": "third" },
        ]));
        assert_eq!(answer["applied"], 3, "{answer}");
        assert_eq!(answer["results"][2]["tabs"], json!(["pin-a"]), "{answer}");
        assert_eq!(pins.window_of("pin-a"), "w-third", "{answer}");
    }
}

#[test]
fn waking_the_page_that_was_brought_over_leaves_it_as_it_is() {
    for named in ["$0", "pin-b"] {
        for in_view in [true, false] {
            for held in [true, false] {
                let pins = Pins::open(true);
                let copy = if in_view {
                    pins.copy_in_view()
                } else {
                    pins.copy_out_of_view()
                };
                if held {
                    pins.hold_the_page();
                }
                pins.engine.take_calls();
                let answer = pins.apply(json!([
                    { "op": "tab.activate", "tab": copy },
                    { "op": "tab.wake", "tabs": [named] },
                ]));
                let how = format!("{named}, in view {in_view}, held {held}: {answer}");
                assert_eq!(answer["applied"], 2, "{how}");
                let woken = &answer["results"][1];
                assert_eq!(woken["tabs"], json!(["pin-a"]), "{how}");
                assert_eq!(woken["outcomes"], json!({ "pin-a": "already" }), "{how}");
                assert_eq!(pins.window_of("pin-a"), "w-third", "{how}");
                let loads = |call: &MockCall| {
                    let load = |c: &TabCommand| {
                        matches!(c, TabCommand::LoadUrl { .. } | TabCommand::Reload)
                    };
                    matches!(call, MockCall::Tab(_, command) if load(command))
                };
                let calls = pins.engine.take_calls();
                assert_eq!(calls.iter().filter(|call| loads(call)).count(), 0, "{how}");
            }
        }
    }
}
