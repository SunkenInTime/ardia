use crate::common::{
    T0, World, check_invariants, lost_for_good, pages_taken_from_the_front, reloaded,
};
use crate::forgotten_history_keys::{cleared_by, first_lost_history};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
use state::actions::{Action, GroupPatch, NewTab, PageUpdate, ProfileLane, ProfilePatch};
use state::arrangement::Arrangement;
use state::docks::{DockEdge, DockOp};
use state::ids::{EntryId, GroupId, IdGen, ProfileId, SplitId, TabId, WindowId};
use state::model::{Orientation, PageEngine, PageKind, TabPin};
use state::saved_layout::{
    LayoutFolder, LayoutGroup, LayoutPin, LayoutSlot, LayoutSplit, LayoutTab, SavedLayout,
};
use state::settings::{AfterClosingTab, NewTabPosition, SettingsPatch};
use state::splits::{PaneDirection, SplitSide, SplitSlot, SplitView};
use state::state::BrowserState;
use state::tabs::{Tab, is_new_tab_url};
use state::tidy::{Tidied, TidyScope, can_tidy_pins};
use state::windows::WindowKind;
use std::collections::BTreeSet;
use std::sync::Arc;

mod engine_groups;

#[derive(Clone, Debug)]
enum Op {
    OpenWindow(u8, bool),
    CloseWindow(u8),
    FocusWindow(u8),
    NewTab(u8, bool, Option<u8>, bool),
    Activate(u8),
    Close(Vec<u8>, bool),
    Reopen(Option<u8>),
    Move(u8, u8, u8),
    MoveTabs(u8, Vec<u8>, Option<u8>),
    MoveBehind(u8, u8, Option<u8>),
    Pin(u8, u8),
    Navigate(u8),
    Commit(u8, bool),
    Sleep(u8),
    Duplicate(u8),
    Clear(u8),
    Undo(u8),
    Group(Vec<u8>),
    AddToGroup(u8, u8),
    Ungroup(u8),
    LeaveGroups(u8),
    CloseGroup(u8),
    PinGroup(u8, bool),
    Split(Vec<u8>, bool),
    MoveGroup(u8, Option<u8>, bool, Option<u8>),
    TileFolder(Vec<u8>, u8, Option<u8>),
    SplitPane(u8, u8),
    SplitBeside(u8, u8),
    RemovePane(u8),
    Unsplit(u8),
    Swap(u8, u8),
    MovePane(u8, u8),
    FocusPane(u8, bool),
    Flip(u8),
    Resize(u8, u8),
    CreateProfile,
    SwitchProfile(u8, u8),
    DeleteProfile(u8),
    Settings(u8),
    Peek(u8),
    ClosePeek(u8),
    PromotePeek(u8),
    PromoteLittle(u8),
    Cycle(u8, bool),
    SelectAt(u8, Option<u8>),
    LastWindow,
    PinnedUrl(u8, bool),
    Download(u8, u8, u8),
    ClearDownloads(Option<u8>),
    ForgetTabs(Vec<u8>),
    CloseElsewhere(Vec<u8>, bool),
    CleanUp(Vec<u8>),
    CloseDuplicates(u8),
    TearOff(Vec<u8>),
    MoveGroupToProfile(u8, u8, bool),
    Tidy(u8),
    DuplicateGroup(u8),
    DeleteGroup(u8),
    ClearRecentlyClosed(Option<u8>),
    SplitLinkTab(u8, u8),
    RestoreLayout(u8, u8, bool),
    RestoreCrafted(u8, Box<Crafted>, bool),
    MoveGroupToWindow(u8, u8),
    MoveTabsToProfile(Vec<u8>, u8, Option<u8>, bool),
    DropTabsInProfile(Vec<u8>, u8, Option<u8>, Lane),
    DropPinnedRows(Vec<u8>, Option<u8>),
    PinTabs(Vec<u8>, u8),
    TidyPins(u8),
    MovePage(u8, bool),
    GroupTabs(Vec<u8>, bool),
    NewNestedGroup(u8),
    DropIntoGroup(u8, Vec<u8>),
    MoveIntoFolder(u8, u8, Option<u8>),
    DropIntoSplit(u8, u8, u8),
    PutTabInPane(u8, u8, u8),
    ReplaceSplitPane(u8, u8, u8),
    RemoveEmptySplitPane(u8),
    RestackSplit(u8, u8),
    ReverseSplit(u8),
    LeaveTileFolder(Vec<u8>),
    ArrangeTabs(u8, Vec<u8>),
    Rearrange(Box<Op>),
    UntidyTabs(u8, u8, bool),
    RestoreClosed(u8, Option<u8>),
    PromotePeekBehind(u8),
    Dock(u8, u8, u8, u8),
}

#[derive(Clone, Copy, Debug)]
enum Lane {
    List(Option<u8>),
    Row,
    Tile,
}

type CraftedTab = (u8, Option<u8>, Option<u8>, Option<u8>, bool);
type CraftedSplit = (bool, Vec<(u8, Option<u8>)>);

#[derive(Clone, Debug)]
struct Crafted {
    tabs: Vec<CraftedTab>,
    groups: Vec<(Option<u8>, bool, bool)>,
    folders: u8,
    splits: Vec<CraftedSplit>,
    active: Option<u8>,
    wild: bool,
}

fn crafted() -> impl Strategy<Value = Crafted> {
    let n = 0u8..8;
    let maybe = || proptest::option::of(0u8..8);
    (
        proptest::collection::vec((0u8..3, maybe(), maybe(), maybe(), any::<bool>()), 0..7),
        proptest::collection::vec((maybe(), any::<bool>(), any::<bool>()), 0..4),
        0u8..3,
        proptest::collection::vec(
            (
                any::<bool>(),
                proptest::collection::vec((n.clone(), maybe()), 1..4),
            ),
            0..3,
        ),
        proptest::option::of(n),
        proptest::bool::weighted(0.2),
    )
        .prop_map(|(tabs, groups, folders, splits, active, wild)| Crafted {
            tabs,
            groups,
            folders,
            splits,
            active,
            wild,
        })
}

fn crafted_layout(spec: &Crafted, pin_keys: &[String]) -> SavedLayout {
    let layout = crafted_layout_as_drawn(spec, pin_keys);
    if spec.wild || layout.tabs.is_empty() {
        return layout;
    }
    tamed(layout)
}

fn tamed(mut layout: SavedLayout) -> SavedLayout {
    let tabs = layout.tabs.len();
    let groups = layout.groups.len();
    let folders = layout.folders.len();
    for (i, group) in layout.groups.iter_mut().enumerate() {
        group.parent = group.parent.filter(|_| i > 0).map(|p| p % i);
    }
    for tab in &mut layout.tabs {
        tab.group = tab.group.filter(|_| groups > 0).map(|g| g % groups);
        if tab.group.is_some() {
            tab.pin = None;
        }
        tab.folder = tab
            .folder
            .filter(|_| folders > 0 && tab.pin == Some(LayoutPin::Tile))
            .map(|f| f % folders);
    }
    for split in &mut layout.splits {
        for slot in &mut split.slots {
            match slot {
                LayoutSlot::Pane { tab, .. } => *tab %= tabs,
                LayoutSlot::Stack { stack, .. } => {
                    stack[0] %= tabs;
                    stack[1] %= tabs;
                }
            }
        }
    }
    layout.active = layout.active.map(|a| a % tabs);
    layout
}

fn crafted_layout_as_drawn(spec: &Crafted, pin_keys: &[String]) -> SavedLayout {
    SavedLayout {
        tabs: spec
            .tabs
            .iter()
            .enumerate()
            .map(|(i, (pin, group, folder, key, muted))| LayoutTab {
                url: SITES[i % SITES.len()].to_owned(),
                title: format!("Crafted {i}"),
                pin: [None, Some(LayoutPin::Tile), Some(LayoutPin::Row)][usize::from(*pin)],
                pin_key: key.and_then(|k| pin_keys.get(usize::from(k)).cloned()),
                muted: *muted,
                group: group.map(usize::from),
                folder: folder.map(usize::from),
                ..LayoutTab::default()
            })
            .collect(),
        groups: spec
            .groups
            .iter()
            .enumerate()
            .map(|(i, (parent, pinned, collapsed))| LayoutGroup {
                name: format!("Group {i}"),
                parent: parent.map(usize::from),
                pinned: *pinned,
                collapsed: *collapsed,
                ..LayoutGroup::default()
            })
            .collect(),
        folders: (0..spec.folders)
            .map(|i| LayoutFolder {
                id: None,
                name: format!("Folder {i}"),
            })
            .collect(),
        splits: spec
            .splits
            .iter()
            .map(|(vertical, slots)| LayoutSplit {
                id: None,
                orientation: if *vertical {
                    Orientation::Vertical
                } else {
                    Orientation::Horizontal
                },
                slots: slots
                    .iter()
                    .map(|(a, b)| match b {
                        Some(b) => LayoutSlot::Stack {
                            size: 0.5,
                            stack: [usize::from(*a), usize::from(*b)],
                            stack_sizes: [0.5, 0.5],
                        },
                        None => LayoutSlot::Pane {
                            size: 0.5,
                            tab: usize::from(*a),
                        },
                    })
                    .collect(),
            })
            .collect(),
        active: spec.active.map(usize::from),
        ..SavedLayout::default()
    }
}

fn lane() -> impl Strategy<Value = Lane> {
    prop_oneof![
        proptest::option::of(any::<u8>()).prop_map(Lane::List),
        Just(Lane::Row),
        Just(Lane::Tile),
    ]
}

fn sidebar_move() -> impl Strategy<Value = Op> {
    let n = any::<u8>();
    let some = || proptest::collection::vec(any::<u8>(), 1..4);
    prop_oneof![
        (n, n, n).prop_map(|(t, w, i)| Op::Move(t, w, i)),
        (n, some(), proptest::option::of(n)).prop_map(|(w, ts, b)| Op::MoveTabs(w, ts, b)),
        (n, 0u8..3).prop_map(|(t, p)| Op::Pin(t, p)),
        (some(), 0u8..3).prop_map(|(ts, p)| Op::PinTabs(ts, p)),
        (some(), proptest::option::of(n)).prop_map(|(ts, b)| Op::DropPinnedRows(ts, b)),
        some().prop_map(Op::Group),
        (some(), any::<bool>()).prop_map(|(ts, pinned)| Op::GroupTabs(ts, pinned)),
        n.prop_map(Op::LeaveGroups),
        (n, n).prop_map(|(g, t)| Op::AddToGroup(g, t)),
        (n, some()).prop_map(|(g, ts)| Op::DropIntoGroup(g, ts)),
        (n, n, proptest::option::of(n)).prop_map(|(g, t, b)| Op::MoveIntoFolder(g, t, b)),
        n.prop_map(Op::Ungroup),
        (
            n,
            proptest::option::of(n),
            any::<bool>(),
            proptest::option::of(n)
        )
            .prop_map(|(g, b, pin, parent)| Op::MoveGroup(g, b, pin, parent)),
        (some(), n, proptest::option::of(n)).prop_map(|(ts, onto, b)| Op::TileFolder(ts, onto, b)),
        some().prop_map(Op::LeaveTileFolder),
    ]
}

