use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use state::groups::{GroupColor, MAX_GROUP_DEPTH, TabGroup, depth, pinned_group_members};
use state::model::{PageKind, TabPage, TabPin, TileFolder};
use state::persistence::session::SessionData;
use state::profiles::Profile;
use state::settings::SettingsPatch;
use state::sync::{ProfileLink, SyncDoc};
use state::sync_engine::scope::{
    Listing, ScopeOptions, ScopeState, SyncFile, SyncScopeArgs, Transport, TransportError,
    sync_scope,
};
use state::sync_engine::{Clock, IndexMap, SyncRecord, format_hlc, parse_sync_file};
use state::tabs::Tab;
use state::windows::{BrowserWindow, WindowKind};
use state::{Action, BrowserState, BrowserStore, GroupId, ProfileId, TabId, WindowId};
use theme::ProfileColor;

use state::closed::{Removed, forget_removed_pages};
use sync::adapters::pinned::open_tabs::{OPEN_GROUP, OPEN_TAB, OPEN_TABS_ON, closed_open_tabs};
use sync::adapters::pinned::{self, PIN_GROUP, PIN_NEST_GROUP, PIN_NEST_TAB, PIN_TAB};
use sync::adapters::tabs::record_open_tab_closes;
use sync::adapters::{AdapterMemory, CycleContext, CycleView, DeviceDetails};
use sync::host::SyncHost;

const NOW: i64 = 1_795_000_000_000;
const PHONE_DEPTH: usize = 40;

fn profile() -> ProfileId {
    ProfileId::new("default")
}

#[derive(Default)]
struct Folder {
    files: Mutex<Vec<(String, String)>>,
    counter: Mutex<u64>,
}

impl Transport for Folder {
    fn write(&self, _scope: &str, payload: &str) -> Result<String, TransportError> {
        let mut n = self.counter.lock();
        *n += 1;
        let id = format!("f{n}");
        self.files.lock().push((id.clone(), payload.to_owned()));
        Ok(id)
    }

    fn read(&self, _scope: &str, known: &[String]) -> Result<Listing, TransportError> {
        let f = self.files.lock();
        let present = f.iter().map(|(id, _)| id.clone()).collect();
        let files = f
            .iter()
            .filter(|(id, _)| !known.contains(id))
            .cloned()
            .collect();
        let (pending, damaged) = (Vec::new(), Vec::new());
        Ok(Listing {
            files,
            pending,
            damaged,
            present,
        })
    }

    fn remove(&self, _scope: &str, ids: &[String]) -> Result<(), TransportError> {
        self.files.lock().retain(|(id, _)| !ids.contains(id));
        Ok(())
    }
}

fn base_state(window: &str, home_url: &str, sync_tabs: bool) -> SessionData {
    let mut data = SessionData::default();
    let (p, w) = (profile(), WindowId::new(window));
    let mut prof = Profile::new(p.clone(), "Personal", ProfileColor::Plum, NOW);
    prof.sync_tabs = sync_tabs;
    data.profiles.insert(p.clone(), prof);
    data.profile_order.push(p.clone());
    let mut win = BrowserWindow::new(w.clone(), WindowKind::Main, p.clone(), NOW);
    let home = TabId::new(format!("{window}-home"));
    let mut tab = Tab::new(home.clone(), w.clone(), p.clone(), home_url, NOW);
    tab.page = TabPage::LOADED;
    win.tab_ids.push(home.clone());
    win.active_tab_ids.insert(p, home.clone());
    data.tabs.insert(home, tab);
    data.windows.insert(w.clone(), win);
    data.window_order.push(w);
    data
}

struct Device {
    store: Arc<BrowserStore>,
    cx: CycleContext,
    scope: ScopeState,
    clock: Clock,
    id: String,
}

impl Device {
    fn new(id: &str, data: SessionData) -> Device {
        let state = BrowserState::from_session(data, NOW);
        let id_gen = state::ids::IdGen::with_launch(id);
        let store = Arc::new(BrowserStore::in_memory(state, id_gen));
        let mut doc = SyncDoc {
            enabled: true,
            device_id: Some(id.into()),
            ..SyncDoc::default()
        };
        let link = ProfileLink {
            sync_id: "S1".into(),
            enabled: true,
            extra: Map::new(),
        };
        doc.profiles.insert("default".into(), link);
        let host = SyncHost::detached(store.clone());
        let cx = CycleContext {
            view: CycleView::live(&host),
            host,
            doc: Arc::new(Mutex::new(doc)),
            device_id: id.into(),
            device_name: id.into(),
            app_records: Arc::new(IndexMap::new()),
            memory: Arc::new(Mutex::new(AdapterMemory::default())),
            details: DeviceDetails::default(),
            removed_profile_keys: Arc::new(Default::default()),
            removed_device_keys: Arc::new(Default::default()),
            keys: None,
        };
        let clock = Clock::with_now(id, None, || NOW);
        Device {
            store,
            cx,
            scope: ScopeState::default(),
            clock,
            id: id.into(),
        }
    }

    fn base(id: &str, win: &str, url: &str, sync_tabs: bool) -> Device {
        Device::new(id, base_state(win, url, sync_tabs))
    }

    fn sync(&mut self, folder: &Folder) {
        pinned::prepare_scope(&self.cx, &profile(), &mut self.scope);
        let mut adapters = pinned::adapters(&self.cx, &profile(), true);
        let at = || NOW;
        let args = SyncScopeArgs {
            scope: "p:S1",
            state: &mut self.scope,
            transport: folder,
            adapters: &mut adapters,
            clock: &mut self.clock,
            device: &self.id,
            now: &at,
            options: ScopeOptions::default(),
        };
        sync_scope(args).unwrap();
    }

    fn sync_n(&mut self, folder: &Folder, n: usize) {
        for _ in 0..n {
            self.sync(folder);
        }
    }

