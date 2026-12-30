use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use parking_lot::Mutex;
use serde_json::{Value, json};
use state::actions::{Action, GroupPatch, NewTab, PageUpdate, ProfilePatch};
use state::groups::GroupColor;
use state::ids::{FIXED_IDS, IdGen};
use state::model::TabPin;
use state::persistence::session::{LoadOptions, SessionData};
use state::settings::SettingsPatch;
use state::sync::{ProfileLink, SyncDoc};
use state::sync_engine::scope::{
    Adapter, ApplyRecords, ExtractContext, Extraction, Listing, ScopeOptions, ScopeState,
    SyncScopeArgs, Transport, TransportError, start_rebase, sync_scope,
};
use state::sync_engine::{Clock, IndexMap, IndexSet};
use state::windows::WindowKind;
use state::{BrowserState, BrowserStore, GroupId, ProfileId, TabId, WindowId};
use sync::adapters::data_engine::{DataEngine, install};
use sync::adapters::{self, AdapterMemory, CycleContext, CycleView, pinned, tabs};
use sync::host::SyncHost;
use sync::pin_choices;
use zeroize::Zeroizing;

const START: i64 = 1_795_624_452_665;
const SCOPE: &str = "p:shared";
const APP: &str = "app";
const NAMES: [&str; 3] = ["alice", "bob", "carol"];

thread_local! {
    static MONOTONIC: Cell<f64> = const { Cell::new(0.0) };
}

pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    None,
    WriteFails,
    LostAck,
    Late,
    FolderGone,
    PullFails,
}

#[derive(Clone, Copy, Debug)]
pub enum Edit {
    Open,
    Close,
    CleanUp,
    UndoCleanUp,
    Navigate,
    Title,
    Rename,
    Move,
    Tile,
    Row,
    Unpin,
    Folder,
    PinnedFolder,
    JoinFolder,
    LeaveFolder,
    NestFolder,
    LookOfFolder,
    Ungroup,
    TileFolder,
    Letters,
    Home,
    Sleep,
    OpenWindow,
    CloseWindow,
    ShareTabs,
    SyncPins,
    SyncTabs,
    Visit,
    ForgetVisit,
    Bookmark,
    Icon,
    ReopenPins,
}