fn pinning_move() -> impl Strategy<Value = Op> {
    let n = any::<u8>();
    prop_oneof![
        2 => Just(Op::OpenWindow(0, false)),
        1 => n.prop_map(Op::FocusWindow),
        2 => (n, any::<bool>()).prop_map(|(w, bg)| Op::NewTab(w, true, None, bg)),
        4 => n.prop_map(Op::Activate),
        5 => (n, 0u8..3).prop_map(|(t, p)| Op::Pin(t, p)),
        4 => n.prop_map(Op::Navigate),
        4 => (n, any::<bool>()).prop_map(|(t, audible)| Op::Commit(t, audible)),
        2 => (n, any::<bool>()).prop_map(|(t, typed)| Op::PinnedUrl(t, typed)),
        2 => n.prop_map(Op::Sleep),
        1 => (n, any::<bool>()).prop_map(|(t, last)| Op::Close(vec![t], last)),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let n = any::<u8>();
    let some = || proptest::collection::vec(any::<u8>(), 1..4);
    let maybe = || proptest::option::of(any::<u8>());
    prop_oneof![
        3 => (0u8..3, any::<bool>()).prop_map(|(k, url)| Op::OpenWindow(k, url)),
        1 => n.prop_map(Op::CloseWindow),
        1 => n.prop_map(Op::FocusWindow),
        8 => (n, any::<bool>(), proptest::option::of(n), any::<bool>()).prop_map(|(w, url, opener, bg)| Op::NewTab(w, url, opener, bg)),
        4 => n.prop_map(Op::Activate),
        4 => (proptest::collection::vec(n, 1..4), any::<bool>()).prop_map(|(t, last)| Op::Close(t, last)),
        2 => proptest::option::of(n).prop_map(Op::Reopen),
        2 => (n, n, n).prop_map(|(t, w, i)| Op::Move(t, w, i)),
        2 => (n, proptest::collection::vec(0u8..6, 1..5), proptest::option::of(n)).prop_map(|(w, ts, b)| Op::MoveTabs(w, ts, b)),
        2 => (n, n, proptest::option::of(n)).prop_map(|(t, w, b)| Op::MoveBehind(t, w, b)),
        2 => (n, 0u8..3).prop_map(|(t, p)| Op::Pin(t, p)),
        2 => n.prop_map(Op::Navigate),
        2 => (n, any::<bool>()).prop_map(|(t, audible)| Op::Commit(t, audible)),
        1 => n.prop_map(Op::Sleep),
        1 => n.prop_map(Op::Duplicate),
        1 => n.prop_map(Op::Clear),
        1 => n.prop_map(Op::Undo),
        2 => proptest::collection::vec(n, 1..4).prop_map(Op::Group),
        1 => (n, n).prop_map(|(g, t)| Op::AddToGroup(g, t)),
        1 => n.prop_map(Op::Ungroup),
        1 => n.prop_map(Op::LeaveGroups),
        1 => n.prop_map(Op::CloseGroup),
        1 => (n, any::<bool>()).prop_map(|(g, on)| Op::PinGroup(g, on)),
        2 => (proptest::collection::vec(n, 2..5), any::<bool>()).prop_map(|(t, h)| Op::Split(t, h)),
        2 => (n, proptest::option::of(n), any::<bool>(), proptest::option::of(n)).prop_map(|(g, b, pin, parent)| Op::MoveGroup(g, b, pin, parent)),
        2 => (proptest::collection::vec(n, 1..3), n, proptest::option::of(n)).prop_map(|(t, onto, b)| Op::TileFolder(t, onto, b)),
        2 => (n, 0u8..4).prop_map(|(w, side)| Op::SplitPane(w, side)),
        2 => (n, 0u8..4).prop_map(|(t, side)| Op::SplitBeside(t, side)),
        1 => n.prop_map(Op::RemovePane),
        1 => n.prop_map(Op::Unsplit),
        1 => (n, n).prop_map(|(a, b)| Op::Swap(a, b)),
        1 => (n, 0u8..4).prop_map(|(t, d)| Op::MovePane(t, d)),
        1 => (n, any::<bool>()).prop_map(|(w, f)| Op::FocusPane(w, f)),
        1 => n.prop_map(Op::Flip),
        1 => (n, n).prop_map(|(s, r)| Op::Resize(s, r)),
        1 => Just(Op::CreateProfile),
        2 => (n, n).prop_map(|(w, p)| Op::SwitchProfile(w, p)),
        1 => n.prop_map(Op::DeleteProfile),
        1 => n.prop_map(Op::Settings),
        1 => n.prop_map(Op::Peek),
        1 => n.prop_map(Op::ClosePeek),
        1 => n.prop_map(Op::PromotePeek),
        1 => n.prop_map(Op::PromoteLittle),
        1 => (n, any::<bool>()).prop_map(|(w, f)| Op::Cycle(w, f)),
        1 => (n, proptest::option::of(n)).prop_map(|(w, i)| Op::SelectAt(w, i)),
        1 => Just(Op::LastWindow),
        1 => (n, any::<bool>()).prop_map(|(t, typed)| Op::PinnedUrl(t, typed)),
        2 => (n, n, 0u8..4).prop_map(|(id, w, st)| Op::Download(id, w, st)),
        1 => proptest::option::of(n).prop_map(Op::ClearDownloads),
        1 => proptest::collection::vec(n, 1..3).prop_map(Op::ForgetTabs),
        1 => (proptest::collection::vec(n, 1..4), any::<bool>()).prop_map(|(ts, shared)| Op::CloseElsewhere(ts, shared)),
        1 => proptest::collection::vec(n, 1..4).prop_map(Op::CleanUp),
        1 => n.prop_map(Op::CloseDuplicates),
        1 => proptest::collection::vec(n, 1..3).prop_map(Op::TearOff),
        1 => (n, n, any::<bool>()).prop_map(|(g, p, bg)| Op::MoveGroupToProfile(g, p, bg)),
        1 => n.prop_map(Op::Tidy),
        1 => n.prop_map(Op::DuplicateGroup),
        1 => n.prop_map(Op::DeleteGroup),
        1 => proptest::option::of(n).prop_map(Op::ClearRecentlyClosed),
        1 => (n, n).prop_map(|(t, p)| Op::SplitLinkTab(t, p)),
        2 => (n, n, any::<bool>()).prop_map(|(from, to, close)| Op::RestoreLayout(from, to, close)),
        2 => (n, crafted(), any::<bool>()).prop_map(|(to, spec, close)| Op::RestoreCrafted(to, Box::new(spec), close)),
        2 => (n, n).prop_map(|(g, w)| Op::MoveGroupToWindow(g, w)),
        1 => (some(), n, maybe(), any::<bool>()).prop_map(|(ts, p, b, bg)| Op::MoveTabsToProfile(ts, p, b, bg)),
        1 => (some(), n, maybe(), lane()).prop_map(|(ts, p, b, lane)| Op::DropTabsInProfile(ts, p, b, lane)),
        1 => (some(), maybe()).prop_map(|(ts, b)| Op::DropPinnedRows(ts, b)),
        1 => (some(), 0u8..3).prop_map(|(ts, p)| Op::PinTabs(ts, p)),
        2 => n.prop_map(Op::TidyPins),
        1 => (n, any::<bool>()).prop_map(|(t, webkit)| Op::MovePage(t, webkit)),
        1 => (some(), proptest::bool::weighted(0.1)).prop_map(|(ts, pinned)| Op::GroupTabs(ts, pinned)),
        1 => n.prop_map(Op::NewNestedGroup),
        1 => (n, some()).prop_map(|(g, ts)| Op::DropIntoGroup(g, ts)),
        1 => (n, n, maybe()).prop_map(|(g, t, b)| Op::MoveIntoFolder(g, t, b)),
        3 => (n, n, 0u8..4).prop_map(|(t, anchor, side)| Op::DropIntoSplit(t, anchor, side)),
        1 => (n, n, n).prop_map(|(s, pane, t)| Op::PutTabInPane(s, pane, t)),
        1 => (n, n, n).prop_map(|(s, pane, t)| Op::ReplaceSplitPane(s, pane, t)),
        1 => n.prop_map(Op::RemoveEmptySplitPane),
        2 => (n, n).prop_map(|(s, r)| Op::RestackSplit(s, r)),
        1 => n.prop_map(Op::ReverseSplit),
        2 => some().prop_map(Op::LeaveTileFolder),
        1 => (n, proptest::collection::vec(n, 2..6)).prop_map(|(w, ts)| Op::ArrangeTabs(w, ts)),
        1 => sidebar_move().prop_map(|op| Op::Rearrange(Box::new(op))),
        1 => (n, n, any::<bool>()).prop_map(|(g, turn, pins)| Op::UntidyTabs(g, turn, pins)),
        1 => (n, maybe()).prop_map(|(e, w)| Op::RestoreClosed(e, w)),
        1 => n.prop_map(Op::PromotePeekBehind),
        1 => (n, 0u8..4, 0u8..8, n).prop_map(|(w, edge, kind, k)| Op::Dock(w, edge, kind, k)),
    ]
}

fn pick<T: Clone>(list: &[T], i: u8) -> Option<T> {
    (!list.is_empty()).then(|| list[usize::from(i) % list.len()].clone())
}

struct Pools {
    windows: Vec<WindowId>,
    tabs: Vec<TabId>,
    groups: Vec<GroupId>,
    splits: Vec<SplitId>,
    profiles: Vec<ProfileId>,
}

fn pools(s: &BrowserState) -> Pools {
    Pools {
        windows: s
            .window_order
            .iter()
            .chain(s.windows.keys())
            .fold(Vec::new(), |mut acc, w| {
                if !acc.contains(w) {
                    acc.push(w.clone());
                }
                acc
            }),
        tabs: s.tabs.keys().cloned().collect(),
        groups: s.groups.keys().cloned().collect(),
        splits: s.splits.keys().cloned().collect(),
        profiles: s.profile_order.iter().cloned().collect(),
    }
}

fn distinct(tabs: impl IntoIterator<Item = TabId>) -> Vec<TabId> {
    tabs.into_iter().fold(Vec::new(), |mut out, tab| {
        if !out.contains(&tab) {
            out.push(tab);
        }
        out
    })
}

fn split_panes(s: &BrowserState, split: &SplitId, pane: u8) -> Option<TabId> {
    pick(&s.splits.get(split)?.tab_ids(), pane)
}

fn closed_entries(s: &BrowserState) -> Vec<EntryId> {
    let closed = &s.closed;
    closed
        .tabs
        .iter()
        .chain(&closed.cleaned_tabs)
        .chain(closed.private_cleaned.values().flatten())
        .map(|c| c.id.clone())
        .chain(closed.windows.iter().map(|c| c.id.clone()))
        .chain(
            closed
                .groups
                .iter()
                .chain(&closed.deleted_groups)
                .map(|c| c.id.clone()),
        )
        .collect()
}

fn unused_ids(s: &BrowserState) -> IdGen {
    let saved = format!("{}{:?}", s.session_json(), s.closed);
    let launch = (0..)
        .map(|n| format!("moved{n}"))
        .find(|launch| {
            let used = format!("-{launch}-");
            !saved.contains(&used) && !s.groups.keys().any(|g| g.as_str().contains(&used))
        })
        .expect("an unused launch name");
    IdGen::with_launch(launch)
}

fn rearranged_as_after(s: &BrowserState, op: &Op) -> Option<Action> {
    let moved = action(s, op)?;
    let from = Arrangement::touched_by(s, &moved)?;
    let (after, _) = s.reduce(moved, T0, &unused_ids(s)).ok()?;
    let to = from.current(&after)?;
    (from.same_tabs(&to) && from != to).then(|| Action::Rearrange {
        from: Box::new(from),
        to: Box::new(to),
    })
}

fn tidied_into(s: &BrowserState, group: &GroupId, turn: u8, pins: bool) -> Option<Tidied> {
    let group = s.groups.get(group)?;
    let mut order = s.windows.get(&group.window_id)?.tab_ids.clone();
    let by = usize::from(turn) % order.len().max(1);
    order.rotate_left(by);
    Some(Tidied {
        scope: if pins && group.pinned {
            TidyScope::Pins
        } else {
            TidyScope::Tabs
        },
        window: group.window_id.clone(),
        order,
        moved: group.tab_ids.clone(),
        closed: Vec::new(),
        keepers: Vec::new(),
        groups: 1,
    })
}

fn dock_op(edge: u8, kind: u8, k: u8) -> DockOp {
    let edge = DockEdge::ALL[usize::from(edge)];
    let panel = format!("panel{}", k % 5);
    match kind {
        0 => DockOp::Open { edge },
        1 => DockOp::Collapse { edge },
        2 => DockOp::Toggle { edge },
        3 => DockOp::Resize {
            edge,
            size: f32::from(k) * 10.0,
        },
        4 => DockOp::Activate { edge, panel },
        5 => DockOp::AddPanel { edge, panel },
        6 => DockOp::RemovePanel { edge, panel },
        _ => DockOp::MovePanel {
            panel,
            edge,
            index: usize::from(k) % 4,
        },
    }
}

const SITES: [&str; 6] = [
    "a.com",
    "b.org",
    "c.dev",
    "search words",
    "localhost:8080/x",
    "https://d.io/path?q=1",
];

fn action(s: &BrowserState, op: &Op) -> Option<Action> {
    let p = pools(s);
    let tab = |i: &u8| pick(&p.tabs, *i);
    let window = |i: &u8| pick(&p.windows, *i);
    let split = |i: &u8| pick(&p.splits, *i);
    let listed_beside = |lead: &TabId, profile: &ProfileId, i: u8| {
        let listed: Vec<TabId> = s
            .windows
            .get(&s.tabs.get(lead)?.window_id)?
            .tab_ids
            .iter()
            .filter(|t| s.tabs[*t].profile_id == *profile)
            .cloned()
            .collect();
        pick(&listed, i)
    };
    let beside = |lead: &TabId, i: u8| listed_beside(lead, &s.tabs.get(lead)?.profile_id, i);
    let block = |ts: &[u8]| {
        let lead = tab(ts.first()?)?;
        let rest: Vec<TabId> = ts[1..].iter().filter_map(|i| beside(&lead, *i)).collect();
        Some(distinct(std::iter::once(lead).chain(rest)))
    };
    Some(match op {
        Op::OpenWindow(kind, url) => Action::OpenWindow {
            kind: [
                WindowKind::Main,
                WindowKind::Incognito,
                WindowKind::LittleArdia,
            ][usize::from(*kind)],
            profile: None,
            url: url.then(|| SITES[usize::from(*kind) % SITES.len()].to_owned()),
            frame: None,
        },
        Op::CloseWindow(w) => Action::CloseWindow { window: window(w)? },
        Op::FocusWindow(w) => Action::FocusWindow { window: window(w)? },
        Op::NewTab(w, url, opener, background) => Action::NewTab {
            window: window(w)?,
            tab: NewTab {
                url: url.then(|| SITES[usize::from(*w) % SITES.len()].to_owned()),
                opener: opener.as_ref().and_then(tab),
                background: *background,
                ..if *url {
                    NewTab::default()
                } else {
                    NewTab::by_command()
                }
            },
        },
        Op::Activate(t) => Action::ActivateTab { tab: tab(t)? },
        Op::Close(ts, last) => Action::CloseTabs {
            tabs: ts.iter().filter_map(tab).collect(),
            last_closes_window: *last,
        },
        Op::Reopen(w) => Action::ReopenClosed {
            window: w.as_ref().and_then(window),
        },
        Op::Move(t, w, i) => Action::MoveTab {
            tab: tab(t)?,
            window: window(w)?,
            index: usize::from(*i) % 8,
        },
        Op::MoveTabs(w, ts, before) => {
            let window = window(w)?;
            let listed = &s.windows[&window].tab_ids;
            Action::MoveTabs {
                tabs: ts.iter().filter_map(|i| pick(listed, *i)).collect(),
                before: before.and_then(|i| pick(listed, i)),
                window,
            }
        }
        Op::MoveBehind(t, w, before) => {
            let window = window(w)?;
            let listed = &s.windows[&window].tab_ids;
            Action::MoveTabsBehind {
                tabs: vec![tab(t)?],
                before: before.and_then(|i| pick(listed, i)),
                window,
            }
        }
        Op::Pin(t, kind) => Action::SetPin {
            tab: tab(t)?,
            pin: [None, Some(TabPin::TILE), Some(TabPin::Row)][usize::from(*kind)].clone(),
        },
        Op::Navigate(t) => Action::Navigate {
            tab: tab(t)?,
            input: SITES[usize::from(*t) % SITES.len()].to_owned(),
        },
        Op::Commit(t, audible) => Action::UpdatePage {
            tab: tab(t)?,
            update: PageUpdate {
                url: Some(format!("https://commit{}.com/", t % 5)),
                title: Some(format!("Page {t}")),
                audible: Some(*audible),
                loading: Some(false),
                ..PageUpdate::default()
            },
        },
        Op::Sleep(t) => Action::SleepTabs {
            tabs: vec![tab(t)?],
        },
        Op::Duplicate(t) => Action::DuplicateTab {
            tab: tab(t)?,
            background: false,
        },
        Op::Clear(w) => Action::ClearUnpinned { window: window(w)? },
        Op::Undo(w) => Action::UndoClear { window: window(w)? },
        Op::Group(ts) => Action::CreateGroup {
            tabs: ts.iter().filter_map(tab).collect(),
            name: "G".into(),
        },
        Op::MoveGroup(g, before, pinned, parent) => Action::MoveGroup {
            group: pick(&p.groups, *g)?,
            before: before.as_ref().and_then(tab),
            pinned: *pinned,
            parent: parent.and_then(|i| pick(&p.groups, i)),
        },
        Op::TileFolder(ts, onto, before) => Action::AddToTileFolder {
            tabs: ts.iter().filter_map(tab).collect(),
            onto: tab(onto)?,
            before: before.as_ref().and_then(tab),
        },
        Op::AddToGroup(g, t) => Action::AddToGroup {
            group: pick(&p.groups, *g)?,
            tabs: vec![tab(t)?],
        },
        Op::Ungroup(g) => Action::Ungroup {
            group: pick(&p.groups, *g)?,
        },
        Op::LeaveGroups(t) => Action::RemoveFromGroups {
            tabs: vec![tab(t)?],
        },
        Op::CloseGroup(g) => Action::CloseGroup {
            group: pick(&p.groups, *g)?,
        },
        Op::PinGroup(g, on) => Action::UpdateGroup {
            group: pick(&p.groups, *g)?,
            patch: GroupPatch {
                pinned: Some(*on),
                collapsed: Some(!*on),
                ..GroupPatch::default()
            },
        },
        Op::Split(ts, horizontal) => Action::SplitTabs {
            tabs: ts.iter().filter_map(tab).collect(),
            orientation: if *horizontal {
                Orientation::Horizontal
            } else {
                Orientation::Vertical
            },
        },
        Op::SplitPane(w, side) => Action::OpenSplitPane {
            window: window(w)?,
            side: SplitSide::ALL[usize::from(*side)],
            url: Some("pane.com".into()),
        },
        Op::SplitBeside(t, side) => Action::SplitBeside {
            tab: tab(t)?,
            side: SplitSide::ALL[usize::from(*side)],
        },
        Op::RemovePane(t) => Action::RemoveFromSplit { tab: tab(t)? },
        Op::Unsplit(sp) => Action::Unsplit {
            split: pick(&p.splits, *sp)?,
        },
        Op::Swap(a, b) => Action::SwapPanes {
            a: tab(a)?,
            b: tab(b)?,
        },
        Op::MovePane(t, d) => Action::MovePane {
            tab: tab(t)?,
            direction: PaneDirection::ALL[usize::from(*d)],
        },
        Op::FocusPane(w, forward) => Action::FocusPane {
            window: window(w)?,
            delta: if *forward { 1 } else { -1 },
        },
        Op::Flip(sp) => Action::FlipSplit {
            split: pick(&p.splits, *sp)?,
        },
        Op::Resize(sp, r) => {
            let split = pick(&p.splits, *sp)?;
            let slots = s.splits[&split].slots.len();
            Action::ResizeSplit {
                split,
                sizes: (0..slots)
                    .map(|i| 1.0 + f64::from(*r % 7) * i as f64)
                    .collect(),
            }
        }
        Op::CreateProfile => Action::CreateProfile {
            name: format!("P{}", p.profiles.len()),
            color: None,
            icon: None,
        },
        Op::SwitchProfile(w, pr) => Action::SwitchProfile {
            window: window(w)?,
            profile: pick(&p.profiles, *pr)?,
        },
        Op::DeleteProfile(pr) => Action::DeleteProfile {
            profile: pick(&p.profiles, *pr)?,
        },
        Op::Settings(k) => Action::UpdateSettings {
            patch: match k % 7 {
                0 => SettingsPatch::new().set(
                    "newTabPosition",
                    NewTabPosition::ALL[usize::from(*k) / 7 % 3],
                ),
                1 => SettingsPatch::new().set(
                    "afterClosingTab",
                    AfterClosingTab::ALL[usize::from(*k) / 7 % 3],
                ),
                2 => SettingsPatch::new().set("autoHideTabs", k % 10 < 5),
                3 => SettingsPatch::new().set("pinnedTabsReopenAtPinnedUrl", k % 10 < 5),
                4 => SettingsPatch::new().set("shareTabsAcrossWindows", k % 10 < 5),
                5 => SettingsPatch::new().set("cmdClickCreatesTabGroup", k % 10 < 5),
                _ => SettingsPatch::new().set("restoreSession", k % 10 < 5),
            },
            from_sync: k % 7 == 0,
        },
        Op::Peek(w) => Action::OpenPeek {
            window: window(w)?,
            url: "peek.com".into(),
            source: (w % 3 == 0).then(|| tab(w)).flatten(),
        },
        Op::ClosePeek(w) => Action::ClosePeek { window: window(w)? },
        Op::PromotePeek(w) => Action::PromotePeek { window: window(w)? },
        Op::PromoteLittle(w) => Action::PromoteLittleArdia { window: window(w)? },
        Op::Cycle(w, forward) => Action::CycleTab {
            window: window(w)?,
            delta: if *forward { 1 } else { -1 },
        },
        Op::SelectAt(w, i) => Action::SelectTabAt {
            window: window(w)?,
            index: i.map(usize::from),
        },
        Op::LastWindow => Action::OpenLastWindowOrNew,
        Op::PinnedUrl(t, typed) => Action::SetPinnedUrl {
            tab: tab(t)?,
            url: typed.then(|| format!("https://home{}.com/", t % 3)),
        },
        Op::Download(id, w, st) => {
            let shown = &s.windows[&window(w)?];
            let incognito = shown.kind == WindowKind::Incognito;
            let profile = if incognito {
                s.engine_profile(&shown.profile_id.incognito_original())
            } else {
                s.engine_profile(&shown.profile_id)
            };
            let state = ["downloading", "finished", "failed", "cancelled"][usize::from(*st)];
            Action::UpsertDownload {
                download: Box::new(
                    serde_json::from_value(serde_json::json!({
                        "id": format!("d{}", id % 6),
                        "url": "https://dl.example/f",
                        "path": format!("/tmp/f{}", id % 6),
                        "state": state,
                        "profile": profile,
                        "offTheRecord": incognito,
                    }))
                    .unwrap(),
                ),
            }
        }
        Op::ClearDownloads(w) => Action::ClearDownloads {
            window: w.as_ref().and_then(window),
        },
        Op::CloseElsewhere(ts, shared) => {
            let tabs = ts.iter().filter_map(tab).collect();
            if *shared {
                Action::CloseSyncedTabs { tabs }
            } else {
                Action::CloseTabsClosedElsewhere { tabs }
            }
        }
        Op::CleanUp(ts) => Action::CleanUpTabs {
            tabs: ts.iter().filter_map(tab).collect(),
        },
        Op::CloseDuplicates(w) => Action::CloseDuplicateTabs { window: window(w)? },
        Op::ForgetTabs(ts) => Action::ForgetTabs {
            tabs: ts.iter().filter_map(tab).collect(),
        },
        Op::TearOff(ts) => Action::TearOffTabs {
            tabs: ts.iter().filter_map(tab).collect(),
            frame: None,
        },
        Op::MoveGroupToProfile(g, pr, background) => Action::MoveGroupToProfile {
            group: pick(&p.groups, *g)?,
            profile: pick(&p.profiles, *pr)?,
            background: *background,
            place: None,
        },
        Op::Tidy(w) => Action::TidyTabs {
            window: window(w)?,
            profile: None,
        },
        Op::DuplicateGroup(g) => Action::DuplicateGroup {
            group: pick(&p.groups, *g)?,
        },
        Op::DeleteGroup(g) => Action::DeleteGroup {
            group: pick(&p.groups, *g)?,
        },
        Op::ClearRecentlyClosed(w) => Action::ClearRecentlyClosed {
            window: w.as_ref().and_then(window),
        },
        Op::SplitLinkTab(t, page) => Action::SplitLinkTab {
            tab: tab(t)?,
            page: tab(page)?,
        },
        Op::RestoreLayout(from, to, close_others) => Action::RestoreLayout {
            window: window(to)?,
            layout: Box::new(SavedLayout::of(s, &window(from)?, None)?),
            close_others: *close_others,
        },
        Op::RestoreCrafted(to, spec, close_others) => {
            let window = window(to)?;
            let pin_keys: Vec<String> = s
                .windows
                .get(&window)?
                .tab_ids
                .iter()
                .filter_map(|id| s.tabs.get(id))
                .map(|t| t.pin_key().to_owned())
                .collect();
            Action::RestoreLayout {
                window,
                layout: Box::new(crafted_layout(spec, &pin_keys)),
                close_others: *close_others,
            }
        }
        Op::MoveGroupToWindow(g, w) => Action::MoveGroupToWindow {
            group: pick(&p.groups, *g)?,
            window: window(w)?,
        },
        Op::MoveTabsToProfile(ts, pr, before, background) => {
            let tabs = block(ts)?;
            let profile = pick(&p.profiles, *pr)?;
            Action::MoveTabsToProfile {
                before: before.and_then(|b| listed_beside(&tabs[0], &profile, b)),
                tabs,
                profile,
                background: *background,
            }
        }
        Op::DropTabsInProfile(ts, pr, before, lane) => {
            let tabs = block(ts)?;
            let profile = pick(&p.profiles, *pr)?;
            Action::DropTabsInProfile {
                before: before.and_then(|b| listed_beside(&tabs[0], &profile, b)),
                tabs,
                profile,
                lane: match lane {
                    Lane::List(g) => ProfileLane::List(g.and_then(|g| pick(&p.groups, g))),
                    Lane::Row => ProfileLane::Row,
                    Lane::Tile => ProfileLane::Tile,
                },
            }
        }
        Op::DropPinnedRows(ts, before) => {
            let tabs = block(ts)?;
            Action::DropPinnedRows {
                before: before.and_then(|b| beside(&tabs[0], b)),
                tabs,
            }
        }
        Op::PinTabs(ts, kind) => Action::PinTabs {
            tabs: block(ts)?,
            pin: [None, Some(TabPin::TILE), Some(TabPin::Row)][usize::from(*kind)].clone(),
        },
        Op::TidyPins(w) => {
            let untidy: Vec<WindowId> = p
                .windows
                .iter()
                .filter(|w| can_tidy_pins(s, w.as_str()))
                .cloned()
                .collect();
            Action::TidyPins {
                window: pick(&untidy, *w).or_else(|| window(w))?,
            }
        }
        Op::MovePage(t, webkit) => Action::MovePage {
            tab: tab(t)?,
            engine: if *webkit {
                PageEngine::Webkit
            } else {
                PageEngine::Chromium
            },
        },
        Op::GroupTabs(ts, pinned) => Action::GroupTabs {
            tabs: block(ts)?,
            name: "H".into(),
            pinned: *pinned,
        },
        Op::NewNestedGroup(g) => Action::NewNestedGroup {
            parent: pick(&p.groups, *g)?,
        },
        Op::DropIntoGroup(g, ts) => {
            let group = pick(&p.groups, *g)?;
            let lead = s.groups[&group].tab_ids.first()?;
            Action::DropIntoGroup {
                tabs: distinct(ts.iter().filter_map(|i| beside(lead, *i))),
                group,
            }
        }
        Op::MoveIntoFolder(g, t, before) => {
            let group = pick(&p.groups, *g)?;
            let lead = s.groups[&group].tab_ids.first()?;
            Action::MoveIntoFolder {
                tab: beside(lead, *t)?,
                before: before.and_then(|b| beside(lead, b)),
                group,
            }
        }
        Op::DropIntoSplit(t, anchor, side) => {
            let panes: Vec<TabId> = s.splits.values().flat_map(|s| s.tab_ids()).collect();
            let anchor = pick(&panes, *anchor)
                .filter(|_| anchor % 2 == 0)
                .or_else(|| tab(anchor))?;
            Action::DropIntoSplit {
                tab: beside(&anchor, *t)?,
                anchor,
                side: SplitSide::ALL[usize::from(*side)],
            }
        }
        Op::PutTabInPane(sp, pane, t) => {
            let pane = split_panes(s, &split(sp)?, *pane)?;
            Action::PutTabInPane {
                tab: beside(&pane, *t)?,
                pane,
            }
        }
        Op::ReplaceSplitPane(sp, pane, t) => {
            let pane = split_panes(s, &split(sp)?, *pane)?;
            Action::ReplaceSplitPane {
                tab: beside(&pane, *t)?,
                pane,
            }
        }
        Op::RemoveEmptySplitPane(t) => {
            let empty: Vec<TabId> = s
                .splits
                .values()
                .flat_map(|split| split.tab_ids())
                .filter(|t| is_new_tab_url(&s.tabs[t].url))
                .collect();
            Action::RemoveEmptySplitPane {
                tab: pick(&empty, *t)?,
            }
        }
        Op::RestackSplit(sp, r) => {
            let stacked: Vec<SplitId> = s
                .splits
                .values()
                .filter(|split| {
                    split
                        .slots
                        .iter()
                        .any(|slot| matches!(slot, SplitSlot::Stack { .. }))
                })
                .map(|split| split.id.clone())
                .collect();
            Action::RestackSplit {
                split: pick(&stacked, *sp)?,
                stack_sizes: [1.0, f64::from(r % 7)],
            }
        }
        Op::ReverseSplit(sp) => Action::ReverseSplit { split: split(sp)? },
        Op::LeaveTileFolder(ts) => {
            let foldered: Vec<TabId> = s
                .tabs
                .values()
                .filter(|t| t.pin.as_ref().is_some_and(|p| p.folder().is_some()))
                .map(|t| t.id.clone())
                .collect();
            Action::LeaveTileFolder {
                tabs: distinct(ts.iter().filter_map(|i| pick(&foldered, *i))),
            }
        }
        Op::ArrangeTabs(w, ts) => {
            let window = window(w)?;
            let listed = &s.windows[&window].tab_ids;
            let tabs = distinct(ts.iter().filter_map(|i| pick(listed, *i)));
            let moved = listed
                .iter()
                .filter(|t| tabs.contains(t))
                .zip(&tabs)
                .filter(|(was, now)| was != now)
                .map(|(_, now)| now.clone())
                .collect();
            Action::ArrangeTabs {
                window,
                tabs,
                moved,
            }
        }
        Op::Rearrange(op) => rearranged_as_after(s, op)?,
        Op::UntidyTabs(g, turn, pins) => Action::UntidyTabs {
            tidied: tidied_into(s, &pick(&p.groups, *g)?, *turn, *pins)?,
        },
        Op::RestoreClosed(e, w) => Action::RestoreClosed {
            id: pick(&closed_entries(s), *e)?,
            window: w.as_ref().and_then(window),
        },
        Op::PromotePeekBehind(w) => {
            let peeking: Vec<WindowId> = p
                .windows
                .iter()
                .filter(|w| s.windows[*w].chrome.peek.is_some())
                .cloned()
                .collect();
            Action::PromotePeekBehind {
                window: pick(&peeking, *w)?,
            }
        }
        Op::Dock(w, edge, kind, k) => Action::Dock {
            window: window(w)?,
            op: dock_op(*edge, *kind, *k),
        },
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: std::env::var("ARDIA_STATE_CASES").ok().and_then(|n| n.parse().ok()).unwrap_or(400), max_shrink_iters: 4000, ..ProptestConfig::default() })]

    #[test]
    fn any_sequence_of_actions_keeps_the_state_consistent(ops in proptest::collection::vec(op(), 1..90)) {
        keeps_the_state_consistent(&ops)?;
    }

    #[test]
    fn sharing_tabs_on_and_off_never_loses_a_page(ops in proptest::collection::vec(pinning_move(), 1..40)) {
        switching_sharing_keeps_every_page(&ops)?;
    }
}