    fn state(&self) -> Arc<BrowserState> {
        self.store.snapshot()
    }

    fn dispatch(&self, action: Action) {
        self.store.dispatch(action).unwrap();
    }

    fn set_setting(&self, key: &str, value: impl Into<Value>) {
        let patch = SettingsPatch::new().set(key, value.into());
        self.dispatch(Action::UpdateSettings {
            patch,
            from_sync: false,
        });
    }

    fn edit(&self, edit: impl FnOnce(&mut BrowserState)) {
        let mut next = (*self.state()).clone();
        edit(&mut next);
        self.store.replace(next);
    }

    fn edit_tab(&self, id: &str, edit: impl FnOnce(&mut Tab)) {
        self.edit(|s| {
            edit(Arc::make_mut(
                Arc::make_mut(&mut s.tabs).get_mut(id).unwrap(),
            ))
        });
    }

    fn add_regular(&self, window: &str, id: &str, url: &str) {
        self.edit(|s| {
            let tid = TabId::new(id);
            let mut tab = Tab::new(tid.clone(), WindowId::new(window), profile(), url, NOW);
            tab.title = format!("{id} title");
            tab.page = TabPage::LOADED;
            Arc::make_mut(&mut s.tabs).insert(tid.clone(), Arc::new(tab));
            let win = Arc::make_mut(Arc::make_mut(&mut s.windows).get_mut(window).unwrap());
            win.tab_ids.push(tid);
        });
    }

    fn pins_by_key(&self) -> IndexMap<String, Arc<Tab>> {
        let s = self.state();
        let members = pinned_group_members(&s.groups);
        let keep = |t: &&Arc<Tab>| t.pin.is_some() || members.contains(&t.id);
        s.tabs
            .values()
            .filter(keep)
            .map(|t| (t.pin_key().to_owned(), t.clone()))
            .collect()
    }

    fn has_tab(&self, id: &str) -> bool {
        self.state().tabs.contains_key(id)
    }

    fn count_url(&self, url: &str) -> usize {
        self.state().tabs.values().filter(|t| t.url == url).count()
    }

    fn count_key(&self, key: &str) -> usize {
        let s = self.state();
        s.tabs.values().filter(|t| t.pin_key() == key).count()
    }

    fn record(&self, key: &str) -> Value {
        self.scope
            .records
            .get(key)
            .unwrap_or_else(|| panic!("{key} missing"))
            .v
            .clone()
    }

    fn live(&self, key: &str) -> Value {
        let v = self.record(key);
        assert!(!v.is_null(), "{key} was published as deleted");
        v
    }

    fn group_keyed(&self, key: &str) -> GroupId {
        let s = self.state();
        let g = s.groups.values().find(|g| g.pin_key() == key).unwrap();
        g.id.clone()
    }

    fn move_to_root(&self, key: &str, pinned: bool) {
        let group = self.group_keyed(key);
        self.dispatch(Action::MoveGroup {
            group,
            before: None,
            pinned,
            parent: None,
        });
    }

    fn send_closes_since(&self, before: &BrowserState) -> usize {
        let closes = closed_open_tabs(&before.tab_diff_snapshot(), &self.state(), false);
        record_open_tab_closes(&mut self.cx.doc.lock(), &closes);
        closes.len()
    }

    fn close_and_record(&self, tabs: Vec<TabId>) -> usize {
        let prev = self.state();
        self.dispatch(Action::CloseTabs {
            tabs,
            last_closes_window: false,
        });
        self.send_closes_since(&prev)
    }

    fn restore_closed(&self, url: &str, from_cleaned: bool, window: &str) {
        let s = self.state();
        let list = if from_cleaned {
            &s.closed.cleaned_tabs
        } else {
            &s.closed.tabs
        };
        let id = list.iter().find(|c| c.tab.url == url).unwrap().id.clone();
        self.dispatch(Action::RestoreClosed {
            id,
            window: Some(WindowId::new(window)),
        });
    }

    fn sleep_pin(&self, key: &str, url: Option<&str>) -> TabId {
        let id = self.pins_by_key()[key].id.clone();
        self.edit_tab(id.as_str(), |t| {
            if let Some(u) = url {
                t.url = u.into();
            }
            let wake = Some(format!("restore:{id}"));
            t.page = TabPage {
                wake,
                ..TabPage::ASLEEP
            };
        });
        id
    }

    fn reopenable(&self, id: &str) -> bool {
        let url = format!("https://{id}.example/");
        let s = self.state();
        s.closed
            .tabs
            .iter()
            .chain(&s.closed.cleaned_tabs)
            .any(|c| c.tab.url == url)
    }

    fn within_the_limit(&self) -> bool {
        let s = self.state();
        s.groups
            .keys()
            .all(|g| depth(&s.groups, g.as_str()) <= MAX_GROUP_DEPTH)
    }
}

fn logs(folder: &Folder) -> Vec<(String, Vec<String>)> {
    let f = folder.files.lock();
    f.iter()
        .filter_map(|(_, raw)| match parse_sync_file(raw)? {
            SyncFile::Log(l) => {
                let ops = l
                    .ops
                    .iter()
                    .map(|o| serde_json::to_string(&json!([o.k, o.v])).unwrap())
                    .collect();
                Some((l.device, ops))
            }
            SyncFile::Snapshot(_) => None,
        })
        .collect()
}

