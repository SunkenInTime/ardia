use super::*;
use crate::actions::placement::REORDERS;

fn open(s: &mut BrowserState, ids: &IdGen) -> WindowId {
    s.apply(
        Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        },
        1,
        ids,
    )
    .unwrap()
    .window
    .unwrap()
}

fn grouped(count: usize, ids: &IdGen) -> (BrowserState, WindowId, WindowId, GroupId) {
    let mut s = BrowserState::default();
    let source = open(&mut s, ids);
    let target = open(&mut s, ids);
    let mut tx = Tx::new(&mut s, 2, ids);
    tx.order_held = true;
    let tabs: Vec<_> = (0..count)
        .map(|i| {
            tx.new_tab(
                &source,
                NewTab {
                    url: Some(format!("https://example.org/{i}")),
                    index: Some(usize::MAX),
                    background: true,
                    ..NewTab::default()
                },
            )
            .unwrap()
        })
        .collect();
    tx.order_held = false;
    let group = tx.create_group(&tabs, "moving").unwrap();
    tx.activate(&tabs[0]);
    (s, source, target, group)
}

#[test]
fn bulk_actions_bound_window_ordering_independently_of_tab_count() {
    for count in [16, 256] {
        let ids = IdGen::with_launch("scale");
        let (s, source, target, group) = grouped(count, &ids);
        let tabs = &s.groups[&group].tab_ids;
        let mut closed = s.clone();
        closed
            .apply(
                Action::CloseGroup {
                    group: group.clone(),
                },
                3,
                &ids,
            )
            .unwrap();
        let mut shared = s.clone();
        shared
            .apply(
                Action::UpdateSettings {
                    patch: SettingsPatch::new().set("shareTabsAcrossWindows", true),
                    from_sync: false,
                },
                3,
                &ids,
            )
            .unwrap();
        let mut costs = Vec::new();
        for (name, state, action) in [
            (
                "move",
                &s,
                Action::MoveTabs {
                    tabs: tabs.clone(),
                    window: target.clone(),
                    before: s.windows[&target].tab_ids.first().cloned(),
                },
            ),
            (
                "tear off",
                &s,
                Action::TearOffTabs {
                    tabs: tabs.clone(),
                    frame: None,
                },
            ),
            (
                "group",
                &s,
                Action::MoveGroupToWindow {
                    group: group.clone(),
                    window: target.clone(),
                },
            ),
            (
                "shared",
                &shared,
                Action::MoveGroupToWindow {
                    group: group.clone(),
                    window: target.clone(),
                },
            ),
            (
                "duplicate",
                &s,
                Action::DuplicateGroup {
                    group: group.clone(),
                },
            ),
            (
                "reopen",
                &closed,
                Action::ReopenClosed {
                    window: Some(source),
                },
            ),
        ] {
            REORDERS.set(0);
            let (next, out) = state.reduce(action, 4, &ids).unwrap();
            costs.push((name, REORDERS.get()));
            let landed = &next.groups[out.group.as_ref().unwrap_or(&group)];
            assert_eq!(landed.tab_ids.len(), count, "{name}");
            for (i, id) in landed.tab_ids.iter().enumerate() {
                assert_eq!(
                    next.tabs[id].url,
                    format!("https://example.org/{i}"),
                    "{name}"
                );
                assert_eq!(next.tabs[id].window_id, landed.window_id);
            }
        }
        assert!(
            costs.iter().all(|(_, calls)| *calls <= 8),
            "{count} tabs: {costs:?}"
        );
    }
}

#[test]
fn every_subset_and_direction_keeps_the_anchor_and_background_selection() {
    let ids = IdGen::with_launch("subset");
    let (mut s, source, target, group) = grouped(4, &ids);
    let members = s.groups[&group].tab_ids.clone();
    Arc::make_mut(&mut s.groups).clear();
    let anchor = s.windows[&target].active_tab().unwrap().clone();
    for mask in 1..16 {
        for reverse in [false, true] {
            let mut moving: Vec<_> = members
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, id)| id.clone())
                .collect();
            if reverse {
                moving.reverse();
            }
            let mut requested = moving.clone();
            requested.push(moving[0].clone());
            let (next, _) = s
                .reduce(
                    Action::MoveTabsBehind {
                        tabs: requested,
                        window: target.clone(),
                        before: Some(anchor.clone()),
                    },
                    3,
                    &ids,
                )
                .unwrap();
            let left: Vec<_> = s.windows[&source]
                .tab_ids
                .iter()
                .filter(|id| !moving.contains(id))
                .cloned()
                .collect();
            assert_eq!(next.windows[&source].tab_ids, left);
            assert!(left.contains(next.windows[&source].active_tab().unwrap()));
            assert_eq!(next.windows[&target].active_tab(), Some(&anchor));
            moving.push(anchor.clone());
            assert_eq!(next.windows[&target].tab_ids, moving);
        }
    }
}

#[test]
fn moving_interleaved_groups_places_each_block_at_its_first_member() {
    let ids = IdGen::with_launch("blocks");
    let (mut s, source, target, group) = grouped(256, &ids);
    let members = s.groups[&group].tab_ids.clone();
    let mut tx = Tx::new(&mut s, 2, &ids);
    tx.set_groups(groups::Groups::new());
    let mut roots = Vec::new();
    let (blocks, remainder) = members.as_chunks::<8>();
    assert!(remainder.is_empty());
    for block in blocks {
        let root = tx.create_group(block, "root").unwrap();
        let child = tx.create_group(&block[1..4], "child").unwrap();
        roots.push((root, child));
    }
    let batch = (0..8)
        .rev()
        .flat_map(|i| blocks.iter().rev().map(move |block| block[i].clone()))
        .collect();
    let expected: Vec<_> = blocks.iter().rev().flatten().cloned().collect();
    let anchor = s.windows[&target].active_tab().cloned();
    REORDERS.set(0);
    let (next, _) = s
        .reduce(
            Action::MoveTabs {
                tabs: batch,
                window: target.clone(),
                before: anchor,
            },
            3,
            &ids,
        )
        .unwrap();
    assert!(REORDERS.get() <= 2);
    assert_eq!(&next.windows[&target].tab_ids[..members.len()], expected);
    assert_eq!(next.windows[&source].tab_ids.len(), 1);
    for (root, child) in roots {
        assert_eq!(next.groups[&root].window_id, target);
        assert_eq!(next.groups[&child].parent_id.as_ref(), Some(&root));
    }
}