fn switching_sharing_keeps_every_page(ops: &[Op]) -> Result<(), TestCaseError> {
    let mut w = World::new();
    w.open();
    for op in ops {
        if let Some(action) = action(&w.state, op) {
            let _ = w.try_act(action);
        }
    }
    for shared in [true, false] {
        let before = w.state.clone();
        let switch = Action::UpdateSettings {
            patch: SettingsPatch::new().set("shareTabsAcrossWindows", shared),
            from_sync: false,
        };
        w.act(switch.clone());
        check_invariants(&w.state);
        let lost = lost_for_good(&before, &switch, &w.state, w.now);
        prop_assert!(lost.is_empty(), "sharing: {} lost {:?}", shared, lost);
    }
    Ok(())
}

fn keeps_the_state_consistent(ops: &[Op]) -> Result<(), TestCaseError> {
    let mut w = World::new();
    w.open();
    let mut cleared = Vec::new();
    for (step, op) in ops.iter().enumerate() {
        let Some(action) = action(&w.state, op) else {
            continue;
        };
        let before = w.state.session_json();
        let shown = format!("{action:?}");
        let asked = (w.state.clone(), action.clone());
        let held = step.is_multiple_of(2).then(|| {
            let tabs: Vec<_> = w
                .state
                .tabs
                .iter()
                .map(|(id, tab)| (id.clone(), (**tab).clone()))
                .collect();
            (w.state.clone(), tabs)
        });
        let restored_into = match &action {
            Action::RestoreLayout { window, .. }
                if matches!(op, Op::RestoreCrafted(..))
                    && !has_split_unpinned_group(&w.state, window) =>
            {
                Some(window.clone())
            }
            _ => None,
        };
        match w.try_act(action) {
            Ok(_) => {
                check_invariants(&w.state);
                let (was, action) = &asked;
                if let Action::ClearRecentlyClosed { window } = action {
                    cleared.extend(cleared_by(was, window.as_ref()));
                    let lost = first_lost_history(&w, &cleared);
                    prop_assert_eq!(lost, None, "{} forgets a history", shown);
                }
                if let Action::MoveTabsBehind { tabs, window, .. } = action
                    && !was.in_pinned_container(tabs[0].as_str())
                    && let Some(reading) = was.active_tab(window.as_str())
                {
                    let now = w.state.active_tab(window.as_str());
                    let expected = match &reading.page.kind {
                        PageKind::Frozen { holder } if tabs.contains(holder) => {
                            prop_assert!(
                                now.is_some_and(
                                    |t| t.page.has_page() && t.profile_id == reading.profile_id
                                ),
                                "{} did not bring back the live page",
                                shown
                            );
                            holder
                        }
                        _ => &reading.id,
                    };
                    prop_assert_eq!(
                        now.map(|t| &t.id),
                        Some(expected),
                        "{} changed the page shown",
                        shown
                    );
                }
                let lost = lost_for_good(was, action, &w.state, w.now);
                prop_assert!(lost.is_empty(), "{} lost {:?} for good", shown, lost);
                let taken = pages_taken_from_the_front(was, &w.state);
                prop_assert!(
                    taken.is_empty(),
                    "{} took {:?} from the front",
                    shown,
                    taken
                );
                if let Action::ClearUnpinned { window } = action
                    && was.cleared.get(window) != w.state.cleared.get(window)
                    && let Some(cleared) = w.state.cleared.get(window)
                    && cleared.entries.iter().any(|e| e.tab_id == cleared.selected)
                    && let Some(replacement) = &cleared.replacement
                {
                    let mut undone = World {
                        state: w.state.clone(),
                        ids: IdGen::with_launch("undo"),
                        now: w.now,
                    };
                    if undone
                        .try_act(Action::UndoClear {
                            window: window.clone(),
                        })
                        .is_ok()
                    {
                        check_invariants(&undone.state);
                        prop_assert!(
                            !undone.state.tabs.contains_key(replacement),
                            "undoing {} left its New Tab open",
                            shown
                        );
                    }
                }
                if let Action::Rearrange { to, .. } = action
                    && !w.state.settings.share_tabs_across_windows
                    && !arranges_a_split_across_groups(&w.state, to)
                {
                    let landed = to.current(&w.state);
                    prop_assert_eq!(landed.as_ref(), Some(&**to), "{} missed its target", shown);
                }
                if let Some(window) = restored_into
                    && !has_split_across_groups(&w.state, &window)
                {
                    prop_assert!(
                        !has_split_unpinned_group(&w.state, &window)
                            || no_order_keeps_groups_whole(&w.state, &window),
                        "{} cut a group in two",
                        shown
                    );
                }
            }
            Err(_) => prop_assert_eq!(
                &w.state.session_json(),
                &before,
                "{} failed but changed the state",
                shown
            ),
        }
        if let Some((held, tabs)) = held {
            prop_assert_eq!(
                &held.session_json(),
                &before,
                "{} changed a snapshot taken before it",
                shown
            );
            prop_assert!(
                held.tabs
                    .iter()
                    .map(|(id, tab)| (id, &**tab))
                    .eq(tabs.iter().map(|(id, tab)| (id, tab))),
                "{} changed a tab in a snapshot taken before it",
                shown
            );
        }
    }
    prop_assert_eq!(first_lost_history(&w, &cleared), None);
    let once = reloaded(&w.state, w.now + 1);
    check_invariants(&once);
    let twice = reloaded(&once, w.now + 1);
    prop_assert_eq!(once.session_json(), twice.session_json());
    Ok(())
}