pub const EDITS: [Edit; 32] = [
    Edit::Open,
    Edit::Close,
    Edit::CleanUp,
    Edit::UndoCleanUp,
    Edit::Navigate,
    Edit::Title,
    Edit::Rename,
    Edit::Move,
    Edit::Tile,
    Edit::Row,
    Edit::Unpin,
    Edit::Folder,
    Edit::PinnedFolder,
    Edit::JoinFolder,
    Edit::LeaveFolder,
    Edit::NestFolder,
    Edit::LookOfFolder,
    Edit::Ungroup,
    Edit::TileFolder,
    Edit::Letters,
    Edit::Home,
    Edit::Sleep,
    Edit::OpenWindow,
    Edit::CloseWindow,
    Edit::ShareTabs,
    Edit::SyncPins,
    Edit::SyncTabs,
    Edit::Visit,
    Edit::ForgetVisit,
    Edit::Bookmark,
    Edit::Icon,
    Edit::ReopenPins,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PinEdit {
    GoOn(usize),
    Sleep,
    Wake,
    IntoFolder(usize),
    IntoSameFolder,
    OutOfFolder,
    Tile,
    Rename(usize),
    Icon(usize),
    Home(usize),
    Remove,
}

impl PinEdit {
    pub fn all(n: usize) -> [PinEdit; 11] {
        [
            PinEdit::GoOn(n),
            PinEdit::Sleep,
            PinEdit::Wake,
            PinEdit::IntoFolder(n),
            PinEdit::IntoSameFolder,
            PinEdit::OutOfFolder,
            PinEdit::Tile,
            PinEdit::Rename(n),
            PinEdit::Icon(n),
            PinEdit::Home(n),
            PinEdit::Remove,
        ]
    }

    fn random(rng: &mut Rng) -> PinEdit {
        let n = rng.below(4);
        match rng.below(14) {
            0..4 => PinEdit::GoOn(n),
            4 | 5 => PinEdit::Sleep,
            6 => PinEdit::Wake,
            7 => PinEdit::IntoFolder(n),
            8 => PinEdit::OutOfFolder,
            9 => PinEdit::Tile,
            10 => PinEdit::Rename(n),
            11 => PinEdit::Icon(n),
            12 => PinEdit::Home(n),
            _ => PinEdit::Remove,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Step {
    Edit(usize, Edit, usize),
    Pin(usize, PinEdit, usize),
    CycleWhile(usize, PinEdit, usize),
    Cycle(usize, Fault),
    Restart(usize),
    Rebase(usize),
    Wait(i64),
}

impl Step {
    pub fn random_with_pins(rng: &mut Rng, devices: usize) -> Step {
        let (device, pick) = (rng.below(devices), rng.below(4));
        match rng.below(20) {
            0..7 => Step::Pin(device, PinEdit::random(rng), pick),
            7 | 8 => {
                let edits = [PinEdit::GoOn(pick), PinEdit::Sleep, PinEdit::Rename(pick)];
                Step::CycleWhile(device, edits[rng.below(edits.len())], pick)
            }
            _ => Step::random(rng, devices),
        }
    }

    pub fn random(rng: &mut Rng, devices: usize) -> Step {
        let device = rng.below(devices);
        match rng.below(21) {
            0..7 => Step::Edit(device, EDITS[rng.below(EDITS.len())], rng.below(64)),
            7..16 => Step::Cycle(device, Fault::None),
            16 | 17 => {
                let faults = [
                    Fault::WriteFails,
                    Fault::LostAck,
                    Fault::Late,
                    Fault::FolderGone,
                    Fault::PullFails,
                ];
                Step::Cycle(device, faults[rng.below(faults.len())])
            }
            18 => Step::Restart(device),
            19 => Step::Rebase(device),
            _ => Step::Wait([15_000, 61_000, 11 * 60_000, 86_400_000, -3_600_000][rng.below(5)]),
        }
    }
}

type Meanwhile = Box<dyn FnOnce() + Send>;

struct Vault {
    files: Mutex<BTreeMap<String, BTreeMap<String, String>>>,
    fault: Mutex<Fault>,
    meanwhile: Mutex<Option<Meanwhile>>,
}

impl Vault {
    fn gone(&self) -> Result<(), TransportError> {
        match *self.fault.lock() {
            Fault::FolderGone => Err(TransportError::Unreadable("gone".into())),
            _ => Ok(()),
        }
    }
}

impl Transport for Vault {
    fn write(&self, scope: &str, payload: &str) -> Result<String, TransportError> {
        self.gone()?;
        let fault = *self.fault.lock();
        if fault == Fault::WriteFails {
            return Err(TransportError::Failed("disk full".into()));
        }
        let mut all = self.files.lock();
        let files = all.entry(scope.into()).or_default();
        let id = format!("F{:025}", files.len() + 1);
        files.insert(id.clone(), payload.into());
        if fault == Fault::LostAck {
            return Err(TransportError::Failed("lost acknowledgement".into()));
        }
        Ok(id)
    }

    fn read(&self, scope: &str, known: &[String]) -> Result<Listing, TransportError> {
        self.gone()?;
        if scope == SCOPE {
            let edit = self.meanwhile.lock().take();
            if let Some(edit) = edit {
                edit();
            }
        }
        if scope == SCOPE && *self.fault.lock() == Fault::PullFails {
            return Err(TransportError::Unreadable("gone".into()));
        }
        let late = *self.fault.lock() == Fault::Late;
        let mut listing = Listing::default();
        for (id, payload) in self.files.lock().get(scope).into_iter().flatten() {
            if !known.contains(id) {
                if late {
                    listing.pending.push(id.clone());
                } else {
                    listing.files.push((id.clone(), payload.clone()));
                }
            }
            listing.present.push(id.clone());
        }
        Ok(listing)
    }

    fn remove(&self, _: &str, _: &[String]) -> Result<(), TransportError> {
        Ok(())
    }
}

struct Engine;

impl DataEngine for Engine {
    fn call(&self, _: &ProfileId, name: &str, _: Value) -> Option<Value> {
        Some(match name {
            "ac_extensions_sync_state" => json!({"extensions": [], "pending": [], "queued": []}),
            _ => json!({"ok": true}),
        })
    }

    fn call_secret(&self, _: &ProfileId, _: &str, _: Value) -> Option<Zeroizing<String>> {
        None
    }
}

struct Counted {
    inner: Box<dyn Adapter>,
    always: bool,
    extracts: Arc<AtomicUsize>,
}

impl Adapter for Counted {
    fn prefix(&self) -> &str {
        self.inner.prefix()
    }

    fn extract(&mut self, cx: &ExtractContext) -> Option<Extraction> {
        let ours = matches!(
            self.inner.prefix(),
            "pin"
                | pinned::PIN_ROW
                | pinned::PIN_ORDER
                | pinned::GROUP_LOOK
                | pinned::PIN_HOME
                | pinned::PIN_LETTERS
                | pinned::TILE_FOLDER
                | pinned::open_tabs::OPEN_TABS
        );
        let found = self.inner.extract(cx);
        let built = usize::from(ours && found.is_some());
        self.extracts.fetch_add(built, Ordering::Relaxed);
        found
    }

    fn apply(
        &mut self,
        visible: &IndexMap<String, Value>,
        changed: &IndexSet<String>,
        records: &ApplyRecords,
    ) -> bool {
        self.inner.apply(visible, changed, records)
    }

    fn apply_waits(&self) -> bool {
        self.inner.apply_waits()
    }

    fn edited_at(&self, value: &Value) -> Option<i64> {
        self.inner.edited_at(value)
    }

    fn extracts_only_from(&self) -> Option<u64> {
        self.inner.extracts_only_from()
    }

    fn settles_from(&self, cx: &ExtractContext) -> Option<String> {
        (!self.always).then(|| self.inner.settles_from(cx))?
    }

    fn adopt_remote_on_join(&self) -> bool {
        self.inner.adopt_remote_on_join()
    }

    fn publish_after_pull(&self) -> bool {
        self.inner.publish_after_pull()
    }

    fn session_backed(&self) -> bool {
        self.inner.session_backed()
    }

    fn extract_uses_base(&self) -> bool {
        self.inner.extract_uses_base()
    }

    fn saves_whole(&self) -> bool {
        self.inner.saves_whole()
    }
}

struct Device {
    name: &'static str,
    now: Arc<AtomicI64>,
    store: Arc<BrowserStore>,
    doc: Arc<Mutex<SyncDoc>>,
    app: ScopeState,
    data: ScopeState,
    clock: Clock,
    memory: Arc<Mutex<AdapterMemory>>,
    launches: usize,
    cycles: u32,
    always: bool,
    extracts: Arc<AtomicUsize>,
    outcome: String,
    nav_ids: BTreeMap<u64, u64>,
}

fn profile() -> ProfileId {
    ProfileId::default_profile()
}

fn new_memory() -> Arc<Mutex<AdapterMemory>> {
    Arc::default()
}

impl Device {
    fn new(name: &'static str, now: &Arc<AtomicI64>, always: bool, shares_tabs: bool) -> Device {
        let types = ["settings", "pinned", "tabs", "history", "bookmarks"];
        let mut doc = SyncDoc {
            enabled: true,
            device_id: Some(name.into()),
            types: types.iter().map(|t| ((*t).to_owned(), true)).collect(),
            ..SyncDoc::default()
        };
        let link = ProfileLink {
            sync_id: "shared".into(),
            enabled: true,
            extra: Default::default(),
        };
        doc.profiles.insert(profile().to_string(), link);
        let state = BrowserState::from_session(SessionData::fresh(LoadOptions::default()), START);
        let mut device = Device {
            name,
            now: now.clone(),
            store: Device::stored(state, name, 0, now),
            doc: Arc::new(Mutex::new(doc)),
            app: ScopeState::default(),
            data: ScopeState::default(),
            clock: Device::clock(name, None, now),
            memory: new_memory(),
            launches: 0,
            cycles: 0,
            always,
            extracts: Arc::default(),
            outcome: String::new(),
            nav_ids: Default::default(),
        };
        device.act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(profile()),
            url: Some(format!("https://{name}.test/")),
            frame: None,
        });
        device.edit(Edit::Open, 1);
        if shares_tabs {
            device.edit(Edit::ShareTabs, 1);
        }
        device
    }

    fn stored(
        state: BrowserState,
        name: &str,
        launch: usize,
        now: &Arc<AtomicI64>,
    ) -> Arc<BrowserStore> {
        let now = now.clone();
        let ids = IdGen::with_launch(format!("{name}{launch}"));
        let clock = move || now.load(Ordering::Relaxed);
        Arc::new(BrowserStore::in_memory_with_clock(state, ids, clock))
    }

    fn clock(name: &str, last: Option<&str>, now: &Arc<AtomicI64>) -> Clock {
        let now = now.clone();
        Clock::with_clock(name, last, Arc::new(move || now.load(Ordering::Relaxed)))
    }

    fn act(&mut self, action: Action) {
        let before = self.store.snapshot();
        let _ = self.store.dispatch(action);
        let after = self.store.snapshot();
        let marks = pin_choices::choice_marks(&before, &after);
        if let Some(marked) = pin_choices::with_marks(&after, &marks, &mut || self.clock.tick()) {
            let _ = self.store.replace_settled_if_current(&after, marked);
        }
        let closes = pinned::open_tabs::closed_open_tabs(&before, &after, false);
        tabs::record_open_tab_closes(&mut self.doc.lock(), &closes);
    }

    fn action(&self, edit: Edit, pick: usize) -> Option<Action> {
        let web = |n: usize| format!("https://page{n}.test/");
        if matches!(edit, Edit::OpenWindow) {
            return Some(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(profile()),
                url: Some(web(pick % 5)),
                frame: None,
            });
        }
        let s = self.store.snapshot();
        let windows: Vec<WindowId> = s.window_order.iter().cloned().collect();
        let window = windows.get(pick % windows.len().max(1))?.clone();
        let all: Vec<TabId> = windows
            .iter()
            .flat_map(|w| s.windows[w].tab_ids.iter().cloned())
            .collect();
        let tab = || all.get(pick % all.len().max(1)).cloned();
        let mut groups: Vec<GroupId> = s.groups.values().map(|g| g.id.clone()).collect();
        groups.sort();
        let group = || groups.get(pick % groups.len().max(1)).cloned();
        let page = pick % 5;
        Some(match edit {
            Edit::Open => Action::NewTab {
                window,
                tab: NewTab {
                    url: Some(web(page)),
                    background: pick.is_multiple_of(2),
                    ..NewTab::default()
                },
            },
            Edit::Close => Action::CloseTabs {
                tabs: vec![tab()?],
                last_closes_window: false,
            },
            Edit::CleanUp => Action::CleanUpTabs { tabs: vec![tab()?] },
            Edit::UndoCleanUp => Action::RestoreClosed {
                id: s.closed.cleaned_tabs.iter().next()?.id.clone(),
                window: Some(window),
            },
            Edit::Navigate => Action::UpdatePage {
                tab: tab()?,
                update: PageUpdate {
                    url: Some(web(pick % 7)),
                    ..PageUpdate::default()
                },
            },
            Edit::Title => Action::UpdatePage {
                tab: tab()?,
                update: PageUpdate {
                    title: Some(format!("({pick}) {}", self.name)),
                    ..PageUpdate::default()
                },
            },
            Edit::Rename => Action::RenameTab {
                tab: tab()?,
                title: (!pick.is_multiple_of(3)).then(|| format!("name {page}")),
            },
            Edit::Move => Action::MoveTab {
                tab: tab()?,
                window,
                index: pick % 4,
            },
            Edit::Tile | Edit::Row | Edit::Unpin => Action::SetPin {
                tab: tab()?,
                pin: match edit {
                    Edit::Tile => Some(TabPin::TILE),
                    Edit::Row => Some(TabPin::Row),
                    _ => None,
                },
            },
            Edit::Folder | Edit::PinnedFolder => Action::GroupTabs {
                tabs: vec![tab()?],
                name: format!("folder {page}"),
                pinned: matches!(edit, Edit::PinnedFolder),
            },
            Edit::JoinFolder => Action::DropIntoGroup {
                group: group()?,
                tabs: vec![tab()?],
            },
            Edit::LeaveFolder => Action::RemoveFromGroups { tabs: vec![tab()?] },
            Edit::NestFolder => Action::NewNestedGroup { parent: group()? },
            Edit::LookOfFolder => Action::UpdateGroup {
                group: group()?,
                patch: GroupPatch {
                    name: Some(format!("look {page}")),
                    color: Some((page > 1).then_some(GroupColor::NoColor)),
                    ..GroupPatch::default()
                },
            },
            Edit::Ungroup => Action::Ungroup { group: group()? },
            Edit::TileFolder => Action::AddToTileFolder {
                tabs: vec![tab()?],
                onto: all[(pick / 2) % all.len()].clone(),
                before: None,
            },
            Edit::Letters => Action::SetTileLetters {
                tab: tab()?,
                letters: (!pick.is_multiple_of(3)).then(|| "AB".to_owned()),
            },
            Edit::Home => Action::SetPinnedUrl {
                tab: tab()?,
                url: Some(web(page)),
            },
            Edit::Sleep => Action::SleepTabs { tabs: vec![tab()?] },
            Edit::CloseWindow => Action::CloseWindow { window },
            Edit::ShareTabs => {
                let on = s.profiles.get(&profile())?.sync_tabs;
                Action::UpdateProfile {
                    profile: profile(),
                    patch: ProfilePatch {
                        sync_tabs: Some(!on),
                        ..ProfilePatch::default()
                    },
                }
            }
            Edit::Visit => Action::RecordVisit {
                profile: profile(),
                url: web(pick),
                title: format!("visit {pick}"),
                favicon: None,
            },
            Edit::ForgetVisit => Action::RemoveHistory {
                profile: profile(),
                url: web(pick),
            },
            Edit::Bookmark => Action::AddBookmark {
                profile: profile(),
                parent: None,
                title: format!("mark {pick}"),
                url: web(pick),
            },
            Edit::Icon => Action::SetTabIcon {
                tab: tab()?,
                icon: (!pick.is_multiple_of(3)).then(|| format!("icon {page}")),
            },
            Edit::ReopenPins => Action::UpdateSettings {
                patch: SettingsPatch::new()
                    .set("pinnedTabsReopenAtPinnedUrl", pick.is_multiple_of(2)),
                from_sync: false,
            },
            Edit::OpenWindow | Edit::SyncPins | Edit::SyncTabs => return None,
        })
    }

    fn pins(&self) -> Vec<TabId> {
        let s = self.store.snapshot();
        let windows = s.window_order.iter().flat_map(|w| &s.windows[w].tab_ids);
        let is_pin = |id: &&TabId| {
            let group = s.group_of(id.as_str());
            s.tabs[*id].pin.is_some() || group.is_some_and(|g| g.pinned)
        };
        windows.filter(is_pin).cloned().collect()
    }

    fn pin_actions(&self, edit: PinEdit, pick: usize) -> Vec<Action> {
        let pins = self.pins();
        let Some(tab) = pins.get(pick % pins.len().max(1)).cloned() else {
            return Vec::new();
        };
        let s = self.store.snapshot();
        let web = |n: usize| format!("https://on{n}.{}.test/", self.name);
        let act = match edit {
            PinEdit::GoOn(n) => {
                let update = PageUpdate {
                    url: Some(web(n)),
                    title: Some(format!("{} went on to {n}", self.name)),
                    ..PageUpdate::default()
                };
                return vec![
                    Action::ActivateTab { tab: tab.clone() },
                    Action::UpdatePage { tab, update },
                ];
            }
            PinEdit::Sleep => {
                let window = s.tabs[&tab].window_id.clone();
                let mut here = s.windows[&window].tab_ids.iter();
                let other = here.find(|id| !pins.contains(id)).cloned();
                let leave = other.map(|tab| Action::ActivateTab { tab });
                let sleep = Action::SleepTabs { tabs: vec![tab] };
                return leave.into_iter().chain([sleep]).collect();
            }
            PinEdit::Wake => Action::ActivateTab { tab },
            PinEdit::IntoFolder(n) => {
                let row = s.tabs[&tab].pin.is_some().then(|| Action::SetPin {
                    tab: tab.clone(),
                    pin: Some(TabPin::Row),
                });
                let group = Action::GroupTabs {
                    tabs: vec![tab],
                    name: format!("moved {n}"),
                    pinned: true,
                };
                return row.into_iter().chain([group]).collect();
            }
            PinEdit::IntoSameFolder => {
                let others = pins.iter().filter(|id| **id != tab);
                let folder = others.filter_map(|id| s.group_of(id.as_str())).next();
                let join = |group: &state::groups::TabGroup| Action::DropIntoGroup {
                    group: group.id.clone(),
                    tabs: vec![tab],
                };
                return folder.map(|group| join(group)).into_iter().collect();
            }
            PinEdit::OutOfFolder => Action::DropPinnedRows {
                tabs: vec![tab],
                before: None,
            },
            PinEdit::Tile => Action::SetPin {
                tab,
                pin: Some(TabPin::TILE),
            },
            PinEdit::Rename(n) => Action::RenameTab {
                tab,
                title: Some(format!("{} named it {n}", self.name)),
            },
            PinEdit::Icon(n) => Action::SetTabIcon {
                tab,
                icon: Some(format!("{}{n}", self.name)),
            },
            PinEdit::Home(n) => Action::SetPinnedUrl {
                tab,
                url: Some(format!("https://home{n}.test/")),
            },
            PinEdit::Remove if s.tabs[&tab].pin.is_some() => Action::SetPin { tab, pin: None },
            PinEdit::Remove => Action::RemoveFromGroups { tabs: vec![tab] },
        };
        vec![act]
    }

    fn edit(&mut self, edit: Edit, pick: usize) {
        let kind = match edit {
            Edit::SyncPins => Some("pinned"),
            Edit::SyncTabs => Some("tabs"),
            _ => None,
        };
        if let Some(kind) = kind {
            let mut doc = self.doc.lock();
            let on = doc.types.get(kind) == Some(&true);
            doc.types.insert(kind.to_owned(), !on);
            return;
        }
        if let Some(action) = self.action(edit, pick) {
            self.act(action);
        }
        if matches!(edit, Edit::ShareTabs) {
            let on = self.store.snapshot().profiles[&profile()].sync_tabs;
            let mut doc = self.doc.lock();
            let link = doc.profiles.get_mut(profile().as_str()).unwrap();
            if on {
                link.extra.shift_remove("tabsRetire");
            } else {
                link.extra.insert("tabsRetire".into(), Value::Bool(true));
            }
        }
    }

    fn context(&self, host: &SyncHost, view: &Arc<CycleView>) -> CycleContext {
        CycleContext {
            host: host.clone(),
            view: view.clone(),
            doc: self.doc.clone(),
            device_id: self.name.into(),
            device_name: self.name.into(),
            app_records: Arc::new(self.app.records.clone()),
            memory: self.memory.clone(),
            details: Default::default(),
            removed_profile_keys: Default::default(),
            removed_device_keys: Default::default(),
            keys: None,
        }
    }

    fn sync(
        &mut self,
        scope: &str,
        vault: &Vault,
        view: &Arc<CycleView>,
        list: Vec<Box<dyn Adapter>>,
    ) -> bool {
        let (always, counter) = (self.always, self.extracts.clone());
        let mut adapters: Vec<Box<dyn Adapter>> = list
            .into_iter()
            .map(|inner| {
                Box::new(Counted {
                    inner,
                    always,
                    extracts: counter.clone(),
                }) as Box<dyn Adapter>
            })
            .collect();
        let now = self.now.clone();
        let started = now.load(Ordering::Relaxed);
        let result = sync_scope(SyncScopeArgs {
            scope,
            state: if scope == APP {
                &mut self.app
            } else {
                &mut self.data
            },
            adapters: &mut adapters,
            device: self.name,
            clock: &mut self.clock,
            now: &|| now.load(Ordering::Relaxed),
            transport: vault,
            options: ScopeOptions {
                launch: format!("{}{}", self.name, self.launches),
                monotonic: || MONOTONIC.get(),
                through_sleep: &|| started,
                before_apply: Some(Box::new(|| drop(view.refresh()))),
                persist_applying: Some(Box::new(|_| {
                    view.refresh();
                    Ok(())
                })),
                ..ScopeOptions::default()
            },
        });
        let _ = write!(self.outcome, "{result:?} ");
        result.is_ok()
    }

    fn cycle(&mut self, vault: &Vault) {
        self.outcome.clear();
        self.cycles += 1;
        MONOTONIC.set(f64::from(self.cycles) * 15_000.0);
        let host = SyncHost::detached(self.store.clone());
        let view = CycleView::captured(&host);
        let cx = self.context(&host, &view);
        install(&cx, Arc::new(Engine));
        if !self.sync(APP, vault, &view, adapters::app_adapters(&cx, false)) {
            return;
        }
        view.refresh();
        let cx = self.context(&host, &view);
        if self.always {
            self.memory.lock().update("always", |n: &mut u64| *n += 1);
        }
        pinned::prepare_scope(&cx, &profile(), &mut self.data);
        view.refresh();
        let list = adapters::profile_adapters(&cx, &profile(), false, false);
        self.sync(SCOPE, vault, &view, list);
    }

    fn restart(&mut self) {
        self.launches += 1;
        let again = |state: &ScopeState| ScopeState::from_value(&state.to_value()).unwrap();
        self.app = again(&self.app);
        self.data = again(&self.data);
        self.memory = new_memory();
        let last = self.clock.last();
        self.clock = Device::clock(self.name, Some(&last), &self.now);
        let state = (*self.store.snapshot()).clone();
        self.store = Device::stored(state, self.name, self.launches, &self.now);
    }

    fn shown(&mut self, out: &mut String) {
        let s = self.store.snapshot();
        let _ = writeln!(out, "{} {}", self.name, self.outcome);
        for w in s.window_order.iter() {
            let _ = writeln!(out, "{w:?} {:?}", s.windows[w].tab_ids);
        }
        let nav_ids = &mut self.nav_ids;
        let mut nav: Vec<_> = s.tabs.values().map(|t| t.page.nav_seq).collect();
        nav.sort_unstable();
        for seq in nav.into_iter().filter(|n| *n != 0) {
            let next = nav_ids.len() as u64 + 1;
            nav_ids.entry(seq).or_insert(next);
        }
        let order: HashMap<_, _> = s
            .window_order
            .iter()
            .flat_map(|w| s.windows[w].tab_ids.iter())
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        let mut tabs: Vec<_> = s
            .tabs
            .values()
            .map(|t| {
                let mut t = (**t).clone();
                t.page.nav_seq = *nav_ids.get(&t.page.nav_seq).unwrap_or(&0);
                (order.get(&t.id).copied(), format!("{t:?}"))
            })
            .collect();
        let mut groups: Vec<String> = s.groups.values().map(|g| format!("{g:?}")).collect();
        tabs.sort();
        groups.sort();
        let _ = writeln!(
            out,
            "{}\n{}",
            tabs.into_iter()
                .map(|(_, t)| t)
                .collect::<Vec<_>>()
                .join("\n"),
            groups.join("\n")
        );
        let asleep = s.tabs.values().filter(|t| t.page.is_asleep()).count();
        let _ = writeln!(out, "{asleep} asleep");
        let kept = (&s.persisted.pin_choices, &s.persisted.pin_sync);
        let _ = writeln!(out, "{kept:?} {:?}", s.persisted.parked_pins);
        let doc = serde_json::to_string(&*self.doc.lock()).unwrap();
        let _ = writeln!(out, "{doc}\n{}", self.clock.last());
        for state in [&self.app, &self.data] {
            let _ = writeln!(out, "{}", state.to_value());
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub url: String,
    pub home: String,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub folder: Option<String>,
    pub asleep: bool,
}

pub struct World {
    now: Arc<AtomicI64>,
    devices: Vec<Device>,
    vault: Vault,
    ids: u64,
}

impl World {
    pub fn new(devices: usize, seed: u64, always: bool) -> World {
        let now = Arc::new(AtomicI64::new(START));
        let device = |name| Device::new(name, &now, always, !seed.is_multiple_of(4));
        let devices = NAMES.into_iter().take(devices).map(device).collect();
        let vault = Vault {
            files: Mutex::default(),
            fault: Mutex::new(Fault::None),
            meanwhile: Mutex::default(),
        };
        World {
            now,
            devices,
            vault,
            ids: seed << 32,
        }
    }

    pub fn take(&mut self, step: Step) {
        FIXED_IDS.set(Some(self.ids));
        self.step(step);
        self.ids = FIXED_IDS.take().unwrap();
    }

    fn step(&mut self, step: Step) {
        self.now.fetch_add(1_000, Ordering::Relaxed);
        match step {
            Step::Edit(device, edit, pick) => self.devices[device].edit(edit, pick),
            Step::Pin(device, edit, pick) => {
                for action in self.devices[device].pin_actions(edit, pick) {
                    self.devices[device].act(action);
                }
            }
            Step::CycleWhile(device, edit, pick) => {
                let device = &mut self.devices[device];
                let (store, actions) = (device.store.clone(), device.pin_actions(edit, pick));
                *self.vault.fault.lock() = Fault::None;
                *self.vault.meanwhile.lock() = Some(Box::new(move || {
                    for action in actions {
                        let _ = store.dispatch(action);
                    }
                }));
                device.cycle(&self.vault);
                *self.vault.meanwhile.lock() = None;
            }
            Step::Cycle(device, fault) => {
                *self.vault.fault.lock() = fault;
                self.devices[device].cycle(&self.vault);
            }
            Step::Restart(device) => self.devices[device].restart(),
            Step::Rebase(device) => start_rebase(&mut self.devices[device].data, None),
            Step::Wait(ms) => {
                self.now.fetch_add(ms, Ordering::Relaxed);
            }
        }
    }

    pub fn pins(&self, device: usize) -> Vec<Pin> {
        let device = &self.devices[device];
        let s = device.store.snapshot();
        let pin = |id: TabId| {
            let tab = &s.tabs[&id];
            Pin {
                url: tab.url.clone(),
                home: tab.pin_home().to_owned(),
                name: tab.custom_title.clone(),
                icon: tab.custom_icon.clone(),
                folder: s.group_of(id.as_str()).map(|g| g.name.clone()),
                asleep: tab.page.is_asleep(),
            }
        };
        device.pins().into_iter().map(pin).collect()
    }

    pub fn windows(&self, device: usize) -> usize {
        self.devices[device].store.snapshot().window_order.len()
    }

    pub fn records(&self, device: usize, prefix: &str) -> Vec<Value> {
        let records = self.devices[device].data.records.iter();
        let mine = records.filter(|(key, _)| key.starts_with(prefix));
        let there = mine.filter(|(_, record)| !record.v.is_null());
        there.map(|(_, record)| record.v.clone()).collect()
    }

    pub fn sent(&self, text: &str) -> bool {
        let files = self.vault.files.lock();
        files
            .values()
            .flat_map(|f| f.values())
            .any(|f| f.contains(text))
    }

    pub fn extracts(&self) -> usize {
        let extracts = |device: &Device| device.extracts.load(Ordering::Relaxed);
        self.devices.iter().map(extracts).sum()
    }

    pub fn shown(&mut self) -> String {
        let mut out = String::new();
        for device in &mut self.devices {
            device.shown(&mut out);
        }
        for (scope, files) in self.vault.files.lock().iter() {
            for (id, payload) in files {
                let _ = writeln!(out, "{scope} {id} {payload}");
            }
        }
        out
    }
}
