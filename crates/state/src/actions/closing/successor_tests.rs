use super::*;
use crate::settings::NewTabOpens;

fn list_successor(
    state: &BrowserState,
    window: &BrowserWindow,
    closed: &TabId,
    gone: &HashSet<TabId>,
) -> Option<TabId> {
    let order: Vec<&Tab> = window
        .tab_ids
        .iter()
        .filter_map(|id| state.tabs.get(id).map(Arc::as_ref))
        .filter(|t| t.profile_id == window.profile_id)
        .collect();
    let position = |id: &TabId| order.iter().position(|t| &t.id == id).unwrap_or(0);
    let pivot = position(closed);
    let mut above = Vec::new();
    let mut below = Vec::new();
    for tab in &order {
        if gone.contains(&tab.id) || state.hidden_empty_card(tab) {
            continue;
        }
        match position(&tab.id).cmp(&pivot) {
            std::cmp::Ordering::Less => above.push(*tab),
            std::cmp::Ordering::Greater => below.push(*tab),
            std::cmp::Ordering::Equal => {}
        }
    }
    below.extend(above.into_iter().rev());
    let mut candidates = below;
    let awake = |t: &&Tab| {
        matches!(
            t.page.kind,
            PageKind::Loaded | PageKind::Adopted | PageKind::Idle
        )
    };
    let open = |t: &&Tab| t.page.kind != PageKind::Asleep || t.live.discarded;
    if candidates.iter().any(awake) {
        candidates.retain(awake);
    } else if candidates.iter().any(open) {
        candidates.retain(open);
    }
    candidates
        .iter()
        .filter(|t| !t.unseen)
        .max_by_key(|t| t.last_active_at)
        .or_else(|| candidates.first())
        .map(|t| t.id.clone())
}

fn check_orders(tx: &Tx<'_>, window: &mut BrowserWindow, ids: &[TabId; 3]) {
    let mut gone = HashSet::new();
    let mut closed = ids[0].clone();
    loop {
        assert!(gone.insert(closed.clone()));
        let expected = list_successor(tx.s, window, &closed, &gone);
        let actual = tx.successor(window, &window.profile_id, &closed, &gone);
        assert_eq!(
            actual, expected,
            "order={:?}, closed={closed}, gone={gone:?}, tabs={:?}",
            window.tab_ids, tx.s.tabs
        );
        let Some(next) = actual else { break };
        closed = next;
    }
    if window.tab_ids.len() < 4 {
        for id in ids {
            window.tab_ids.push(id.clone());
            check_orders(tx, window, ids);
            window.tab_ids.pop();
        }
    }
}

fn variants(window: &BrowserWindow, id: &TabId) -> Vec<Arc<Tab>> {
    let mut variants = Vec::new();
    let mut tab = Tab::new(
        id.clone(),
        window.id.clone(),
        window.profile_id.clone(),
        "https://example.test/",
        0,
    );
    for (kind, discarded) in [
        (PageKind::Loaded, false),
        (PageKind::Adopted, false),
        (PageKind::Idle, false),
        (
            PageKind::Frozen {
                holder: "holder".into(),
            },
            false,
        ),
        (PageKind::Asleep, true),
        (PageKind::Asleep, false),
    ] {
        tab.page.kind = kind;
        tab.live.discarded = discarded;
        for unseen in [false, true] {
            tab.unseen = unseen;
            for time in [-1, 1] {
                tab.last_active_at = time;
                variants.push(Arc::new(tab.clone()));
            }
        }
    }
    variants
}

#[test]
fn previously_active_matches_list_for_bounded_close_sequences() {
    let mut state = BrowserState::default();
    Arc::make_mut(&mut state.settings).new_tab_opens = NewTabOpens::CommandBar;
    let mut window = BrowserWindow::new("window".into(), WindowKind::Main, "profile".into(), 0);
    let ids = ["closed", "a", "b"].map(TabId::from);
    let tabs = Arc::make_mut(&mut state.tabs);
    for (id, profile, url) in [
        ("closed", "profile", "https://closed.test/"),
        ("empty", "profile", ""),
        ("other", "other", "https://other.test/"),
    ] {
        let tab = Tab::new(id.into(), window.id.clone(), profile.into(), url, 2);
        tabs.insert(tab.id.clone(), Arc::new(tab));
    }
    let generator = IdGen::new(0);
    let tx = Tx::new(&mut state, 0, &generator);
    let right = variants(&window, &ids[2]);
    for mut a in variants(&window, &ids[1]) {
        Arc::make_mut(&mut a).pin = Some(TabPin::TILE);
        Arc::make_mut(&mut tx.s.tabs).insert(ids[1].clone(), a);
        for b in &right {
            Arc::make_mut(&mut tx.s.tabs).insert(ids[2].clone(), Arc::clone(b));
            check_orders(&tx, &mut window, &ids);
            window.tab_ids = ["missing", "other", "empty", "a", "closed", "b"]
                .map(TabId::from)
                .to_vec();
            window
                .tab_ids
                .extend(std::iter::repeat_n(ids[1].clone(), FEW_CANDIDATES));
            check_orders(&tx, &mut window, &ids);
            window.tab_ids.clear();
        }
    }
}