fn layout_shape(mut layout: SavedLayout) -> SavedLayout {
    layout.window = None;
    layout.profile = None;
    for tab in &mut layout.tabs {
        tab.id = None;
        tab.pin_key = None;
        tab.profile = None;
    }
    for group in &mut layout.groups {
        group.id = None;
    }
    for folder in &mut layout.folders {
        folder.id = None;
    }
    for split in &mut layout.splits {
        split.id = None;
    }
    layout
}

proptest! {
    #![proptest_config(ProptestConfig { cases: std::env::var("ARDIA_STATE_CASES").ok().and_then(|n| n.parse().ok()).unwrap_or(200), max_shrink_iters: 4000, ..ProptestConfig::default() })]

    #[test]
    fn any_window_s_layout_restores_into_a_new_window_unchanged(ops in proptest::collection::vec(op(), 1..60)) {
        restores_each_window_unchanged(&ops)?;
    }
}

fn restores_each_window_unchanged(ops: &[Op]) -> Result<(), TestCaseError> {
    let mut w = World::new();
    w.open();
    for op in ops
        .iter()
        .filter(|op| !matches!(op, Op::RestoreCrafted(..)))
    {
        if let Some(action) = action(&w.state, op) {
            let _ = w.try_act(action);
        }
    }
    let windows: Vec<WindowId> = w
        .state
        .window_order
        .iter()
        .filter(|id| w.state.windows[*id].kind == WindowKind::Main)
        .cloned()
        .collect();
    for from in windows {
        let Some(profile) = w.state.windows.get(&from).map(|win| win.profile_id.clone()) else {
            continue;
        };
        let to = w
            .act(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(profile),
                url: None,
                frame: None,
            })
            .window
            .expect("a window");
        let Some(saved) = SavedLayout::of(&w.state, &from, None) else {
            continue;
        };
        let split_unpinned_group = has_split_unpinned_group(&w.state, &from);
        if saved.tabs.is_empty() {
            continue;
        }
        let shown = format!("{saved:?}");
        let restored = w.try_act(Action::RestoreLayout {
            window: to.clone(),
            layout: Box::new(saved.clone()),
            close_others: true,
        });
        prop_assert!(restored.is_ok(), "{:?} refused {}", restored, shown);
        check_invariants(&w.state);
        let mut read =
            SavedLayout::of(&w.state, &to, saved.profile.as_ref()).expect("the new window");
        for (now, was) in read.tabs.iter_mut().zip(&saved.tabs) {
            let live = now.id.as_ref().is_some_and(|id| {
                !matches!(
                    w.state.tabs[id].page.kind,
                    PageKind::Idle | PageKind::Asleep
                )
            });
            if live {
                now.url = was.url.clone();
                now.title = was.title.clone();
                now.favicon = was.favicon.clone();
            }
            if was.url.is_empty() {
                now.pinned_url = was.pinned_url.clone();
            }
        }
        if !split_unpinned_group {
            prop_assert_eq!(layout_shape(read), layout_shape(saved));
        }
    }
    Ok(())
}

fn joins_two_groups(state: &BrowserState, split: &SplitView) -> bool {
    let panes = split.tab_ids();
    let mut groups = panes.iter().filter_map(|id| state.group_of(id.as_str()));
    groups
        .next()
        .is_some_and(|first| groups.any(|g| g.id != first.id))
}

fn has_split_across_groups(state: &BrowserState, window: &WindowId) -> bool {
    state
        .splits
        .values()
        .any(|s| s.window_id == *window && joins_two_groups(state, s))
}

fn arranges_a_split_across_groups(state: &BrowserState, to: &Arrangement) -> bool {
    to.tabs
        .iter()
        .filter_map(|t| state.split_of(t.id.as_str()))
        .any(|split| joins_two_groups(state, split))
}

fn no_order_keeps_groups_whole(state: &BrowserState, window: &WindowId) -> bool {
    fn any_order(order: &mut [TabId], start: usize, valid: &impl Fn(&[TabId]) -> bool) -> bool {
        if start == order.len() {
            return valid(order);
        }
        (start..order.len()).any(|i| {
            order.swap(start, i);
            let found = any_order(order, start + 1, valid);
            order.swap(start, i);
            found
        })
    }

    let mut order: Vec<_> = state.windows[window]
        .tab_ids
        .iter()
        .filter(|id| {
            state.split_of(id.as_str()).is_some()
                || state.group_of(id.as_str()).is_some_and(|g| !g.pinned)
        })
        .cloned()
        .collect();
    if order.len() > 8 {
        return has_multiple_splits_with_loose_and_grouped_panes(state, window);
    }

    let members = state::groups::pinned_group_members(&state.groups);
    let rank = |id: &TabId| state::state::section_rank(&state.tabs[id], &members);
    let mut blocks: Vec<_> = state
        .groups
        .values()
        .filter(|g| g.window_id == *window && !g.pinned)
        .map(|g| g.tab_ids.clone())
        .collect();
    for split in state.splits.values().filter(|s| s.window_id == *window) {
        let panes = split.tab_ids();
        for section in [1, 2] {
            blocks.push(
                panes
                    .iter()
                    .filter(|id| rank(id) == section)
                    .cloned()
                    .collect(),
            );
        }
    }
    !any_order(&mut order, 0, &|order| {
        order.is_sorted_by_key(rank) && blocks.iter().all(|tabs| contiguous(order, tabs))
    })
}

fn has_multiple_splits_with_loose_and_grouped_panes(
    state: &BrowserState,
    window: &WindowId,
) -> bool {
    state
        .splits
        .values()
        .filter(|s| s.window_id == *window)
        .filter(|s| {
            let panes = s.tab_ids();
            let grouped = |id: &TabId| state.group_of(id.as_str()).is_some();
            panes.iter().any(grouped) && !panes.iter().all(grouped)
        })
        .nth(1)
        .is_some()
}

fn contiguous(order: &[TabId], tabs: &[TabId]) -> bool {
    tabs.len() < 2
        || order
            .windows(tabs.len())
            .any(|span| span.iter().all(|id| tabs.contains(id)))
}

fn has_split_unpinned_group(state: &BrowserState, window: &WindowId) -> bool {
    let order = &state.windows[window].tab_ids;
    state
        .groups
        .values()
        .filter(|g| g.window_id == *window && !g.pinned)
        .any(|g| !contiguous(order, &g.tab_ids))
}

#[test]
fn only_two_loose_panes_can_border_a_whole_group_in_separate_splits() {
    let loose = (0, None, None, None, false);
    let grouped = (0, Some(0), None, None, false);
    let pair = |a, b| (false, vec![(a, None), (b, None)]);
    let mut spec = Crafted {
        tabs: vec![loose, loose, grouped, grouped, grouped, grouped],
        groups: vec![(None, false, false)],
        folders: 0,
        splits: vec![pair(0, 2), pair(1, 3)],
        active: None,
        wild: false,
    };
    let impossible = |spec: &Crafted| {
        let mut w = World::new();
        let window = w.open();
        w.act(Action::RestoreLayout {
            window: window.clone(),
            layout: Box::new(crafted_layout(spec, &[])),
            close_others: true,
        });
        check_invariants(&w.state);
        assert_eq!(w.state.splits.len(), spec.splits.len());
        no_order_keeps_groups_whole(&w.state, &window)
    };
    assert!(!impossible(&spec));
    spec.tabs.push(loose);
    spec.splits.push(pair(6, 4));
    assert!(impossible(&spec));
    let unsplit = Crafted {
        tabs: vec![grouped; 9],
        splits: Vec::new(),
        ..spec
    };
    assert!(!impossible(&unsplit));
}

fn sharing_top_apps(profiles: usize) -> World {
    let mut w = World::new();
    let home = w.default_profile();
    let mut all = vec![home.clone()];
    for n in 1..profiles {
        let profile = w.create_profile(&format!("Shared {n}"));
        w.act(Action::ShareProfileData {
            profile: profile.clone(),
            with: home.clone(),
        });
        all.push(profile);
    }
    for profile in all {
        let patch = ProfilePatch {
            share_top_apps: Some(true),
            ..ProfilePatch::default()
        };
        w.act(Action::UpdateProfile { profile, patch });
    }
    let window = w.open();
    let app = w.open_tab(&window, "https://app.test/");
    w.set_pin(&app, Some(TabPin::TILE));
    w
}