fn golden_device() -> SessionData {
    let mut data = base_state("wA", "https://home.example/", false);
    let w = WindowId::new("wA");
    let work = || {
        let f = TileFolder {
            id: "id1".into(),
            name: "Work".into(),
            renamed_at: Some(NOW),
        };
        Some(TabPin::Tile { folder: Some(f) })
    };
    let specs = [
        ("id3", "https://mail.example/", Some(TabPin::TILE)),
        ("id0", "https://cal.example/", work()),
        ("id2", "https://docs.example/", work()),
        ("id4", "https://news.example/", Some(TabPin::TILE)),
        ("id5", "https://row.example/", Some(TabPin::Row)),
        ("id6", "https://row2.example/", Some(TabPin::Row)),
        ("id8", "https://g1.example/", None),
        ("id9", "https://g2.example/", None),
    ];
    for (id, url, pin) in specs {
        let tid = TabId::new(id);
        let mut tab = Tab::new(tid.clone(), w.clone(), profile(), url, NOW);
        tab.pin = pin;
        tab.pinned_url = Some(url.into());
        data.tabs.insert(tid.clone(), tab);
        let win = data.windows.get_mut(&w).unwrap();
        let at = win.tab_ids.len() - 1;
        win.tab_ids.insert(at, tid);
    }
    let members = vec![TabId::new("id8"), TabId::new("id9")];
    let mut group = TabGroup::new(GroupId::new("id7"), w, profile(), members, NOW);
    group.pinned = true;
    group.name = "Group".into();
    data.groups.insert(GroupId::new("id7"), group);
    let chosen: Map<String, Value> = ["id3", "id0", "id2", "id4", "id5", "id6"]
        .iter()
        .map(|k| ((*k).to_owned(), json!("0mwwsalis.0000.devA")))
        .collect();
    data.pin_choices
        .insert("default".into(), Value::Object(chosen));
    data
}

fn golden() -> Vec<(String, Vec<String>)> {
    let records: Vec<Value> = serde_json::from_str(include_str!("pin-records.json")).unwrap();
    let str_of = |v: &Value| v.as_str().unwrap().to_owned();
    records
        .iter()
        .map(|r| {
            (
                str_of(&r["device"]),
                r["ops"].as_array().unwrap().iter().map(str_of).collect(),
            )
        })
        .collect()
}

fn sync_both(folder: &Folder, a: &mut Device, b: &mut Device) {
    for _ in 0..2 {
        a.sync(folder);
        b.sync(folder);
    }
}

enum PinEdit {
    Pin(TabPin),
    Join,
    Nest,
}

fn assert_mirrored_pins_converge(left: PinEdit, right: PinEdit) {
    let folder = Folder::default();
    let mut a = Device::base("devZ", "a", "https://a.example/", false);
    let mut b = Device::base("devB", "b", "https://b.example/", false);
    let mut expected = Vec::new();
    if matches!(left, PinEdit::Join) {
        a.add_regular("a", "seed", "https://seed.example/");
        a.dispatch(Action::GroupTabs {
            tabs: vec![TabId::new("seed")],
            name: "Shared".into(),
            pinned: true,
        });
        expected.push("seed".to_owned());
    }
    sync_both(&folder, &mut a, &mut b);
    let [first, second] =
        [(&a, "a-home", left), (&b, "b-home", right)].map(|(device, id, edit)| {
            let tabs = vec![TabId::new(id)];
            let root = || device.state().groups.keys().next().unwrap().clone();
            device.dispatch(match edit {
                PinEdit::Pin(pin) => Action::PinTabs {
                    tabs,
                    pin: Some(pin),
                },
                PinEdit::Join => Action::AddToGroup {
                    group: root(),
                    tabs,
                },
                PinEdit::Nest => Action::NewNestedGroup { parent: root() },
            });
            device.dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(profile()),
                url: None,
                frame: None,
            });
            let key = device
                .pins_by_key()
                .into_keys()
                .find(|k| k != "seed")
                .unwrap();
            assert_eq!(device.count_key(&key), 2);
            key
        });
    a.sync(&folder);
    b.sync(&folder);
    let position = |key: &str| b.live(&format!("{PIN_TAB}{key}"))["pos"].clone();
    assert_eq!(position(&first), position(&second));
    expected.extend([first, second]);
    sync_both(&folder, &mut a, &mut b);
    let writes = *folder.counter.lock();
    a.sync(&folder);
    b.sync(&folder);
    assert_eq!(*folder.counter.lock(), writes);
    for device in [&a, &b] {
        let state = device.state();
        for window in state.windows.values() {
            let order: Vec<_> = window
                .tab_ids
                .iter()
                .filter(|id| state.in_pinned_container(id.as_str()))
                .map(|id| state.tabs[id].pin_key())
                .collect();
            assert_eq!(order, expected);
        }
    }
}

#[test]
fn concurrent_mirrored_rows_converge() {
    assert_mirrored_pins_converge(PinEdit::Pin(TabPin::Row), PinEdit::Pin(TabPin::Row));
}

#[test]
fn concurrent_mirrored_tiles_converge() {
    assert_mirrored_pins_converge(PinEdit::Pin(TabPin::TILE), PinEdit::Pin(TabPin::TILE));
}

#[test]
fn concurrent_mirrored_group_members_converge() {
    assert_mirrored_pins_converge(PinEdit::Join, PinEdit::Join);
}

#[test]
fn concurrent_mirrored_member_and_nested_group_converge() {
    assert_mirrored_pins_converge(PinEdit::Join, PinEdit::Nest);
}

fn open_pair() -> (Folder, Device, Device) {
    let url = "https://start.example/";
    let (a, b) = (
        Device::base("devA", "wA", url, true),
        Device::base("devB", "wB", url, true),
    );
    (Folder::default(), a, b)
}

fn seed_phone(ops: Vec<(String, Value)>, sync_tabs: bool) -> (Folder, Device) {
    let folder = Folder::default();
    let ops: Vec<Value> = ops
        .into_iter()
        .enumerate()
        .map(|(i, (k, v))| json!({ "k": k, "h": format_hlc(NOW - 60_000, i as u64, "phone"), "v": v }))
        .collect();
    let payload =
        json!({"v": 1, "kind": "log", "device": "phone", "seq": 1, "at": NOW, "ops": ops});
    folder.write("p:S1", &payload.to_string()).unwrap();
    let mut mac = Device::base("mac", "wM", "https://start.example/", sync_tabs);
    mac.sync_n(&folder, 3);
    (folder, mac)
}