fn shared_top_apps(s: &BrowserState) -> BTreeSet<(&ProfileId, &str)> {
    let is_tile = |pin: &Option<TabPin>| pin.as_ref().is_some_and(TabPin::is_tile);
    let shares = |profile: &ProfileId| s.profiles.get(profile).is_some_and(|p| p.share_top_apps);
    let main = |t: &&Arc<Tab>| s.windows[&t.window_id].kind == WindowKind::Main;
    let shown = s.tabs.values().filter(main).filter(|t| is_tile(&t.pin));
    let aside = s.persisted.parked_pins.iter().flat_map(|(profile, park)| {
        let tiles = park.tabs.iter().filter(|t| is_tile(&t.snapshot.pin));
        tiles.map(move |t| (profile, t.id.as_str()))
    });
    shown
        .map(|t| (&t.profile_id, t.pin_key()))
        .chain(aside)
        .filter(|(profile, _)| shares(profile))
        .collect()
}

fn had_its_page(before: &BrowserState, after: &BrowserState, key: &str) -> bool {
    let is_tile = |pin: &Option<TabPin>| pin.as_ref().is_some_and(TabPin::is_tile);
    let shares = |profile: &ProfileId| {
        before
            .profiles
            .get(profile)
            .is_some_and(|p| p.share_top_apps)
    };
    let now = after
        .tabs
        .values()
        .find(|t| is_tile(&t.pin) && t.pin_key() == key);
    let page = now.map(|t| t.pin_home().to_owned());
    let shown = before
        .tabs
        .values()
        .filter(|t| shares(&t.profile_id) && is_tile(&t.pin));
    let aside = before
        .persisted
        .parked_pins
        .iter()
        .filter(|(p, _)| shares(p));
    let mut aside = aside
        .flat_map(|(_, park)| &park.tabs)
        .filter(|t| is_tile(&t.snapshot.pin));
    page.is_some_and(|page| {
        shown.map(|t| t.pin_home()).any(|home| home == page)
            || aside.any(|t| t.snapshot.pinned_url.as_ref().unwrap_or(&t.snapshot.url) == &page)
    })
}

fn missing_top_apps(s: &BrowserState) -> BTreeSet<(ProfileId, String)> {
    let have = shared_top_apps(s);
    let keys: BTreeSet<&str> = have.iter().map(|(_, key)| *key).collect();
    let sharing = s.profiles.values().filter(|p| p.share_top_apps);
    let kept_elsewhere = |profile: &ProfileId, key: &str| {
        let mut shown = s.tabs.values().filter(|t| t.profile_id == *profile);
        let aside = s.persisted.parked_pins.get(profile);
        let mut aside = aside.into_iter().flat_map(|park| &park.tabs);
        shown.any(|t| t.pin_key() == key && s.in_pinned_container(t.id.as_str()))
            || aside.any(|t| t.id == key)
    };
    sharing
        .flat_map(|p| keys.iter().map(move |key| (&p.id, *key)))
        .filter(|(profile, key)| !kept_elsewhere(profile, key))
        .map(|(profile, key)| (profile.clone(), key.to_owned()))
        .collect()
}

#[test]
fn shared_top_apps_stay_when_a_tab_arrives_or_one_moves_to_another_profile() {
    let mut runner = TestRunner::deterministic();
    let step = (op(), any::<u8>(), any::<u8>(), 0u8..10);
    let sequences = proptest::collection::vec(step, 1..60);
    let mut checked = 0;
    for n in 0..600 {
        let steps = sequences.new_tree(&mut runner).expect("steps").current();
        let mut w = sharing_top_apps(2 + n % 2);
        let away = w.create_profile("Away");
        for (op, window, profile, kind) in &steps {
            if let Some(action) = action(&w.state, op) {
                let _ = w.try_act(action);
            }
            let p = pools(&w.state);
            let mut main = p.windows;
            main.retain(|id| w.state.windows[id].kind == WindowKind::Main);
            let (Some(window), Some(profile)) = (pick(&main, *window), pick(&p.profiles, *profile))
            else {
                continue;
            };
            let target = profile.clone();
            let leads_to_a_sharing_profile = w.state.profiles[&profile].share_top_apps;
            let (url, background) = (Some("https://behind.test/".to_owned()), kind % 3 > 0);
            let brings = *kind == 6 && w.state.profiles.contains_key(&away);
            let brought = brings.then(|| {
                let tab = NewTab {
                    url: Some(format!("https://brought.test/{n}/{checked}")),
                    profile: Some(away.clone()),
                    pin: Some(TabPin::TILE),
                    background: true,
                    ..NewTab::default()
                };
                let window = window.clone();
                w.act(Action::NewTab { window, tab }).tab.expect("a tab")
            });
            let shown = w.state.windows[&window].tab_ids.iter();
            let is_tile = |id: &&TabId| {
                let pin = &w.state.tabs[*id].pin;
                pin.as_ref().is_some_and(TabPin::is_tile)
            };
            let first = shown.filter(is_tile).take(1).cloned().collect();
            let tile = brought.map_or(first, |tab| vec![tab]);
            let shows_target = w.state.windows[&window].profile_id == profile;
            let drops = *kind > 7 && shows_target;
            let from_another = |id: &&TabId| {
                let tab = &w.state.tabs[*id];
                tab.profile_id != profile && tab.pin.as_ref().is_some_and(TabPin::is_tile)
            };
            let listed = w.state.windows[&window].tab_ids.iter();
            let dragged = listed.filter(from_another).take(1).cloned().collect();
            let action = if drops {
                let lane = if *kind == 8 {
                    ProfileLane::Row
                } else {
                    ProfileLane::List(None)
                };
                Action::DropTabsInProfile {
                    tabs: dragged,
                    profile,
                    before: None,
                    lane,
                }
            } else if *kind > 7 {
                continue;
            } else if *kind == 7 {
                Action::CloseWindow { window }
            } else if *kind == 0 {
                Action::SwitchProfile { window, profile }
            } else if *kind == 5 {
                Action::DropTabsInProfile {
                    tabs: tile,
                    profile,
                    before: None,
                    lane: ProfileLane::Tile,
                }
            } else if *kind > 2 {
                Action::MoveTabsToProfile {
                    tabs: tile,
                    profile,
                    before: None,
                    background,
                }
            } else {
                let tab = NewTab {
                    url,
                    profile: Some(profile),
                    background,
                    ..NewTab::default()
                };
                Action::NewTab { window, tab }
            };
            let before = w.state.clone();
            if w.try_act(action.clone()).is_err() {
                continue;
            }
            check_invariants(&w.state);
            checked += 1;
            if drops {
                continue;
            }
            let moves = (3..7).contains(kind);
            if moves && !leads_to_a_sharing_profile {
                continue;
            }
            let (had, has) = (shared_top_apps(&before), shared_top_apps(&w.state));
            let gone: Vec<_> = had.difference(&has).collect();
            assert!(
                gone.is_empty(),
                "sequence {n}: {action:?} unpinned {gone:?}"
            );
            let (was, missing) = (missing_top_apps(&before), missing_top_apps(&w.state));
            let mut new: Vec<_> = missing.difference(&was).collect();
            new.retain(|(_, key)| !had_its_page(&before, &w.state, key));
            assert!(new.is_empty(), "sequence {n}: {action:?} left out {new:?}");
            let joined_the_same_pin = |id: &TabId| {
                let was = &before.tabs[id];
                let mut there = w.state.tabs.values().filter(|t| t.profile_id == target);
                moves
                    && was.url == was.pin_home()
                    && there.any(|t| {
                        t.is_pinned()
                            && t.pin_key() == was.pin_key()
                            && t.pin_home() == was.pin_home()
                    })
            };
            let mut lost = lost_for_good(&before, &action, &w.state, w.now);
            lost.retain(|id| !joined_the_same_pin(id));
            assert!(lost.is_empty(), "sequence {n}: {action:?} lost {lost:?}");
        }
    }
    assert!(checked > 5000, "only {checked} steps were checked");
}

fn replay(ops: &[Op]) {
    keeps_the_state_consistent(ops).unwrap();
}

macro_rules! classify_actions {
    (
        generated { $($generated:ident)* }
        generated_but_never_saved { $($unsaved:ident)* }
        layout_without_an_op { $($missing:ident)* }
        not_layout { $($other:ident)* }
    ) => {
        const GENERATED: &[&str] = &[$(stringify!($generated)),*];

        fn generated_name(action: &Action) -> Option<&'static str> {
            match action {
                $(Action::$generated { .. } => Some(stringify!($generated)),)*
                $(Action::$unsaved { .. })|* => None,
                $(Action::$missing { .. })|* => None,
                $(Action::$other { .. })|* => None,
            }
        }
    };
}

classify_actions! {
    generated {
        OpenWindow CloseWindow TearOffTabs OpenLastWindowOrNew FocusWindow Dock SwitchProfile
        PromoteLittleArdia NewTab ActivateTab SelectTabAt CycleTab CloseTabs CloseSyncedTabs
        CloseTabsClosedElsewhere ForgetTabs ReopenClosed RestoreClosed RestoreLayout
        ClearRecentlyClosed MoveTab MoveTabs MoveTabsBehind SetPin DropPinnedRows PinTabs MoveTabsToProfile
        DropTabsInProfile MovePage Navigate UpdatePage SleepTabs DuplicateTab SetPinnedUrl
        ClearUnpinned CloseDuplicateTabs ArrangeTabs CleanUpTabs TidyTabs TidyPins UntidyTabs
        Rearrange UndoClear CreateGroup GroupTabs UpdateGroup AddToGroup DropIntoGroup MoveIntoFolder
        RemoveFromGroups Ungroup CloseGroup DeleteGroup DuplicateGroup NewNestedGroup
        MoveGroupToWindow MoveGroupToProfile SplitTabs OpenSplitPane SplitBeside RemoveFromSplit
        Unsplit SwapPanes ResizeSplit RestackSplit FlipSplit ReverseSplit FocusPane MovePane
        DropIntoSplit SplitLinkTab MoveGroup AddToTileFolder LeaveTileFolder ReplaceSplitPane
        PutTabInPane RemoveEmptySplitPane CreateProfile DeleteProfile UpdateSettings PromotePeek
        PromotePeekBehind
    }
    generated_but_never_saved {
        OpenPeek ClosePeek UpsertDownload ClearDownloads
    }
    layout_without_an_op {
        OpenBackgroundWindow CancelFreshTab UnloadTopApp PopOutTopApp SelectTabs RemoveClosedPin
        RenameTileFolder KeepPinnedUrl CreateProfileAs OpenInContainer MoveTabToContainer ReorderProfiles
        OpenPeekAt
    }
    not_layout {
        SetWindowFrame SetFullScreen ToggleSidebar SetAutoHideTabs SetSidebarPeeking
        SetLastTabKeepsWindow
        SetTabLayout RenameTab SetTileLetters SetTabLiveItem SetTabIcon SetMuted SetSiteMuted
        SetZoom SetEngine MarkPageMade RequestAgain SetPrompts ForgetPages ReturnToPinnedUrl
        ToggleReopenAtPinnedUrl SetSyncMark RememberFolderLooks ForgetFolderLooks
        ForgetSyncRetired UpdateProfile ShareProfileData CreateContainer UpdateContainer
        DeleteContainer ApplyConfigSettings ApplySyncedSettings InferSettings SetShortcut ResetShortcut SetFind
        SetPopover SetCommandBar PushToast DismissToast RemoveDownload RemoveDownloads
        NoteEngineDownloadsListed ClearDownloadAddresses KeepDownloadAddresses SettleDownloadAddresses ForgetEngineRemovals RecordVisit UpdateVisit RemoveHistory RemoveHistoryPages
        DropHistoryPages DropHistoryRanges ClearHistory RecordTypedRedirect ReplaceHistory AddBookmark RemoveBookmark MoveBookmark
        SetAirTraffic RenameBookmark UpdateBookmark AddBookmarkFolder AddBookmarkAt
        MoveBookmarks RemoveBookmarks RestoreBookmarks
    }
}

#[test]
fn every_generated_action_changes_the_saved_session() {
    let mut runner = TestRunner::deterministic();
    let sequences = proptest::collection::vec(op(), 1..90);
    let mut unseen: BTreeSet<&str> = GENERATED.iter().copied().collect();
    for _ in 0..3000 {
        if unseen.is_empty() {
            break;
        }
        let ops = sequences.new_tree(&mut runner).expect("ops").current();
        let mut w = World::new();
        w.open();
        for op in &ops {
            let Some(action) = action(&w.state, op) else {
                continue;
            };
            let watched = generated_name(&action)
                .filter(|name| unseen.contains(name))
                .map(|name| (name, w.state.session_json()));
            let applied = w.try_act(action).is_ok();
            if let Some((name, before)) = watched
                && applied
                && w.state.session_json() != before
            {
                unseen.remove(name);
            }
        }
    }
    assert!(
        unseen.is_empty(),
        "these actions never change the saved session: {unseen:?}"
    );
}

#[test]
fn failures_saved_before_the_regressions_file_went_stale_stay_fixed() {
    use Op::*;
    let blank = |group| (0, group, None, None, false);
    let grouped = blank(Some(0));
    let loose = blank(None);
    let crafted = Box::new(Crafted {
        tabs: vec![grouped, grouped, loose, loose, grouped, loose],
        groups: vec![(None, false, false)],
        folders: 0,
        splits: vec![(false, vec![(2, None), (7, None)])],
        active: None,
        wild: false,
    });
    for ops in [
        vec![
            OpenWindow(2, false),
            RemovePane(0),
            Pin(50, 1),
            Close(vec![187, 158], false),
            OpenWindow(0, false),
            Close(vec![89, 26], false),
            Peek(138),
            OpenWindow(0, false),
            CloseWindow(1),
            CloseWindow(61),
            TileFolder(vec![80], 45, None),
        ],
        vec![
            Pin(0, 1),
            CloseWindow(0),
            OpenWindow(2, true),
            OpenWindow(0, false),
            PromoteLittle(14),
            Close(vec![127], false),
            TileFolder(vec![108], 109, None),
        ],
        vec![
            Pin(0, 1),
            Close(vec![0], false),
            TileFolder(vec![125], 30, None),
            NewTab(0, false, None, false),
            NewTab(0, false, None, false),
            OpenWindow(1, false),
            Group(vec![87]),
            NewTab(0, false, None, false),
            OpenWindow(0, false),
            Duplicate(0),
            MoveGroup(0, None, true, None),
            Navigate(10),
        ],
        vec![
            Pin(0, 1),
            NewTab(0, false, None, false),
            NewTab(0, false, None, false),
            NewTab(0, false, None, false),
            NewTab(0, false, None, false),
            Close(vec![26, 37], false),
            FocusWindow(0),
            Close(vec![1], false),
            Reopen(None),
            SplitPane(0, 0),
            ClosePeek(0),
            TearOff(vec![9]),
            Commit(124, false),
        ],
        vec![
            FocusWindow(0),
            FocusWindow(0),
            FocusWindow(0),
            NewTab(0, false, None, false),
            NewTab(0, false, None, false),
            TearOff(vec![0]),
            TearOff(vec![67]),
            Close(vec![0], false),
            FocusWindow(0),
            NewTab(0, false, None, false),
            FocusWindow(0),
            FocusWindow(0),
            FocusWindow(0),
            SplitPane(113, 0),
            Clear(33),
            Reopen(None),
            Pin(3, 1),
            TileFolder(vec![25], 33, None),
        ],
        vec![
            NewTab(0, false, None, false),
            Duplicate(0),
            Group(vec![142]),
            Group(vec![19]),
            PinGroup(126, true),
            Navigate(0),
            DuplicateGroup(44),
            CloseWindow(0),
            CreateProfile,
            CreateProfile,
            CreateProfile,
            Reopen(None),
        ],
        vec![
            FocusWindow(0),
            NewTab(0, false, None, false),
            RestoreLayout(0, 0, false),
            RestoreCrafted(0, crafted, false),
            Close(vec![164], false),
        ],
        vec![
            OpenWindow(0, false),
            Pin(151, 1),
            Move(121, 188, 1),
            Commit(187, false),
            FocusWindow(0),
            Sleep(0),
            Group(vec![16]),
            MoveGroup(0, None, true, None),
        ],
    ] {
        replay(&ops);
        restores_each_window_unchanged(&ops).unwrap();
    }
}

fn world_after(ops: &[Op]) -> World {
    let mut w = World::new();
    w.open();
    for op in ops {
        if let Some(action) = action(&w.state, op) {
            let _ = w.try_act(action);
        }
    }
    w
}

#[test]
fn a_pane_whose_pin_was_pinned_again_loses_no_page_however_the_other_pane_closes() {
    use Op::*;
    let pinned_tab = vec![
        Navigate(223),
        OpenWindow(0, true),
        Pin(176, 2),
        Commit(9, false),
        DropIntoSplit(8, 220, 1),
        DropIntoSplit(14, 113, 3),
        Pin(255, 1),
    ];
    let pinned_folder = vec![
        OpenWindow(0, true),
        GroupTabs(vec![107], true),
        Commit(160, false),
        Commit(126, false),
        DropIntoSplit(144, 24, 0),
        Pin(241, 1),
        DropIntoSplit(122, 180, 0),
    ];
    let found_on_ci = vec![
        OpenWindow(0, false),
        Peek(91),
        PromotePeek(181),
        NewTab(35, false, None, false),
        ForgetTabs(vec![17]),
        DropPinnedRows(vec![3], Some(0)),
        CreateProfile,
        Reopen(None),
        Commit(15, false),
        DropTabsInProfile(vec![8], 104, None, Lane::Row),
        Duplicate(105),
        NewTab(138, false, None, false),
        GroupTabs(vec![134, 31], false),
        DuplicateGroup(55),
        RestoreLayout(128, 29, false),
        Pin(225, 2),
        DropIntoSplit(213, 15, 0),
        Move(42, 11, 0),
        MoveGroupToProfile(103, 49, false),
        Navigate(175),
        DropIntoSplit(215, 58, 0),
        TearOff(vec![22]),
        Ungroup(1),
        DeleteProfile(1),
        NewTab(24, false, None, false),
        Unsplit(115),
        OpenWindow(0, false),
        OpenWindow(0, false),
    ];
    for (ops, closed) in [
        (pinned_tab, vec![1]),
        (pinned_folder, vec![0]),
        (found_on_ci, vec![14, 124]),
    ] {
        let before = world_after(&ops);
        let pools = pools(&before.state);
        let tabs = distinct(closed.iter().filter_map(|at| pick(&pools.tabs, *at)));
        assert!(!before.state.splits.is_empty() && !tabs.is_empty());
        let by_hand = |last_closes_window| Action::CloseTabs {
            tabs: tabs.clone(),
            last_closes_window,
        };
        for close in [
            by_hand(false),
            by_hand(true),
            Action::CloseTabsClosedElsewhere { tabs: tabs.clone() },
            Action::CloseSyncedTabs { tabs: tabs.clone() },
        ] {
            let mut w = world_after(&ops);
            w.act(close.clone());
            check_invariants(&w.state);
            let lost = lost_for_good(&before.state, &close, &w.state, w.now);
            assert!(lost.is_empty(), "{close:?} lost {lost:?}");
        }
    }
}

#[test]
fn a_pinned_group_tab_keeps_its_pinned_url_when_its_window_s_layout_is_restored() {
    use Op::*;
    restores_each_window_unchanged(&[
        Pin(0, 2),
        Group(vec![0]),
        Close(vec![0], false),
        OpenWindow(0, false),
        Navigate(28),
        SplitPane(0, 0),
        NewTab(0, false, None, false),
        NewTab(0, false, None, false),
        Pin(241, 0),
    ])
    .unwrap();
}

#[test]
fn restoring_a_layout_over_a_full_window_keeps_a_sleeping_pins_page() {
    replay(&[
        Op::RestoreCrafted(
            0,
            Box::new(Crafted {
                tabs: vec![
                    (1, None, None, None, false),
                    (0, None, None, None, false),
                    (0, None, None, None, false),
                    (0, None, None, None, false),
                    (0, None, None, None, false),
                    (0, None, None, None, false),
                ],
                groups: vec![],
                folders: 0,
                splits: vec![],
                active: None,
                wild: false,
            }),
            false,
        ),
        Op::SplitPane(0, 0),
        Op::SplitPane(0, 0),
        Op::SplitBeside(28, 0),
        Op::Duplicate(0),
        Op::Commit(67, false),
        Op::RestoreLayout(0, 0, false),
        Op::Peek(0),
        Op::TearOff(vec![141]),
        Op::RemoveEmptySplitPane(112),
        Op::ReplaceSplitPane(9, 27, 4),
        Op::RestoreLayout(32, 104, false),
        Op::RestoreLayout(152, 14, false),
        Op::RestoreCrafted(
            44,
            Box::new(Crafted {
                tabs: vec![(0, None, None, None, false), (0, None, None, None, false)],
                groups: vec![],
                folders: 0,
                splits: vec![],
                active: None,
                wild: false,
            }),
            false,
        ),
        Op::MoveGroupToProfile(0, 0, false),
        Op::RestoreLayout(14, 133, true),
        Op::Duplicate(2),
        Op::OpenWindow(2, false),
        Op::Close(vec![146], false),
        Op::RestoreLayout(65, 190, true),
    ]);
}

#[test]
fn moving_a_split_group_to_another_profile_keeps_its_panes_unpinned() {
    let mut w = World::new();
    let window = w.open();
    let away = w.create_profile("Away");
    let row = w.open_tab(&window, "https://row.example/");
    let grouped = w.open_tab(&window, "https://grouped.example/");
    w.set_pin(&row, Some(TabPin::Row));
    let made = w.act(Action::CreateGroup {
        tabs: vec![grouped.clone()],
        name: "G".into(),
    });
    w.act(Action::SplitTabs {
        tabs: vec![grouped, row],
        orientation: Orientation::Vertical,
    });
    check_invariants(&w.state);
    let move_group = Action::MoveGroupToProfile {
        group: made.group.expect("the group"),
        profile: away,
        background: false,
        place: None,
    };
    let moved = w.act(move_group).group.expect("the moved group");
    check_invariants(&w.state);
    let panes = &w.state.groups[&moved].tab_ids;
    assert_eq!(panes.len(), 2);
    let split = w
        .state
        .split_of(panes[0].as_str())
        .expect("the moved split");
    assert_eq!(&split.tab_ids(), panes);
}

#[test]
fn moving_a_group_to_another_profile_keeps_its_split_together() {
    let crafted = |tabs: &[Option<u8>], groups, split| {
        Op::RestoreCrafted(
            0,
            Box::new(Crafted {
                tabs: tabs.iter().map(|g| (0, *g, None, None, false)).collect(),
                groups,
                folders: 0,
                splits: vec![(false, split)],
                active: None,
                wild: false,
            }),
            false,
        )
    };
    let window = || Op::OpenWindow(0, false);
    let in_child_and_parent = [
        Op::CloseWindow(0),
        window(),
        Op::FocusWindow(0),
        Op::SwitchProfile(0, 0),
        Op::CreateProfile,
        crafted(
            &[None, Some(1), Some(0), Some(1)],
            vec![(None, false, false), (Some(0), false, false)],
            vec![(5, None), (2, None)],
        ),
        Op::MoveGroupToProfile(12, 49, false),
    ];
    let in_pinned_groups = [
        window(),
        Op::AddToGroup(0, 0),
        window(),
        window(),
        window(),
        Op::CreateProfile,
        crafted(
            &[Some(0), Some(7), Some(3), Some(1)],
            vec![
                (None, true, false),
                (Some(0), true, false),
                (None, false, false),
            ],
            vec![(0, Some(2)), (1, None)],
        ),
        Op::MoveGroupToProfile(30, 151, false),
    ];
    let after_dropping_a_pane_into_the_group = [
        Op::CreateProfile,
        Op::CloseWindow(0),
        window(),
        Op::SplitPane(0, 0),
        Op::CreateProfile,
        Op::NewTab(0, false, None, false),
        Op::Split(vec![79, 66], false),
        Op::GroupTabs(vec![9], false),
        Op::NewNestedGroup(0),
        Op::DropTabsInProfile(vec![105], 3, Some(72), Lane::List(Some(91))),
        Op::MoveGroupToProfile(104, 73, false),
    ];
    for ops in [
        &in_child_and_parent[..],
        &in_pinned_groups,
        &after_dropping_a_pane_into_the_group,
    ] {
        replay(ops);
        let (last, earlier) = ops.split_last().unwrap();
        let mut w = World::new();
        w.open();
        for op in earlier {
            if let Some(action) = action(&w.state, op) {
                let _ = w.try_act(action);
            }
        }
        let last = action(&w.state, last).expect("the group can move");
        let Action::MoveGroupToProfile { group, .. } = &last else {
            panic!("{last:?} doesn't move a group");
        };
        let members = &w.state.groups[group].tab_ids;
        let is_whole = |panes: &Vec<TabId>| panes.iter().all(|pane| members.contains(pane));
        let splits = w.state.splits.values().map(|split| split.tab_ids());
        let splits: Vec<_> = splits.filter(is_whole).collect();
        assert!(!splits.is_empty(), "the group holds a split");
        w.act(last);
        for panes in splits {
            let split = w.state.split_of(panes[0].as_str());
            assert_eq!(split.map(|split| split.tab_ids()), Some(panes));
        }
    }
}

#[test]
fn splitting_beside_a_sleeping_pin_open_elsewhere_keeps_the_page_it_was_on() {
    use Op::*;
    replay(&[
        NewTab(48, true, None, false),
        PinTabs(vec![158, 47], 1),
        NewTab(0, false, None, true),
        Commit(178, false),
        Clear(0),
        NewTab(7, false, None, false),
        DropTabsInProfile(vec![24], 0, None, Lane::List(None)),
        NewTab(0, false, None, false),
        TearOff(vec![186]),
        ForgetTabs(vec![47]),
        PinnedUrl(23, true),
        FocusWindow(0),
        OpenWindow(0, false),
        SplitBeside(87, 0),
    ]);
}

#[test]
fn a_page_loading_in_one_window_keeps_the_page_its_pin_waits_for_in_another() {
    use Op::*;
    replay(&[
        Pin(0, 1),
        Navigate(0),
        Close(vec![0], false),
        SplitPane(0, 0),
        NewTab(0, false, None, false),
        RemovePane(0),
        Duplicate(0),
        Reopen(None),
        TearOff(vec![131]),
        DropPinnedRows(vec![38], None),
        SplitBeside(179, 0),
        PinnedUrl(221, true),
        NewTab(0, false, None, false),
        NewTab(0, false, None, false),
        ReplaceSplitPane(0, 49, 138),
        NewTab(0, false, None, false),
        ReplaceSplitPane(0, 0, 102),
        SplitPane(0, 0),
        Duplicate(0),
        Close(vec![33], false),
        NewTab(0, false, None, false),
        Pin(6, 1),
        Reopen(None),
        Commit(13, false),
    ]);
}

#[test]
fn forgetting_a_tab_after_duplicating_a_pinned_automatic_group_keeps_pins_on_top() {
    use Op::*;
    replay(&[
        Settings(5),
        Close(vec![0], true),
        OpenWindow(0, false),
        NewTab(0, false, Some(0), true),
        OpenWindow(1, false),
        MoveGroup(0, None, true, None),
        DuplicateGroup(0),
        ForgetTabs(vec![5]),
    ]);
}

#[test]
fn a_moved_top_app_merged_with_its_blank_mirror_keeps_its_page_as_home() {
    use Op::*;
    for asleep in [false, true] {
        let mut ops = vec![
            OpenWindow(0, false),
            Pin(151, 1),
            Move(121, 188, 1),
            Commit(187, false),
        ];
        if asleep {
            ops.extend([Activate(0), Sleep(1)]);
        }
        ops.extend([Pin(0, 2), Group(vec![16, 189])]);
        let mut w = World::new();
        w.open();
        for op in &ops {
            if let Some(action) = action(&w.state, op) {
                w.act(action);
            }
        }
        let tiles: Vec<_> = w
            .state
            .tabs
            .values()
            .filter(|t| t.pin.is_some())
            .map(|t| (t.url.as_str(), t.pinned_url.as_deref()))
            .collect();
        assert_eq!(
            tiles,
            [("https://commit2.com/", Some("https://commit2.com/"))],
            "asleep: {asleep}"
        );
        restores_each_window_unchanged(&ops).unwrap();
    }
}