fn seed_deep_pinned_nest(with_top_pin: bool) -> (Folder, Device, String) {
    let mut ops = vec![(
        format!("{PIN_GROUP}P"),
        json!({"n": "Phone", "i": null, "c": null, "pos": "l"}),
    )];
    for d in 1..=PHONE_DEPTH {
        let p = if d == 1 {
            "P".into()
        } else {
            format!("N{}", d - 1)
        };
        let v = json!({"n": format!("Nest {d}"), "i": null, "c": null, "p": p});
        ops.push((format!("{PIN_NEST_GROUP}N{d}"), v));
    }
    let pin =
        |u: &str, pos: &str| json!({"g": "P", "u": u, "t": null, "i": null, "ti": "", "pos": pos});
    ops.push((
        format!("{PIN_TAB}k1"),
        pin("https://pinned-deep.example/", "l"),
    ));
    if with_top_pin {
        ops.push((
            format!("{PIN_TAB}k2"),
            pin("https://pinned-top.example/", "m"),
        ));
    }
    let deepest = format!("N{PHONE_DEPTH}");
    ops.push((format!("{PIN_NEST_TAB}k1"), json!({"g": deepest})));
    let (folder, mac) = seed_phone(ops, false);
    (folder, mac, deepest)
}

fn open_tabs_with_idle(prefix: &str, count: usize) -> (Folder, Device, Device, Vec<String>) {
    const HOUR: i64 = 60 * 60 * 1000;
    let (folder, mut a, mut b) = open_pair();
    let ids: Vec<String> = (1..=count).map(|n| format!("{prefix}{n}")).collect();
    for id in &ids {
        a.add_regular("wA", id, &format!("https://{id}.example/"));
    }
    a.edit(|s| {
        for id in &ids {
            let tab = Arc::make_mut(Arc::make_mut(&mut s.tabs).get_mut(id.as_str()).unwrap());
            tab.last_active_at = NOW - 13 * HOUR;
        }
    });
    sync_both(&folder, &mut a, &mut b);
    assert!(ids.iter().all(|id| b.has_tab(id)));
    (folder, a, b, ids)
}

#[test]
fn pins_publish_arrive_unloaded_update_reopen_url_and_unpin() {
    let folder = Folder::default();
    let mut a = Device::new("devA", golden_device());
    a.sync(&folder);
    assert_eq!(logs(&folder)[..2], golden()[..2]);
    assert!(a.state().persisted.pin_choices.get("default").is_none());

    let mut b = Device::base("devB", "wB", "https://b-home.example/", false);
    sync_both(&folder, &mut a, &mut b);
    let pins = b.pins_by_key();
    for key in ["id3", "id0", "id2", "id4", "id5", "id6", "id8", "id9"] {
        assert!(pins[key].page.is_asleep() && pins[key].window_id.as_str() == "wB");
    }
    assert!(pins["id5"].pin == Some(TabPin::Row) && pins["id3"].pin == Some(TabPin::TILE));
    let folder_name = pins["id0"]
        .pin
        .as_ref()
        .and_then(TabPin::folder)
        .map(|f| f.name.as_str());
    assert_eq!(folder_name, Some("Work"));
    let s = b.state();
    let group = s
        .groups
        .values()
        .find(|g| g.pinned && g.pin_key() == "id7")
        .unwrap();
    assert_eq!((group.name.as_str(), group.tab_ids.len()), ("Group", 2));
    assert_eq!(
        pins["id8"].pinned_url.as_deref(),
        Some("https://g1.example/")
    );
    let order: Vec<_> = s.windows["wB"]
        .tab_ids
        .iter()
        .map(|t| s.tabs[t].pin_key().to_owned())
        .collect();
    assert_eq!(
        order,
        [
            "id3", "id0", "id2", "id4", "id5", "id6", "id8", "id9", "wB-home"
        ]
    );
    let before = b.state();
    b.sync(&folder);
    assert_eq!(*before.tabs, *b.state().tabs);

    let away = "https://mail.example/inbox/42";
    b.set_setting("pinnedTabsReopenAtPinnedUrl", false);
    let mail = b.sleep_pin("id3", Some(away));
    for (title, reopen) in [("Renamed", false), ("Renamed again", true)] {
        b.set_setting("pinnedTabsReopenAtPinnedUrl", reopen);
        let tab = a.pins_by_key()["id6"].id.clone();
        a.dispatch(Action::RenameTab {
            tab,
            title: Some(title.into()),
        });
        sync_both(&folder, &mut a, &mut b);
        assert_eq!(b.pins_by_key()["id6"].custom_title.as_deref(), Some(title));
        assert_eq!(b.state().tabs[&mail].url, away);
    }

    let route = "https://mail.example/#/inbox";
    let mail = b.sleep_pin("id3", None);
    let tab = a.pins_by_key()["id3"].id.clone();
    a.dispatch(Action::SetPinnedUrl {
        tab,
        url: Some(route.into()),
    });
    sync_both(&folder, &mut a, &mut b);
    let t = &b.state().tabs[&mail];
    assert!(t.pinned_url.as_deref() == Some(route) && t.url == route);
    assert!(t.page.is_asleep() && t.page.wake.is_none());

    a.dispatch(Action::SetPin {
        tab: TabId::new("id5"),
        pin: None,
    });
    a.edit_tab("id4", |t| t.pin = Some(TabPin::Row));
    sync_both(&folder, &mut a, &mut b);
    let pins = b.pins_by_key();
    assert!(!pins.contains_key("id5") && b.count_key("id5") == 0);
    assert_eq!(pins["id4"].pin, Some(TabPin::Row));
}