#[test]
fn the_lost_page_check_accepts_a_page_its_pin_leads_back_to() {
    use Op::*;
    let ops = [
        NewTab(0, false, None, false),
        OpenWindow(0, true),
        SplitPane(19, 0),
        Duplicate(10),
        OpenWindow(1, false),
        NewTab(1, false, None, false),
        NewTab(77, true, None, false),
        SplitPane(3, 1),
        SplitBeside(47, 0),
        CloseElsewhere(vec![17, 136], false),
        ReplaceSplitPane(71, 2, 3),
        PinTabs(vec![174], 1),
        RemoveEmptySplitPane(47),
        RemovePane(187),
        NewTab(15, false, None, false),
        NewTab(42, false, None, false),
        PinnedUrl(34, true),
        Peek(7),
        NewTab(17, false, None, false),
        DropIntoSplit(66, 186, 0),
        SplitBeside(123, 0),
        DropPinnedRows(vec![199, 181], None),
        Reopen(Some(8)),
        RemovePane(158),
    ];
    let mut w = World::new();
    w.open();
    for op in &ops {
        if let Some(action) = action(&w.state, op) {
            let _ = w.try_act(action);
        }
    }
    let before = w.state.clone();
    let forget = action(&before, &ForgetTabs(vec![85])).expect("a tab to forget");
    w.act(forget.clone());
    let lost = lost_for_good(&before, &forget, &w.state, w.now);
    assert!(lost.is_empty(), "{lost:?}");
    let page = "https://home1.com/";
    let pane = before
        .tabs
        .values()
        .find(|t| t.url == page)
        .expect("a pane");
    assert_eq!(w.state.tabs[&pane.id].url, page, "the pane stays open");

    let led_to = |home: &str| {
        let mut after = w.state.clone();
        let tab = Arc::make_mut(&mut after.tabs).get_mut(&pane.id).unwrap();
        let tab = Arc::make_mut(tab);
        tab.url = "https://away.com/".into();
        tab.pinned_url = Some(home.into());
        lost_for_good(&before, &forget, &after, w.now)
    };
    assert!(led_to(page).is_empty(), "its pin leads back there");
    assert_eq!(led_to("https://other.com/"), std::slice::from_ref(&pane.id));
}

#[test]
fn moving_a_block_that_names_a_tab_twice_lists_it_once() {
    use Op::*;
    replay(&[
        NewTab(0, false, None, false),
        NewTab(0, false, None, false),
        MoveTabs(0, vec![1, 1], None),
        MoveTabs(0, vec![2, 0, 2], Some(1)),
    ]);
}

#[test]
fn unpinning_a_mirrored_tab_keeps_a_split_in_another_window_together() {
    use Op::*;
    replay(&[
        Activate(0),
        NewTab(0, false, None, false),
        Duplicate(0),
        Pin(3, 2),
        NewTab(0, false, None, false),
        NewTab(0, false, None, false),
        Duplicate(0),
        SplitPane(0, 0),
        OpenWindow(1, false),
        NewTab(2, false, None, false),
        OpenWindow(0, false),
        Split(vec![99, 192, 35], false),
        Move(2, 11, 104),
        Pin(251, 1),
        SplitPane(53, 0),
        Split(vec![15, 196, 70], false),
        Close(vec![18], false),
        OpenWindow(1, false),
        Swap(0, 0),
        RemovePane(6),
        NewTab(11, false, None, false),
        NewTab(19, false, None, false),
        NewTab(19, false, None, false),
        Peek(82),
        Clear(70),
        Pin(111, 0),
    ]);
}

#[test]
fn unpinning_a_mirrored_tab_hands_a_hidden_profile_its_next_tab() {
    use Op::*;
    replay(&[
        CreateProfile,
        OpenWindow(0, true),
        NewTab(103, false, None, false),
        Close(vec![3], false),
        NewTab(0, false, None, false),
        Pin(236, 1),
        Activate(4),
        Activate(89),
        SwitchProfile(8, 5),
        Pin(30, 0),
    ]);
}

#[test]
fn a_crafted_tile_naming_a_mirrored_grouped_pin_keeps_the_pinned_group_whole() {
    use Op::*;
    let crafted = |tabs: Vec<CraftedTab>, active: Option<u8>| {
        Box::new(Crafted {
            tabs,
            groups: Vec::new(),
            folders: 0,
            splits: Vec::new(),
            active,
            wild: false,
        })
    };
    let plain = (0, None, None, None, false);
    let tile = (1, None, None, None, false);
    let mut w = World::new();
    w.open();
    for op in [
        Navigate(0),
        Pin(0, 2),
        NewTab(0, false, None, false),
        SplitPane(0, 0),
        NewTab(0, false, None, false),
        Duplicate(0),
        RestoreCrafted(
            0,
            crafted(vec![plain, tile, tile, plain, plain], None),
            false,
        ),
        SplitPane(0, 0),
        Group(vec![33]),
        SplitPane(0, 0),
        FocusWindow(0),
        SplitPane(0, 0),
        OpenWindow(0, false),
        FocusWindow(0),
        FocusWindow(0),
    ] {
        if let Some(action) = action(&w.state, &op) {
            let _ = w.try_act(action);
        }
    }
    let last = RestoreCrafted(
        91,
        crafted(
            vec![plain, plain, plain, (1, None, None, Some(2), false)],
            Some(3),
        ),
        false,
    );
    let target = match action(&w.state, &last) {
        Some(Action::RestoreLayout { window, .. }) => window,
        other => panic!("the last restore names a window: {other:?}"),
    };
    let named = w.state.windows[&target]
        .tab_ids
        .get(2)
        .cloned()
        .expect("the window's third tab");
    let grouped_pin =
        w.state.group_of(named.as_str()).is_some() && w.state.in_pinned_container(named.as_str());
    let made = w
        .act(action(&w.state, &last).expect("the restore"))
        .layout
        .expect("restored");
    check_invariants(&w.state);
    let tile = &made.tabs[3];
    assert!(
        w.state.group_of(tile.as_str()).is_none(),
        "the tile sits outside any group"
    );
    assert!(grouped_pin, "the setup names a pin inside a pinned group");
    assert_ne!(
        *tile, named,
        "a grouped pin isn't pulled out to stand in for a tile"
    );
    assert!(
        w.state.group_of(named.as_str()).is_some(),
        "the grouped pin stays in its mirrored group"
    );
}

#[test]
fn with_tabs_shared_a_duplicated_folder_torn_off_and_moved_keeps_each_tab_in_one_folder_chain() {
    use Op::*;
    replay(&[
        Settings(4),
        NewTab(0, false, None, false),
        Group(vec![35]),
        Group(vec![1]),
        DuplicateGroup(0),
        NewTab(0, true, Some(32), false),
        TearOff(vec![181]),
        MoveGroup(127, None, false, None),
    ]);
}

#[test]
fn deleting_a_profile_two_windows_show_through_one_mirrored_tile_moves_both_off_it() {
    let mut w = World::new();
    let first = w.open();
    let tile = w.open_tab(&first, "a.example");
    w.act(Action::SetPin {
        tab: tile.clone(),
        pin: Some(TabPin::TILE),
    });
    w.open_tab(&first, "b.example");
    let second = w.open();
    w.open_tab(&second, "c.example");
    w.act(Action::ActivateTab { tab: tile });
    let mirror = w.state.windows[&second]
        .tab_ids
        .iter()
        .find(|t| w.state.in_pinned_container(t.as_str()))
        .cloned()
        .expect("the tile's mirror in the second window");
    w.act(Action::ActivateTab { tab: mirror });
    w.act(Action::CreateProfile {
        name: "P1".into(),
        color: None,
        icon: None,
    });
    let profile = w
        .state
        .profile_order
        .iter()
        .find(|p| p.as_str() != "default")
        .cloned()
        .expect("the new profile");
    for window in [&first, &second] {
        w.act(Action::SwitchProfile {
            window: window.clone(),
            profile: profile.clone(),
        });
    }
    w.act(Action::DeleteProfile {
        profile: profile.clone(),
    });
    check_invariants(&w.state);
    for window in [&first, &second] {
        assert_ne!(w.state.windows[window].profile_id, profile);
    }
}

#[test]
fn known_sharing_losses_stay_fixed() {
    let share = Op::Settings(4);
    let window = || Op::OpenWindow(0, false);
    let page = |w| Op::NewTab(w, true, None, false);
    let sequences = [
        vec![
            Op::Navigate(0),
            Op::Activate(0),
            Op::Pin(0, 1),
            Op::PinnedUrl(0, true),
            window(),
            Op::Pin(44, 0),
            Op::NewTab(0, false, None, false),
            Op::NewTab(0, false, None, false),
            Op::Navigate(23),
            Op::FocusWindow(0),
            Op::FocusWindow(0),
            Op::Settings(242),
        ],
        vec![
            Op::Navigate(0),
            Op::Pin(0, 1),
            Op::Commit(0, false),
            window(),
            window(),
            Op::Pin(24, 0),
            window(),
            share.clone(),
        ],
        vec![
            page(0),
            Op::Pin(125, 1),
            Op::Commit(11, false),
            Op::Close(vec![104], false),
            window(),
            Op::PinnedUrl(17, true),
            share.clone(),
            Op::Pin(80, 0),
        ],
        vec![
            Op::Navigate(0),
            share.clone(),
            window(),
            Op::Activate(20),
            Op::Pin(108, 1),
            Op::PinnedUrl(70, true),
            Op::Commit(60, false),
            page(1),
            Op::Pin(116, 0),
        ],
        vec![
            window(),
            Op::Pin(85, 1),
            window(),
            page(0),
            page(0),
            Op::Navigate(37),
            Op::PinnedUrl(1, true),
            Op::Navigate(21),
            Op::Activate(0),
            Op::Activate(106),
            window(),
            share.clone(),
            Op::Pin(206, 0),
            Op::Commit(8, false),
        ],
        vec![
            Op::Pin(0, 1),
            window(),
            Op::Pin(32, 0),
            Op::Navigate(47),
            Op::Commit(87, false),
            share.clone(),
            window(),
            Op::Close(vec![0], false),
        ],
        vec![
            Op::Navigate(0),
            Op::Pin(0, 1),
            window(),
            page(44),
            window(),
            Op::Close(vec![23], false),
            window(),
            Op::Move(71, 144, 0),
            Op::Pin(82, 0),
            Op::Pin(114, 1),
            Op::Navigate(190),
            Op::PinnedUrl(116, true),
            Op::Commit(206, false),
            share,
            Op::Pin(211, 1),
        ],
    ];
    let losing: Vec<_> = sequences
        .iter()
        .enumerate()
        .filter_map(|(n, ops)| Some((n, keeps_the_state_consistent(ops).err()?)))
        .collect();
    assert!(losing.is_empty(), "{losing:#?}");
}

#[test]
fn a_page_that_can_still_be_reached_is_not_reported_as_lost() {
    type Forget = fn(&mut BrowserState);
    let window = || Op::OpenWindow(0, false);
    let page = |w, background| Op::NewTab(w, true, None, background);
    let empty_list: Forget = |s| Arc::make_mut(&mut s.closed).tabs.clear();
    let cases: [(&str, &str, Forget, Vec<Op>); 4] = [
        (
            "moving a pin onto a copy that is at its pinned address",
            "tab-test-2",
            |s| {
                for tab in Arc::make_mut(&mut s.tabs).values_mut() {
                    Arc::make_mut(tab).pinned_url = Some("https://moved.example/".into());
                }
            },
            vec![
                Op::Activate(0),
                Op::Pin(0, 1),
                Op::Navigate(0),
                Op::Commit(0, false),
                Op::Close(vec![0], false),
                window(),
                Op::Commit(27, false),
                Op::Close(vec![106], false),
                Op::Move(29, 182, 0),
            ],
        ),
        (
            "closing a window after the page was listed by the pin's other copy",
            "tab-test-c",
            empty_list,
            vec![
                Op::OpenWindow(2, false),
                Op::Close(vec![31], false),
                Op::NewTab(1, false, None, false),
                page(0, false),
                Op::DropPinnedRows(vec![189], None),
                Op::MoveGroupToProfile(0, 0, false),
                Op::Group(vec![92, 21, 16]),
                Op::ArrangeTabs(0, vec![29, 69]),
                Op::NewNestedGroup(0),
                Op::ClosePeek(0),
                Op::TearOff(vec![250]),
                Op::Close(vec![204], false),
                Op::SplitPane(32, 0),
                Op::GroupTabs(vec![173, 91], false),
                Op::PinnedUrl(113, true),
                Op::CloseWindow(84),
            ],
        ),
        (
            "closing a tab after the page was listed by the pin's other copy",
            "tab-test-9",
            empty_list,
            vec![
                Op::Pin(0, 1),
                window(),
                Op::Commit(42, false),
                page(62, true),
                window(),
                Op::PinnedUrl(215, true),
                Op::Activate(38),
                Op::Navigate(92),
                Op::Close(vec![6], false),
                Op::Close(vec![255], true),
                Op::Close(vec![126], true),
            ],
        ),
        (
            "a shared tab that went on to its next page in one window",
            "tab-test-2",
            |s| {
                let tabs = Arc::make_mut(&mut s.tabs);
                let tab = tabs.get_mut(&TabId::new("tab-test-2")).unwrap();
                Arc::make_mut(tab).url = "https://elsewhere.example/".into();
            },
            vec![
                Op::Navigate(2),
                window(),
                Op::Navigate(115),
                Op::Settings(4),
                Op::Activate(146),
                Op::Activate(13),
                Op::Sleep(200),
                Op::Commit(26, false),
                Op::Pin(125, 1),
            ],
        ),
    ];
    for (name, page, forget, ops) in cases {
        let checked = keeps_the_state_consistent(&ops);
        assert!(checked.is_ok(), "{name}: {checked:?}");
        let mut w = World::new();
        w.open();
        let (last, earlier) = ops.split_last().unwrap();
        for op in earlier {
            if let Some(action) = action(&w.state, op) {
                let _ = w.try_act(action);
            }
        }
        let before = w.state.clone();
        let last = action(&before, last).unwrap();
        w.act(last.clone());
        forget(&mut w.state);
        let lost = lost_for_good(&before, &last, &w.state, w.now);
        assert_eq!(
            lost,
            [TabId::new(page)],
            "{name}: a page that is gone is lost"
        );
    }
}

#[test]
fn turning_sharing_off_leaves_no_key_shared_by_blank_tabs_or_split_panes() {
    use Lane::*;
    use Op::*;
    for ops in [
        vec![
            OpenWindow(0, false),
            SplitPane(0, 0),
            OpenWindow(2, false),
            Close(vec![142], false),
            SplitPane(62, 0),
            NewTab(225, false, None, false),
            Settings(81),
            RemovePane(0),
            OpenWindow(0, false),
            DropPinnedRows(vec![20], None),
            NewTab(14, false, None, false),
            DropIntoSplit(8, 151, 1),
            DropTabsInProfile(vec![99], 0, None, Row),
            Cycle(188, false),
            RestoreLayout(32, 89, false),
            PinTabs(vec![18], 0),
            FocusWindow(0),
            OpenWindow(0, false),
            FocusWindow(0),
            Settings(186),
        ],
        vec![
            NewTab(0, true, None, false),
            CleanUp(vec![92]),
            SplitPane(0, 0),
            DropPinnedRows(vec![0], None),
            OpenWindow(0, false),
            ReplaceSplitPane(0, 0, 0),
            Reopen(None),
            Settings(214),
            DropPinnedRows(vec![0], None),
            MoveGroupToWindow(0, 0),
            DropIntoSplit(0, 157, 0),
            CleanUp(vec![19]),
            Settings(67),
        ],
        vec![
            Pin(0, 1),
            CloseWindow(0),
            OpenWindow(0, false),
            TileFolder(vec![47], 158, None),
            Close(vec![71], false),
            Duplicate(0),
            NewTab(0, false, None, false),
            RestoreCrafted(
                0,
                Box::new(Crafted {
                    tabs: vec![
                        (0, None, None, None, false),
                        (0, None, None, None, false),
                        (2, None, None, None, false),
                        (1, None, None, Some(0), false),
                        (0, None, None, None, false),
                    ],
                    groups: vec![],
                    folders: 0,
                    splits: vec![],
                    active: None,
                    wild: false,
                }),
                false,
            ),
            Group(vec![74, 52]),
            TearOff(vec![0]),
            Settings(242),
            Ungroup(0),
            Settings(88),
        ],
        vec![
            NewTab(0, false, None, false),
            NewTab(0, false, None, false),
            GroupTabs(vec![21], false),
            Settings(81),
            RemovePane(0),
            PinTabs(vec![28], 0),
            SplitBeside(79, 0),
            ClosePeek(0),
            FocusWindow(0),
            TearOff(vec![10]),
            RestoreCrafted(
                0,
                Box::new(Crafted {
                    tabs: vec![],
                    groups: vec![],
                    folders: 0,
                    splits: vec![],
                    active: None,
                    wild: false,
                }),
                false,
            ),
            Peek(0),
            PinGroup(0, true),
            FocusWindow(0),
            FocusWindow(0),
            PinGroup(0, false),
            Undo(0),
            Settings(88),
        ],
    ] {
        let checked = keeps_the_state_consistent(&ops);
        assert!(checked.is_ok(), "{ops:?}: {checked:?}");
    }
}

#[test]
fn a_reopened_folder_joins_its_copy_in_a_window_that_still_has_it() {
    let ops = [
        Op::Settings(4),
        Op::Group(vec![0]),
        Op::OpenWindow(1, false),
        Op::Commit(62, false),
        Op::Duplicate(162),
        Op::Close(vec![198, 91], true),
        Op::Reopen(None),
        Op::TearOff(vec![0]),
        Op::Close(vec![30, 43, 61], false),
        Op::NewNestedGroup(187),
        Op::DropPinnedRows(vec![90], None),
        Op::Reopen(None),
        Op::Reopen(None),
    ];
    let checked = keeps_the_state_consistent(&ops);
    assert!(checked.is_ok(), "{checked:?}");
}

#[test]
fn moves_into_little_ardia_and_an_undone_clear_leave_no_key_shared() {
    use Lane::*;
    use Op::*;
    for ops in [
        vec![
            OpenWindow(0, false),
            DropPinnedRows(vec![126], None),
            OpenWindow(2, false),
            Move(152, 17, 0),
            Move(142, 43, 0),
        ],
        vec![
            Pin(0, 1),
            Navigate(0),
            OpenWindow(0, false),
            OpenWindow(2, false),
            Move(116, 17, 0),
            PinnedUrl(30, true),
        ],
        vec![
            GroupTabs(vec![0], true),
            OpenWindow(0, false),
            OpenWindow(2, false),
            OpenWindow(0, false),
            MoveGroupToWindow(39, 42),
            MoveGroupToWindow(78, 43),
        ],
        vec![
            Navigate(0),
            DropTabsInProfile(vec![0], 0, None, Row),
            OpenWindow(0, false),
            OpenWindow(2, false),
            NewTab(1, false, None, false),
            NewTab(13, false, None, false),
            MoveBehind(236, 80, None),
            Clear(228),
        ],
        vec![
            Activate(0),
            CreateProfile,
            Settings(0),
            SplitPane(0, 0),
            RemoveEmptySplitPane(0),
            Pin(0, 1),
            TearOff(vec![0]),
            MoveTabsToProfile(vec![2], 187, None, false),
            Close(vec![74], false),
            DropTabsInProfile(vec![130], 134, None, List(None)),
            Clear(1),
        ],
    ] {
        let checked = keeps_the_state_consistent(&ops);
        assert!(checked.is_ok(), "{ops:?}: {checked:?}");
    }
}

#[test]
fn ending_a_split_loses_no_page_its_shared_tab_shows_elsewhere() {
    use Lane::*;
    use Op::*;
    for ops in [
        vec![
            FocusWindow(0),
            SplitBeside(0, 0),
            Settings(242),
            MoveGroupToProfile(0, 0, false),
            Group(vec![0]),
            DuplicateGroup(0),
            OpenWindow(1, false),
            NewTab(0, false, None, false),
            NewTab(35, true, None, false),
            RemovePane(0),
            RestoreCrafted(
                48,
                Box::new(Crafted {
                    tabs: vec![(0, None, None, None, false), (1, None, None, None, false)],
                    groups: vec![],
                    folders: 0,
                    splits: vec![],
                    active: Some(1),
                    wild: false,
                }),
                true,
            ),
            CloseElsewhere(vec![5, 4], false),
            Move(0, 0, 0),
            Commit(136, false),
            OpenWindow(1, false),
            TearOff(vec![212]),
            SplitPane(220, 0),
            RestoreClosed(0, None),
            OpenWindow(0, false),
            PinTabs(vec![15], 0),
            Unsplit(0),
        ],
        vec![
            RestoreCrafted(
                0,
                Box::new(Crafted {
                    tabs: vec![
                        (1, None, None, None, false),
                        (0, Some(0), None, None, false),
                        (0, Some(0), None, None, false),
                        (1, None, None, None, false),
                    ],
                    groups: vec![(None, false, false)],
                    folders: 0,
                    splits: vec![],
                    active: None,
                    wild: false,
                }),
                true,
            ),
            Settings(130),
            PinGroup(0, false),
            NewTab(0, false, None, false),
            ClearRecentlyClosed(None),
            Close(vec![199], false),
            ForgetTabs(vec![35]),
            DeleteGroup(0),
            Commit(0, false),
            OpenWindow(1, false),
            TearOff(vec![8]),
            SplitPane(29, 0),
            OpenWindow(0, false),
            SplitLinkTab(215, 172),
            MoveBehind(172, 8, None),
            SplitPane(0, 0),
            DropPinnedRows(vec![135, 29], None),
        ],
        vec![
            SplitPane(0, 1),
            NewTab(0, false, None, false),
            Peek(0),
            SplitPane(0, 0),
            Close(vec![4], false),
            RestoreLayout(0, 0, true),
            NewTab(0, false, None, false),
            Group(vec![88]),
            PinGroup(0, true),
            PutTabInPane(0, 67, 31),
            DropIntoSplit(11, 142, 1),
            NewNestedGroup(0),
            PutTabInPane(0, 159, 23),
            TearOff(vec![0]),
            Settings(123),
            PinTabs(vec![125], 0),
            Commit(1, false),
            Undo(0),
            RemovePane(0),
            Unsplit(0),
        ],
        vec![
            SplitPane(0, 0),
            Settings(11),
            Rearrange(Box::new(GroupTabs(vec![0], true))),
            OpenWindow(1, false),
            NewNestedGroup(0),
            TearOff(vec![32]),
            SplitPane(8, 0),
            Close(vec![139], false),
            OpenWindow(1, false),
            CloseWindow(69),
            LeaveGroups(43),
            ForgetTabs(vec![122]),
            OpenWindow(1, false),
            Commit(117, false),
            Close(vec![29], false),
        ],
        vec![
            Navigate(0),
            Undo(0),
            DropTabsInProfile(vec![0], 0, None, Tile),
            Close(vec![0], false),
            Clear(0),
            NewTab(32, true, None, true),
            Commit(198, false),
            NewTab(254, true, Some(15), false),
            SplitPane(0, 0),
            CloseDuplicates(0),
            Pin(2, 2),
            Settings(4),
            RestoreLayout(0, 0, true),
            AddToGroup(0, 0),
            RemovePane(199),
            TearOff(vec![19]),
            Activate(126),
            Close(vec![188], false),
            ClearRecentlyClosed(None),
            OpenWindow(0, true),
            Clear(3),
            SplitPane(39, 0),
            NewTab(0, true, None, false),
            Pin(3, 0),
            OpenWindow(1, false),
            MoveGroupToProfile(0, 0, false),
            NewTab(0, false, None, false),
            NewTab(0, false, None, false),
            Close(vec![27], false),
        ],
    ] {
        let checked = keeps_the_state_consistent(&ops);
        assert!(checked.is_ok(), "{ops:?}: {checked:?}");
    }
}

#[test]
fn closing_last_split_of_pinned_and_pinned_folder_tab_keeps_both_pages() {
    let ops = vec![
        Op::GroupTabs(vec![97], true),
        Op::Commit(202, false),
        Op::NewTab(75, true, None, true),
        Op::Commit(174, true),
        Op::DropIntoSplit(92, 217, 1),
        Op::Pin(1, 2),
        Op::Close(vec![228, 131], true),
    ];
    keeps_the_state_consistent(&ops).unwrap();
}

#[test]
fn an_undone_clear_after_reopening_a_cleaned_copy_leaves_no_key_shared() {
    use Lane::*;
    use Op::*;
    let ops = vec![
        Pin(0, 1),
        NewTab(6, true, None, false),
        Close(vec![133, 30], true),
        OpenWindow(2, false),
        OpenWindow(0, true),
        Reopen(None),
        CreateProfile,
        PinTabs(vec![4], 0),
        NewTab(81, false, None, false),
        CloseWindow(121),
        Reopen(None),
        MoveTabsToProfile(vec![129], 187, None, false),
        Move(213, 121, 0),
        NewTab(8, true, None, false),
        RestoreLayout(100, 113, false),
        Move(192, 142, 18),
        Close(vec![132, 27], false),
        CleanUp(vec![129]),
        MoveTabs(216, vec![0, 4], None),
        FocusWindow(6),
        Close(vec![136, 31, 17], true),
        NewTab(216, true, Some(151), false),
        PinTabs(vec![162], 1),
        DropTabsInProfile(vec![3, 20, 81], 215, None, Row),
        NewTab(85, false, None, false),
        RestoreClosed(0, None),
        CleanUp(vec![55, 104]),
        Clear(12),
        RestoreClosed(162, None),
        MoveTabs(0, vec![0], None),
        ArrangeTabs(0, vec![151, 72]),
        Undo(110),
    ];
    let checked = keeps_the_state_consistent(&ops);
    assert!(checked.is_ok(), "{checked:?}");
}

#[test]
fn ungrouping_keeps_a_sleeping_pin_after_closing_duplicates() {
    use Op::*;
    replay(&[
        Settings(74),
        TidyPins(0),
        AddToGroup(0, 0),
        Navigate(0),
        Activate(0),
        GroupTabs(vec![0], true),
        Close(vec![0], false),
        Reopen(None),
        Commit(114, false),
        DropIntoSplit(76, 45, 0),
        OpenWindow(0, true),
        CloseElsewhere(vec![0], false),
        AddToGroup(0, 2),
        NewTab(0, false, None, false),
        Close(vec![218], false),
        Reopen(None),
        CloseDuplicates(0),
        Ungroup(0),
    ]);
}

#[test]
fn moving_a_shared_tab_behind_keeps_the_destination_page() {
    use Op::*;
    replay(&[
        NewTab(0, true, None, false),
        Close(vec![0], false),
        NewNestedGroup(0),
        Settings(130),
        ClosePeek(0),
        NewTab(0, false, None, true),
        OpenWindow(0, true),
        Clear(11),
        ClosePeek(0),
        DropIntoSplit(92, 64, 0),
        Activate(0),
        PinTabs(vec![0], 0),
        Reopen(None),
        OpenWindow(0, true),
        MoveBehind(105, 160, None),
    ]);
}

#[test]
fn replay_background_move_19488() {
    use Op::*;
    replay(&[
        PinTabs(vec![0], 1),
        NewTab(0, false, None, false),
        Group(vec![29]),
        PinGroup(0, false),
        SplitPane(0, 0),
        Close(vec![44], false),
        Settings(53),
        RestoreClosed(0, None),
        Duplicate(20),
        OpenWindow(0, false),
        PinTabs(vec![14, 189], 1),
        CloseWindow(1),
        Peek(52),
        Undo(0),
        Reopen(None),
        Reopen(None),
        NewTab(0, false, None, false),
        RestoreLayout(0, 0, true),
        Reopen(None),
        Close(vec![18], false),
        OpenWindow(0, true),
        RestoreLayout(14, 43, true),
        MoveBehind(67, 20, None),
    ]);
}

#[test]
fn background_move_keeps_the_selected_shared_page() {
    use Lane::*;
    use Op::*;
    let ops = [
        DropTabsInProfile(vec![0], 0, None, Row),
        AddToGroup(0, 0),
        SplitBeside(0, 0),
        Settings(221),
        Activate(0),
        RemovePane(0),
        Activate(0),
        SplitPane(0, 0),
        SplitPane(0, 0),
        Navigate(28),
        NewTab(0, true, None, false),
        Close(vec![35], false),
        CloseElsewhere(vec![7, 3], false),
        NewTab(0, true, None, false),
        OpenWindow(0, false),
        SplitPane(55, 0),
        Pin(9, 0),
        Activate(26),
        MoveBehind(63, 1, None),
    ];
    let checked = keeps_the_state_consistent(&ops);
    assert!(checked.is_ok(), "{checked:?}");
}