#[test]
fn parked_pins_nocolor_groups_and_concurrent_local_tabs_survive_sync() {
    let folder = Folder::default();
    let mut a = Device::new("devA", golden_device());
    let mut data = base_state("wB", "https://b-home.example/", false);
    let other_id = ProfileId::new("other");
    let mut other = Profile::new(other_id.clone(), "Work", ProfileColor::Plum, NOW);
    other.created_at = NOW;
    data.profiles.insert(other_id.clone(), other);
    data.profile_order.push(other_id.clone());
    let home = TabId::new("wB-home");
    data.tabs.get_mut(&home).unwrap().profile_id = other_id.clone();
    let win = data.windows.get_mut(&WindowId::new("wB")).unwrap();
    win.profile_id = other_id.clone();
    win.active_tab_ids = [(other_id, home)].into_iter().collect();
    let mut b = Device::new("devB", data);
    sync_both(&folder, &mut a, &mut b);
    let s = b.state();
    let park = &s.persisted.parked_pins[&profile()];
    let keys: Vec<&str> = park.tabs.iter().map(|p| p.id.as_str()).collect();
    assert!(keys.contains(&"id3") && keys.contains(&"id8"));
    assert!(
        park.groups
            .iter()
            .any(|g| g.id == "id7" && g.name == "Group")
    );
    assert!(
        !s.tabs
            .values()
            .any(|t| t.profile_id == profile() && t.pin.is_some())
    );

    let folder = Folder::default();
    let mut data = golden_device();
    data.groups.get_mut(&GroupId::new("id7")).unwrap().color = Some(GroupColor::NoColor);
    let mut a = Device::new("devA", data);
    let mut b = Device::base("devB", "wB", "https://b-home.example/", false);
    sync_both(&folder, &mut a, &mut b);
    let ops: Vec<String> = logs(&folder).into_iter().flat_map(|(_, ops)| ops).collect();
    assert!(ops.contains(&r#"["pgc:id7","none"]"#.to_owned()));
    assert!(
        ops.contains(&r#"["pin:g:id7",{"n":"Group","i":null,"c":null,"pos":"zl"}]"#.to_owned())
    );
    let s = b.state();
    let g = s.groups.values().find(|g| g.pin_key() == "id7").unwrap();
    assert_eq!(g.color, Some(GroupColor::NoColor));

    let folder = Folder::default();
    let mut a = Device::new("devA", golden_device());
    let mut b = Device::base("devB", "wB", "https://b-home.example/", false);
    a.sync(&folder);
    let mut opened = false;
    *b.cx.host.before_install.lock() = Some(Box::new(move |store: &BrowserStore| {
        if std::mem::replace(&mut opened, true) {
            return;
        }
        let mut next = (*store.snapshot()).clone();
        let (id, w) = (TabId::new("local-new"), WindowId::new("wB"));
        let tab = Tab::new(
            id.clone(),
            w.clone(),
            profile(),
            "https://local.example/",
            NOW,
        );
        Arc::make_mut(&mut next.tabs).insert(id.clone(), Arc::new(tab));
        Arc::make_mut(Arc::make_mut(&mut next.windows).get_mut(&w).unwrap())
            .tab_ids
            .push(id);
        store.replace(next);
    }));
    b.sync(&folder);
    *b.cx.host.before_install.lock() = None;
    let s = b.state();
    let local = TabId::new("local-new");
    assert!(s.tabs.contains_key(&local) && s.windows["wB"].tab_ids.contains(&local));
    assert!(b.pins_by_key().contains_key("id3"));
}

#[test]
fn open_tabs_sync_close_mass_close_retire_and_leave_unowned_records() {
    let (folder, mut a, mut b) = open_pair();
    a.add_regular("wA", "t1", "https://one.example/");
    sync_both(&folder, &mut a, &mut b);
    let otab = format!("{OPEN_TAB}t1");
    assert_eq!(
        serde_json::to_string(&a.record(&otab)).unwrap(),
        r#"{"u":"https://one.example/","t":"t1 title","pos":"l","g":null,"a":1794999960000}"#
    );
    let arrived = b.state().tabs.get("t1").cloned().unwrap();
    assert!(arrived.page.kind == PageKind::Idle && arrived.url == "https://one.example/");
    let prev = a.state();
    a.dispatch(Action::CloseTabs {
        tabs: vec![TabId::new("t1")],
        last_closes_window: false,
    });
    let closed = closed_open_tabs(&prev, &a.state(), false);
    assert_eq!(closed, [(profile(), "t1".to_owned())]);
    record_open_tab_closes(&mut a.cx.doc.lock(), &closed);
    sync_both(&folder, &mut a, &mut b);
    assert!(a.record(&otab).is_null() && !b.has_tab("t1") && a.cx.doc_extra("tabCloses").is_none());

    let _started = crate::telemetry::test_client::start(true);
    let taken = || {
        let counts = telemetry::counts::take(telemetry::consent_now().as_ref());
        counts
            .get("sync_open_tabs_mass_close_sends")
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let folder = Folder::default();
    let mut a = Device::base("devA", "wA", "https://start.example/", true);
    let ids: Vec<String> = (1..=6).map(|n| format!("m{n}")).collect();
    for id in &ids {
        a.add_regular("wA", id, &format!("https://{id}.example/"));
    }
    a.sync(&folder);
    taken();
    a.close_and_record(ids[..4].iter().map(|id| TabId::new(id.as_str())).collect());
    a.sync(&folder);
    assert_eq!(taken(), 0);
    for id in ["m7", "m8", "m9"] {
        a.add_regular("wA", id, &format!("https://{id}.example/"));
    }
    a.sync(&folder);
    taken();
    let mut five: Vec<_> = ids[4..].iter().map(|id| TabId::new(id.as_str())).collect();
    five.extend(["m7", "m8", "m9"].map(TabId::new));
    assert_eq!(a.close_and_record(five), 5);
    a.sync(&folder);
    assert_eq!(taken(), 1);

    let (folder, mut a, mut b) = open_pair();
    a.add_regular("wA", "t1", "https://one.example/");
    sync_both(&folder, &mut a, &mut b);
    a.edit(|s| {
        let prof = Arc::make_mut(Arc::make_mut(&mut s.profiles).get_mut(&profile()).unwrap());
        prof.sync_tabs = false;
    });
    a.cx.set_link_extra(&profile(), "tabsRetire", Some(Value::Bool(true)));
    let flag = SyncRecord {
        h: a.clock.tick(),
        v: json!({ "on": false }),
        o: ("devA".into(), 1),
    };
    a.cx.app_records = Arc::new([("ptab:S1".to_owned(), flag)].into_iter().collect());
    a.sync(&folder);
    assert!(a.record(OPEN_TABS_ON) == json!({ "on": false }) && a.record(&otab).is_null());
    b.sync(&folder);
    assert!(b.has_tab("t1") && a.has_tab("t1"));

    let folder = Folder::default();
    let mut a = Device::base("devA", "wA", "https://start.example/", true);
    let mut b = Device::base("devB", "wB", "https://b-home.example/", false);
    a.add_regular("wA", "t1", "https://one.example/");
    a.sync(&folder);
    b.sync_n(&folder, 2);
    assert!(!b.record(&otab).is_null() && !b.has_tab("t1"));
    assert!(
        !logs(&folder)
            .iter()
            .any(|(d, ops)| d == "devB" && ops.iter().any(|o| o.contains("otab:")))
    );
}

#[test]
fn phone_deep_trees_round_trip_and_preserve_folded_groups_on_move() {
    let mut ops = vec![(OPEN_TABS_ON.to_owned(), json!({"on": true}))];
    for d in 0..PHONE_DEPTH {
        let p = d
            .checked_sub(1)
            .map_or(Value::Null, |p| json!(format!("G{p}")));
        let v = json!({"n": format!("Level {d}"), "i": null, "c": null, "p": p});
        ops.push((format!("{OPEN_GROUP}G{d}"), v));
    }
    let deepest = format!("G{}", PHONE_DEPTH - 1);
    let tab_key = format!("{OPEN_TAB}phone-tab");
    let v = json!({"u": "https://deep.example/", "t": "Deep", "pos": "l", "g": deepest, "a": NOW - 60_000});
    ops.push((tab_key.clone(), v));
    let (folder, mut mac) = seed_phone(ops, true);
    assert!(mac.count_url("https://deep.example/") > 0 && mac.within_the_limit());
    let mut other = Device::base("other", "wO", "https://start.example/", true);
    other.sync_n(&folder, 2);
    for dev in [&mac, &other] {
        for d in 0..PHONE_DEPTH {
            let group = dev.live(&format!("{OPEN_GROUP}G{d}"));
            let parent = d
                .checked_sub(1)
                .map_or(Value::Null, |p| json!(format!("G{p}")));
            assert_eq!(group["p"], parent);
        }
        assert_eq!(dev.record(&tab_key)["g"], json!(deepest));
    }
    mac.add_regular("wM", "keep", "https://keep.example/");
    let group = mac.group_keyed("G0");
    mac.dispatch(Action::AddToGroup {
        group,
        tabs: vec![TabId::new("keep")],
    });
    mac.sync(&folder);
    mac.cx.memory.lock().clear();
    mac.move_to_root("G1", false);
    assert!(mac.within_the_limit());
    mac.sync_n(&folder, 3);
    for d in 0..PHONE_DEPTH {
        mac.live(&format!("{OPEN_GROUP}G{d}"));
    }
    assert_eq!(mac.live(&format!("{OPEN_GROUP}G1"))["p"], Value::Null);
    assert_eq!(mac.record(&tab_key)["g"], json!(deepest));
    let s = mac.state();
    let local = s
        .tabs
        .values()
        .find(|t| t.url == "https://deep.example/")
        .unwrap()
        .id
        .clone();
    mac.dispatch(Action::RemoveFromGroups {
        tabs: vec![local.clone()],
    });
    mac.sync_n(&folder, 2);
    let moved = mac.record(&tab_key)["g"].clone();
    assert_ne!(moved, json!(deepest));
    let holder = mac.group_keyed(moved.as_str().unwrap());
    assert!(mac.state().groups[&holder].tab_ids.contains(&local));

    let (folder, mac, deepest) = seed_deep_pinned_nest(false);
    assert!(mac.count_url("https://pinned-deep.example/") > 0 && mac.within_the_limit());
    let mut other = Device::base("other", "wO", "https://start.example/", false);
    other.sync_n(&folder, 2);
    for dev in [&mac, &other] {
        for d in 1..=PHONE_DEPTH {
            dev.live(&format!("{PIN_NEST_GROUP}N{d}"));
        }
        assert_eq!(
            dev.record(&format!("{PIN_NEST_TAB}k1"))["g"],
            json!(deepest)
        );
    }

    let (folder, mut mac, deepest) = seed_deep_pinned_nest(true);
    mac.cx.memory.lock().clear();
    mac.move_to_root("N1", true);
    assert!(mac.within_the_limit());
    mac.sync_n(&folder, 3);
    for d in 2..=PHONE_DEPTH {
        mac.live(&format!("{PIN_NEST_GROUP}N{d}"));
    }
    assert_eq!(
        mac.record(&format!("{PIN_NEST_TAB}k1"))["g"],
        json!(deepest)
    );
}

#[test]
fn folded_folders_with_no_saved_note_survive_a_parent_moving() {
    let (folder, mut mac, _) = seed_deep_pinned_nest(true);
    mac.scope.other.shift_remove("foldedGroups");
    mac.edit(|s| {
        Arc::make_mut(&mut s.persisted)
            .extra
            .shift_remove("foldedGroups");
    });
    mac.cx.memory.lock().clear();
    mac.move_to_root("N1", true);
    mac.sync_n(&folder, 3);
    for d in 2..=PHONE_DEPTH {
        mac.live(&format!("{PIN_NEST_GROUP}N{d}"));
    }
}

#[test]
fn auto_cleanup_remote_close_and_shared_window_cleanup_preserve_open_tabs() {
    let (folder, mut a, mut b, ids) = open_tabs_with_idle("w", 6);
    let before_sweep = b.state();
    let _timer = crate::auto_clean_up::start_with(&b.store, Box::new(|| NOW)).unwrap();
    b.set_setting("cleanUpInactiveTabsAfterMinutes", 720.0);
    let deadline = Instant::now() + Duration::from_secs(10);
    while ids.iter().any(|id| b.has_tab(id)) {
        assert!(Instant::now() < deadline, "B's timer never swept idle tabs");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ids.iter().all(|id| b.reopenable(id)) && b.send_closes_since(&before_sweep) == 0);
    sync_both(&folder, &mut b, &mut a);
    assert!(ids.iter().all(|id| a.has_tab(id)));
    a.edit_tab("w1", |t| t.title = "edited on A".into());
    sync_both(&folder, &mut a, &mut b);
    assert!(
        ids.iter()
            .all(|id| b.count_url(&format!("https://{id}.example/")) == 0)
    );

    let (url, moved) = ("https://w2.example/", "https://w2.example/moved-on-a");
    a.edit_tab("w2", |t| t.url = moved.into());
    sync_both(&folder, &mut a, &mut b);
    b.restore_closed(url, true, "wB");
    sync_both(&folder, &mut b, &mut a);
    assert!(b.count_key("w2") == 1 && b.count_url(url) + b.count_url(moved) == 1);
    assert!(a.count_key("w2") == 1 && a.count_url(url) == 0 && a.count_url(moved) == 1);

    let (folder, mut a, mut b, ids) = open_tabs_with_idle("c", 6);
    let tids = ids.iter().map(|id| TabId::new(id.as_str())).collect();
    assert_eq!(b.close_and_record(tids), ids.len());
    sync_both(&folder, &mut b, &mut a);
    assert!(ids.iter().all(|id| !a.has_tab(id) && a.reopenable(id)));
    let url = "https://c1.example/";
    a.restore_closed(url, false, "wA");
    let s = a.state();
    assert_ne!(
        s.tabs.values().find(|t| t.url == url).unwrap().pin_key(),
        "c1"
    );
    sync_both(&folder, &mut a, &mut b);
    assert!(b.count_url(url) > 0);

    let a = Device::base("devA", "wA", "https://start.example/", true);
    let open = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(profile()),
        url: None,
        frame: None,
    };
    a.dispatch(open);
    a.add_regular("wA", "s1", "https://shared.example/");
    a.set_setting("shareTabsAcrossWindows", true);
    assert!(a.count_key("s1") >= 2);
    let before = a.state();
    a.dispatch(Action::CleanUpTabs {
        tabs: vec![TabId::new("s1")],
    });
    assert_eq!(a.count_key("s1"), 0);
    assert!(closed_open_tabs(&before, &a.state(), false).is_empty());
}

#[test]
fn a_cleaned_up_tab_stays_closed_here_and_open_elsewhere_after_clearing_the_history() {
    for deleted_elsewhere in [false, true] {
        let (folder, mut a, mut b) = open_pair();
        a.add_regular("wA", "t1", "https://one.example/");
        sync_both(&folder, &mut a, &mut b);
        assert!(b.has_tab("t1"));
        let before = a.state();
        a.dispatch(Action::CleanUpTabs {
            tabs: vec![TabId::new("t1")],
        });
        assert_eq!(a.send_closes_since(&before), 0);
        if deleted_elsewhere {
            a.edit(|s| {
                let pages = ["https://one.example/".to_owned()];
                forget_removed_pages(s, &profile(), Removed::Pages(&pages), &|_| true);
            });
        } else {
            a.dispatch(Action::ClearHistory {
                profile: profile(),
                since: None,
                until: NOW,
            });
        }
        assert!(a.reopenable("one"));
        for _ in 0..3 {
            sync_both(&folder, &mut a, &mut b);
        }
        assert!(!a.has_tab("t1") && b.has_tab("t1"));
        assert_eq!(a.count_url("https://one.example/"), 0);
    }
}

#[test]
fn a_pinned_local_file_keeps_its_place_while_others_change_what_is_around_it() {
    for file in ["id3", "id4", "id5", "id8", "id9"] {
        let folder = Folder::default();
        let mut a = Device::new("devA", golden_device());
        let mut b = Device::base("devB", "wB", "https://b-home.example/", false);
        a.edit_tab(file, |t| {
            t.url = "file:///Users/ann/Taxes.pdf".into();
            t.pinned_url = Some(t.url.clone());
        });
        let place = |d: &Device| {
            let s = d.state();
            (
                s.windows["wA"].tab_ids.clone(),
                s.groups["id7"].tab_ids.clone(),
                s.tabs[file].pin.clone(),
            )
        };
        let before = place(&a);
        for turn in 0..3 {
            a.sync_n(&folder, 2);
            b.sync_n(&folder, 2);
            for other in ["id0", "id6", "id8", "id9"]
                .iter()
                .filter(|id| **id != file)
            {
                let there = b.pins_by_key()[*other].id.clone();
                b.edit_tab(there.as_str(), |t| {
                    t.custom_title = Some(format!("{other} renamed {turn}"));
                });
            }
            b.sync_n(&folder, 2);
            a.sync_n(&folder, 2);
            assert_eq!(place(&a), before, "{file}, turn {turn}");
        }
        assert!(!b.pins_by_key().contains_key(file), "{file}");
        let sent = format!("{:?}", *folder.files.lock());
        assert!(!sent.contains("Taxes"), "{file}");
    }
}

#[test]
fn a_synced_pin_that_becomes_a_local_file_keeps_what_its_computer_says() {
    let folder = Folder::default();
    let mut a = Device::new("devA", golden_device());
    let mut b = Device::base("devB", "wB", "https://b-home.example/", false);
    a.sync_n(&folder, 2);
    b.sync_n(&folder, 2);
    a.edit_tab("id8", |t| {
        t.url = "file:///Users/ann/Taxes.pdf".into();
        t.pinned_url = Some(t.url.clone());
        t.custom_title = Some("Mine".into());
    });
    a.sync_n(&folder, 2);
    let there = b.pins_by_key()["id9"].id.clone();
    b.edit_tab(there.as_str(), |t| t.custom_title = Some("Theirs".into()));
    b.sync_n(&folder, 2);
    a.sync_n(&folder, 2);
    let s = a.state();
    assert_eq!(s.tabs["id9"].custom_title.as_deref(), Some("Theirs"));
    assert_eq!(s.tabs["id8"].custom_title.as_deref(), Some("Mine"));
    assert_eq!(s.tabs["id8"].pin_home(), "file:///Users/ann/Taxes.pdf");
    assert_eq!(s.groups["id7"].tab_ids.len(), 2);
    assert_eq!(b.pins_by_key()["id8"].url, "https://g1.example/");
    assert!(!format!("{:?}", *folder.files.lock()).contains("Taxes"));
}

#[test]
fn a_pinned_local_file_never_leaves_and_is_never_taken_away() {
    let folder = Folder::default();
    let mut a = Device::base("devA", "wA", "https://a-home.example/", false);
    let mut b = Device::base("devB", "wB", "https://b-home.example/", false);
    for (id, url) in [
        ("file", "file:///Users/ann/Taxes.pdf"),
        ("web", "https://pinned.example/"),
    ] {
        a.add_regular("wA", id, url);
        a.edit_tab(id, |t| {
            t.pin = Some(TabPin::TILE);
            t.pinned_url = Some(url.into());
        });
    }
    for _ in 0..3 {
        a.sync(&folder);
        b.sync(&folder);
    }
    assert_eq!(b.count_url("https://pinned.example/"), 1);
    assert!(a.has_tab("file"));
    let files = folder.files.lock();
    let sent = format!("{:?}", *files);
    assert!(sent.contains("pinned.example") && !sent.contains("Taxes"));
}

#[test]
fn a_grouped_web_pin_showing_a_local_file_only_sends_the_web_address() {
    for id in ["id3", "id8"] {
        let folder = Folder::default();
        let mut a = Device::new("devA", golden_device());
        let home = a.state().tabs[id].pin_home().to_owned();
        a.edit_tab(id, |t| {
            t.url = "file:///private/Taxes.pdf".into();
            t.title = "Taxes.pdf".into();
        });
        a.sync_n(&folder, 2);
        assert_eq!(a.live(&format!("{PIN_TAB}{id}"))["u"], home);
        assert!(!format!("{:?}", *folder.files.lock()).contains("Taxes"));
    }
}

#[test]
fn local_file_members_survive_a_peer_removing_the_group_or_only_syncing() {
    for only_files in [false, true] {
        let folder = Folder::default();
        let mut a = Device::new("devA", golden_device());
        let mut b = Device::base("devB", "wB", "https://b-home.example/", false);
        b.sync_n(&folder, 2);
        for id in ["id8", "id9"]
            .into_iter()
            .take(if only_files { 2 } else { 1 })
        {
            a.edit_tab(id, |t| {
                t.url = format!("FiLe:///private/{id}.pdf");
                t.pinned_url = Some(t.url.clone());
            });
        }
        sync_both(&folder, &mut a, &mut b);
        if only_files {
            assert!(!b.scope.records.contains_key(&format!("{PIN_GROUP}id7")));
            let there = b.pins_by_key()["id3"].id.clone();
            b.edit_tab(there.as_str(), |t| t.custom_title = Some("Updated".into()));
        } else {
            b.move_to_root("id7", false);
        }
        b.sync_n(&folder, 2);
        a.sync_n(&folder, 2);
        let state = a.state();
        if only_files {
            assert_eq!(state.groups["id7"].tab_ids.len(), 2);
            assert_eq!(state.tabs["id3"].custom_title.as_deref(), Some("Updated"));
        } else {
            assert!(!state.groups.contains_key("id7"));
            assert!(state.tabs["id8"].pin.is_some());
        }
        assert_eq!(state.tabs["id8"].pin_home(), "FiLe:///private/id8.pdf");
        assert!(!format!("{:?}", *folder.files.lock()).contains("private/"));
    }
}

#[test]
fn local_file_pins_never_publish_a_nested_position_or_withdraw_an_old_one() {
    for previously_synced in [false, true] {
        let folder = Folder::default();
        let mut data = golden_device();
        let mut inner = TabGroup::new(
            GroupId::new("inner"),
            WindowId::new("wA"),
            profile(),
            vec![TabId::new("id8")],
            NOW,
        );
        inner.pinned = true;
        inner.parent_id = Some(GroupId::new("id7"));
        data.groups.insert(inner.id.clone(), inner);
        let mut a = Device::new("devA", data);
        let keys = [PIN_TAB, PIN_NEST_TAB, pinned::PIN_HOME].map(|prefix| format!("{prefix}id8"));
        if previously_synced {
            a.sync_n(&folder, 2);
            for k in &keys {
                a.live(k);
            }
        }
        let before = keys
            .each_ref()
            .map(|k| a.scope.records.get(k).map(|r| r.h.clone()));
        a.edit_tab("id8", |t| {
            t.url = "file:///private/Taxes.pdf".into();
            t.pinned_url = Some(t.url.clone());
        });
        a.sync_n(&folder, 3);
        assert_eq!(
            keys.each_ref()
                .map(|k| a.scope.records.get(k).map(|r| r.h.clone())),
            before
        );
        assert!(!format!("{:?}", *folder.files.lock()).contains("Taxes"));
    }
}
