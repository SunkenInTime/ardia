use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Weak};

use gpui::{Bounds, Pixels, Point};
use state::settings::Settings;
use state::{ProfileId, TabId};
use theme::layout::sidebar;

use super::list_motion::{self, PlaceShot};
use super::{PageSnapKey, paint_log};
use crate::chrome_slots::SlotId;
use crate::window::forget::owns;

const KEPT_AT_REST: usize = 3;

const SLIDE_CAPTURE_MARGIN: f32 = 16_384.0;

pub(super) fn slide_capture_mask(page: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds {
        origin: page.origin
            - gpui::point(
                crate::scale::px(SLIDE_CAPTURE_MARGIN),
                crate::scale::px(SLIDE_CAPTURE_MARGIN),
            ),
        size: gpui::size(
            page.size.width + crate::scale::px(SLIDE_CAPTURE_MARGIN * 2.0),
            page.size.height + crate::scale::px(SLIDE_CAPTURE_MARGIN * 2.0),
        ),
    }
}

#[derive(Clone, Debug)]
pub(super) struct RestMark {
    look: u64,
    settings: Weak<Settings>,
}

impl PartialEq for RestMark {
    fn eq(&self, other: &Self) -> bool {
        self.look == other.look && self.settings.ptr_eq(&other.settings)
    }
}

impl Eq for RestMark {}

impl RestMark {
    pub(super) fn now(settings: &Arc<Settings>, favicons: u64, selection: &[TabId]) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        crate::i18n::active().hash(&mut hasher);
        crate::chrome_slots::revision(SlotId::SidebarTabRow).hash(&mut hasher);
        crate::chrome_slots::revision(SlotId::SidebarGroupRow).hash(&mut hasher);
        let metrics = sidebar::row_metrics();
        for metric in [
            metrics.row_height,
            metrics.row_gap,
            metrics.pinned_height,
            metrics.pinned_gap,
            metrics.pinned_to_list,
        ] {
            metric.to_bits().hash(&mut hasher);
        }
        favicons.hash(&mut hasher);
        selection.hash(&mut hasher);
        Self {
            look: hasher.finish(),
            settings: Arc::downgrade(settings),
        }
    }
}

pub(super) struct CachedPageSnapshot {
    pub(super) key: super::SnapshotKey<PageSnapKey, crate::host::PipTabs>,
    pub(super) snapshot: Rc<gpui::SceneSnapshot>,
    pub(super) scroll_bounds: Bounds<Pixels>,
    pub(super) scroll_child_bounds: Rc<Vec<Bounds<Pixels>>>,
    pub(super) debug_bounds: Rc<Vec<(String, Bounds<Pixels>)>>,
    pub(super) painted_log: Rc<Vec<paint_log::Painted>>,
    pub(super) origin: Point<Pixels>,
}

struct Stamped<T> {
    profile: ProfileId,
    stamp: u64,
    places: Rc<Vec<PlaceShot>>,
    hovered: bool,
    entry: T,
}

#[derive(Default)]
struct Staged {
    places: Vec<PlaceShot>,
    hovered: bool,
}

crate::window::forget::window_state! {
    static PAGE_SNAPSHOTS: HashMap<String, Stamped<CachedPageSnapshot>>;
    static STAGED: HashMap<String, Staged>;
}

thread_local! {
    static STAMP: Cell<u64> = const { Cell::new(0) };
}

fn next_stamp() -> u64 {
    STAMP.with(|stamp| {
        stamp.set(stamp.get().wrapping_add(1));
        stamp.get()
    })
}

pub(super) fn stage(slot: &str, places: Vec<PlaceShot>, hovered: bool) {
    STAGED.with_borrow_mut(|staged| staged.insert(slot.to_owned(), Staged { places, hovered }));
}

pub(super) fn keep(slot: String, profile: ProfileId, entry: CachedPageSnapshot) {
    let staged = STAGED.with_borrow_mut(|staged| staged.remove(&slot));
    PAGE_SNAPSHOTS
        .with_borrow_mut(|map| insert(map, slot, profile, staged.unwrap_or_default(), entry));
}

pub(super) fn replay_places(slot: &str, moved: Point<Pixels>) {
    let window = slot.split(':').next().unwrap_or("");
    let moved = gpui::point(f32::from(moved.x), f32::from(moved.y));
    let places =
        PAGE_SNAPSHOTS.with_borrow(|map| map.get(slot).map(|kept| Rc::clone(&kept.places)));
    if let Some(places) = places {
        list_motion::replay_places(window, &places, moved);
    }
}

pub(super) fn cached<R>(
    slot: &str,
    read: impl FnOnce(&CachedPageSnapshot) -> Option<R>,
) -> Option<R> {
    PAGE_SNAPSHOTS.with_borrow(|map| map.get(slot).and_then(|kept| read(&kept.entry)))
}

pub(super) fn drop_slot(slot: &str) {
    STAGED.with_borrow_mut(|staged| staged.remove(slot));
    PAGE_SNAPSHOTS.with_borrow_mut(|map| map.remove(slot));
}

pub(super) fn rest(window: &str, current: &ProfileId, order: &[ProfileId]) {
    PAGE_SNAPSHOTS.with_borrow_mut(|map| keep_at_rest(map, window, current, order));
}

pub(crate) fn trim_inactive(active_profiles: &std::collections::HashSet<ProfileId>) -> usize {
    PAGE_SNAPSHOTS.with_borrow_mut(|map| {
        let before = map.len();
        map.retain(|_, kept| active_profiles.contains(&kept.profile));
        before.saturating_sub(map.len())
    })
}

fn insert<T>(
    map: &mut HashMap<String, Stamped<T>>,
    slot: String,
    profile: ProfileId,
    staged: Staged,
    entry: T,
) {
    map.insert(
        slot,
        Stamped {
            profile,
            stamp: next_stamp(),
            places: Rc::new(staged.places),
            hovered: staged.hovered,
            entry,
        },
    );
}

fn keep_at_rest<T>(
    map: &mut HashMap<String, Stamped<T>>,
    window: &str,
    current: &ProfileId,
    order: &[ProfileId],
) {
    let mut count = 0;
    map.retain(|slot, kept| {
        if !owns(slot, window) {
            return true;
        }
        let keep = !kept.hovered && order.contains(&kept.profile);
        count += usize::from(keep);
        keep
    });
    if count <= KEPT_AT_REST {
        return;
    }

    let nearby = super::near_pages::neighbour_pages(order, current);
    let mut candidates: smallvec::SmallVec<[(bool, u64); 4]> = map
        .iter()
        .filter(|(slot, _)| owns(slot, window))
        .map(|(_, kept)| (nearby.contains(&kept.profile), kept.stamp))
        .collect();
    candidates.sort_unstable_by(|a, b| b.cmp(a));
    candidates.truncate(KEPT_AT_REST);
    map.retain(|slot, kept| {
        !owns(slot, window) || candidates.iter().any(|&(_, stamp)| stamp == kept.stamp)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::live_folders::rows::{self, Folder, FolderData};

    fn page(map: &mut HashMap<String, Stamped<()>>, window: &str, profile: &str) {
        insert(
            map,
            format!("{window}:{profile}"),
            ProfileId::new(profile),
            Staged::default(),
            (),
        );
    }

    fn order(names: &[&str]) -> Vec<ProfileId> {
        names.iter().map(|name| ProfileId::new(*name)).collect()
    }

    fn kept(map: &HashMap<String, Stamped<()>>) -> Vec<String> {
        let mut slots: Vec<String> = map.keys().cloned().collect();
        slots.sort();
        slots
    }

    #[gpui::test]
    fn a_sliding_page_waits_for_its_icon_then_stays_warm_at_rest(cx: &mut gpui::TestAppContext) {
        use crate::primitives::site_icons::SiteIcon;
        use crate::tests::support::{Browser, MacGlass, SteppedClock, row_selector, swipe_event};
        use gpui::{PlatformInput, ScrollPhase};

        let _clock = SteppedClock::start();
        let browser = Browser::open(cx);
        let mut visual = browser.visual(cx);
        visual.composite_mac_glass(true);
        browser.create_profile(cx, "Work", None);
        let work = browser.state().profile_order[1].clone();
        browser.act(
            cx,
            state::Action::NewTab {
                window: browser.window.clone(),
                tab: state::NewTab {
                    profile: Some(work.clone()),
                    background: true,
                    url: Some("https://app.slack.com/".into()),
                    ..Default::default()
                },
            },
        );
        browser.settle_rows(cx);
        let window = browser.window.as_str();
        let tab = browser.state().view_tabs(window, Some(&work))[0].id.clone();
        let slot = format!("{window}:{work}");
        let icon = gpui::ImageSource::Image(SiteIcon::Slack.image(false));
        let sidebar = browser.drawn(cx, "sidebar");
        let at = sidebar.center();
        let dx = -f32::from(sidebar.size.width) * 0.8;
        visual.simulate_mouse_move(at, None, gpui::Modifiers::none());
        visual.simulate_event(swipe_event(at, 0.0, ScrollPhase::Began));
        visual.update(|window, cx| {
            icon.remove_asset(cx);
            let before = window.pending_asset_loads();
            window.dispatch_event(
                PlatformInput::Scroll(swipe_event(at, dx, ScrollPhase::Changed)),
                cx,
            );
            window.refresh();
            window.draw(cx);
            assert!(window.pending_asset_loads() > before && icon.is_asset_cached(cx));
            assert!(
                cached(&slot, |_| Some(())).is_none(),
                "the first layout is missing its icon"
            );
        });
        cx.run_until_parked();
        browser.redraw(cx);
        let row = browser.drawn(cx, row_selector(&tab));
        visual.update(|window, _| {
            let row = row.scale(window.scale_factor());
            assert!(
                window
                    .rendered_scene()
                    .flatten_groups()
                    .polychrome_sprites
                    .iter()
                    .any(|sprite| row.contains(&sprite.bounds.center())),
                "the decoded site icon is visible on the incoming page"
            );
        });
        let warm = cached(&slot, |entry| Some(Rc::clone(&entry.snapshot))).expect("settled page");
        visual.simulate_event(swipe_event(at, 0.0, ScrollPhase::Cancelled));
        browser.settle_rows(cx);
        assert_eq!(
            cached(&slot, |entry| Some(Rc::ptr_eq(&entry.snapshot, &warm))),
            Some(true)
        );
    }

    type Recording = Rc<gpui::SceneSnapshot>;

    struct LivePage {
        browser: crate::tests::support::Browser,
        folder: Folder,
        data: FolderData,
        slot: String,
        _clock: crate::tests::support::SteppedClock,
    }

    impl LivePage {
        fn open(cx: &mut gpui::TestAppContext) -> Self {
            use crate::tests::support::{Browser, MacGlass, SteppedClock};

            let clock = SteppedClock::start();
            let browser = Browser::open(cx);
            browser.visual(cx).composite_mac_glass(true);
            let mut folder = rows::fixtures::folder(rows::FolderKind::PullRequests);
            folder.after = Some(None);
            folder.profile_id = browser.profile();
            let page = LivePage {
                slot: format!("{}:{}", browser.window, browser.profile()),
                browser,
                folder,
                data: FolderData {
                    items: vec![
                        rows::fixtures::pr("1", rows::Section::Authored, None),
                        rows::fixtures::pr("2", rows::Section::Authored, None),
                    ],
                    status: status(rows::FetchState::Idle),
                    ..FolderData::default()
                },
                _clock: clock,
            };
            page.show(cx);
            page.browser.create_profile(cx, "Work", None);
            page.browser.settle_rows(cx);
            page
        }

        fn show(&self, cx: &mut gpui::TestAppContext) {
            self.browser
                .host
                .set_live_folder(self.folder.clone(), self.data.clone());
            cx.run_until_parked();
            self.browser.redraw(cx);
        }

        fn swipe(
            &self,
            cx: &mut gpui::TestAppContext,
            at: Point<Pixels>,
            dx: f32,
            phase: gpui::ScrollPhase,
        ) {
            self.browser
                .visual(cx)
                .simulate_event(crate::tests::support::swipe_event(at, dx, phase));
            cx.run_until_parked();
        }

        fn hold(&self, cx: &mut gpui::TestAppContext, at: Point<Pixels>) {
            self.browser
                .visual(cx)
                .simulate_mouse_move(at, None, gpui::Modifiers::none());
            cx.run_until_parked();
            self.swipe(cx, at, 0.0, gpui::ScrollPhase::Began);
            let width = f32::from(self.browser.drawn(cx, "sidebar").size.width);
            self.swipe(cx, at, -width * 0.32, gpui::ScrollPhase::Changed);
            self.browser.redraw(cx);
        }

        fn recording(&self) -> Option<Recording> {
            cached(&self.slot, |entry| Some(Rc::clone(&entry.snapshot)))
        }

        fn frame(&self, cx: &mut gpui::TestAppContext) {
            crate::sidebar::motion_clock::advance(std::time::Duration::from_millis(16));
            self.browser.redraw(cx);
        }

        fn settled(&self, cx: &mut gpui::TestAppContext) -> Recording {
            for _ in 0..60 {
                if let Some(recording) = self.recording() {
                    return recording;
                }
                self.frame(cx);
            }
            panic!("the page with a live folder was never recorded");
        }
    }

    fn status(state: rows::FetchState) -> Option<rows::Status> {
        Some(rows::Status {
            state,
            last_fetch: Some(0),
            error: None,
        })
    }

    #[gpui::test]
    fn a_page_with_a_still_live_folder_slides_from_one_recording(cx: &mut gpui::TestAppContext) {
        let page = LivePage::open(cx);
        let at = page.browser.drawn(cx, "sidebar").center();
        page.hold(cx, at);
        let warm = page.settled(cx);
        let mut left = page.browser.drawn(cx, "live-item-row").left();
        for _ in 0..4 {
            page.swipe(cx, at, -5.0, gpui::ScrollPhase::Changed);
            page.frame(cx);
            assert!(Rc::ptr_eq(&page.settled(cx), &warm));
            let moved = page.browser.drawn(cx, "live-item-row").left();
            assert!(moved < left, "the row slides with its page");
            left = moved;
        }
    }

    #[gpui::test]
    fn every_live_folder_change_drops_the_recorded_page(cx: &mut gpui::TestAppContext) {
        let mut page = LivePage::open(cx);
        let at = page.browser.drawn(cx, "sidebar").center();
        page.hold(cx, at);
        let mut before = page.settled(cx);
        let changes: [fn(&mut Folder, &mut FolderData); 6] = [
            |_, data| data.items[0].title = "Renamed".into(),
            |_, data| {
                data.items.pop();
            },
            |_, data| {
                data.unread.insert("1".into());
            },
            |folder, _| folder.name = "Mine".into(),
            |folder, _| folder.collapsed = true,
            |folder, _| folder.collapsed = false,
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let folded = page.folder.collapsed;
            change(&mut page.folder, &mut page.data);
            page.show(cx);
            if folded == page.folder.collapsed {
                let shown = page.recording();
                assert!(shown.is_none_or(|shown| !Rc::ptr_eq(&shown, &before)));
            } else {
                assert!(
                    page.recording().is_none(),
                    "change {index} is still folding"
                );
            }
            let after = page.settled(cx);
            assert!(
                !Rc::ptr_eq(&after, &before),
                "change {index} shows old pixels"
            );
            before = after;
        }
    }

    #[gpui::test]
    fn a_live_folder_that_plays_is_drawn_live_until_it_rests(cx: &mut gpui::TestAppContext) {
        let mut page = LivePage::open(cx);
        let at = page.browser.drawn(cx, "sidebar").center();
        page.hold(cx, at);
        page.settled(cx);
        let plays: [fn(&mut FolderData); 2] = [
            |data| data.status = status(rows::FetchState::Updating),
            |data| {
                data.completing.insert("1".into(), rows::Completion::Merged);
            },
        ];
        let still = page.data.clone();
        for play in plays {
            play(&mut page.data);
            page.show(cx);
            for _ in 0..4 {
                assert!(page.recording().is_none());
                page.frame(cx);
            }
            page.data = still.clone();
            page.show(cx);
            page.settled(cx);
        }
    }

    #[gpui::test]
    fn a_recording_with_a_hovered_live_folder_is_not_kept_for_the_next_swipe(
        cx: &mut gpui::TestAppContext,
    ) {
        let page = LivePage::open(cx);
        let at = page.browser.drawn(cx, "live-folder-header").center();
        page.hold(cx, at);
        page.settled(cx);
        page.swipe(cx, at, 0.0, gpui::ScrollPhase::Cancelled);
        page.browser.settle_rows(cx);
        assert!(page.recording().is_none());
    }

    #[gpui::test]
    fn hovering_a_live_folder_at_rest_drops_its_page_recorded_without_the_hover(
        cx: &mut gpui::TestAppContext,
    ) {
        let page = LivePage::open(cx);
        let sidebar = page.browser.drawn(cx, "sidebar");
        let at = gpui::point(sidebar.center().x, sidebar.bottom() - gpui::px(120.0));
        page.hold(cx, at);
        let clean = page.settled(cx);
        page.swipe(cx, at, 0.0, gpui::ScrollPhase::Cancelled);
        page.browser.settle_rows(cx);
        assert!(
            page.recording()
                .is_some_and(|kept| Rc::ptr_eq(&kept, &clean))
        );
        let header = page.browser.drawn(cx, "live-folder-header").center();
        page.browser
            .visual(cx)
            .simulate_mouse_move(header, None, gpui::Modifiers::none());
        cx.run_until_parked();
        page.frame(cx);
        assert!(page.recording().is_none());
    }

    #[test]
    fn a_hovered_page_is_dropped_at_rest_in_its_own_window_only() {
        let mut map = HashMap::new();
        for window in ["w", "w1"] {
            let staged = Staged {
                hovered: true,
                ..Staged::default()
            };
            let profile = ProfileId::new("a");
            insert(&mut map, format!("{window}:a"), profile, staged, ());
        }
        page(&mut map, "w", "b");
        keep_at_rest(&mut map, "w", &ProfileId::new("b"), &order(&["a", "b"]));
        assert_eq!(kept(&map), ["w1:a", "w:b"]);
    }

    #[gpui::test]
    fn the_sliding_rows_stay_cached_beside_live_per_profile_media(cx: &mut gpui::TestAppContext) {
        swipe_with_media(cx, false);
    }

    #[gpui::test]
    fn the_sliding_rows_stay_cached_beside_the_shared_player(cx: &mut gpui::TestAppContext) {
        swipe_with_media(cx, true);
    }

    fn swipe_with_media(cx: &mut gpui::TestAppContext, shared: bool) {
        use crate::media::mini_player::now_ms;
        use crate::media::session::NowPlaying;
        use crate::tests::support::{Browser, MacGlass, SteppedClock, swipe_event};
        use gpui::ScrollPhase;

        let _clock = SteppedClock::start();
        let browser = Browser::open(cx);
        let mut visual = browser.visual(cx);
        visual.composite_mac_glass(true);
        browser.patch(
            cx,
            state::settings::SettingsPatch::new()
                .set("playingNowAcrossProfiles", shared)
                .set("showTopAppBadges", true),
        );
        let first = browser.active();
        let slot = format!("{}:{}", browser.window, browser.profile());
        let music = browser.new_tab(cx, "https://music.example.com/play");
        let song = NowPlaying::sanitized(&serde_json::json!({
            "title": "Song",
            "playbackState": "playing",
            "actions": ["pause"],
            "controllable": true
        }))
        .expect("a report");
        browser
            .host
            .set_now_playing(&music, Some(song.clone()), now_ms());
        let pip = if shared {
            let video = browser.new_tab(cx, "https://video.example.com/watch");
            browser.set_pin(cx, &video, Some(state::model::TabPin::TILE));
            video
        } else {
            music.clone()
        };
        browser.activate_tab(cx, &first);
        browser.create_profile(cx, "Work", None);
        browser.settle_rows(cx);
        let resting = browser.drawn(cx, "sidebar-player");
        let sidebar = browser.drawn(cx, "sidebar");
        let at = sidebar.center();
        visual.simulate_mouse_move(at, None, gpui::Modifiers::none());
        visual.simulate_event(swipe_event(at, 0.0, ScrollPhase::Began));
        visual.simulate_event(swipe_event(
            at,
            -f32::from(sidebar.size.width) * 0.32,
            ScrollPhase::Changed,
        ));
        cx.run_until_parked();
        browser.redraw(cx);
        browser.redraw(cx);
        let expected_height = cached(&slot, |entry| {
            assert!(!entry.key.content.docked);
            Some(entry.key.content.player_height)
        })
        .expect("undocked player");
        super::super::DOCKED.with_borrow_mut(|slots| slots.insert(slot.clone(), true));
        visual.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
        let rows = cached(&slot, |entry| {
            assert!(!entry.key.content.docked);
            assert_eq!(entry.key.content.player_height, expected_height);
            (entry.key.content.player_height != 0).then(|| Rc::clone(&entry.snapshot))
        })
        .expect("cached rows beside live media");
        browser.host.set_now_playing(&music, Some(song), now_ms());
        visual.simulate_event(swipe_event(at, -5.0, ScrollPhase::Changed));
        browser.redraw(cx);
        let moving = browser.drawn(cx, "sidebar-player");
        assert!((f32::from(moving.top() - resting.top())).abs() < 0.5);
        assert_eq!(
            f32::from(moving.left() - resting.left()).abs() < 0.5,
            shared
        );
        assert_eq!(
            cached(&slot, |entry| Some(Rc::ptr_eq(&entry.snapshot, &rows))),
            Some(true)
        );
        let badge =
            std::time::Duration::from_millis(crate::sidebar::tab_badge_motion::BADGE_MS + 1);
        browser.host.set_media_pip_open(&pip, true);
        browser.redraw(cx);
        assert!(cached(&slot, |_| Some(())).is_none());
        crate::sidebar::motion_clock::advance(badge);
        browser.redraw(cx);
        let settled = cached(&slot, |entry| Some(Rc::clone(&entry.snapshot)))
            .expect("settled PiP badge should allow row reuse");
        assert!(!Rc::ptr_eq(&settled, &rows));
        let built = crate::sidebar::tab_row::rows_built();
        visual.simulate_event(swipe_event(at, -5.0, ScrollPhase::Changed));
        browser.redraw(cx);
        assert_eq!(crate::sidebar::tab_row::rows_built(), built);
        assert_eq!(
            cached(&slot, |entry| Some(Rc::ptr_eq(&entry.snapshot, &settled))),
            Some(true)
        );
        browser.host.set_media_pip_open(&first, true);
        browser.host.set_media_pip_open(&pip, false);
        browser.redraw(cx);
        assert!(cached(&slot, |_| Some(())).is_none());
        crate::sidebar::motion_clock::advance(badge);
        browser.redraw(cx);
        let moved = cached(&slot, |entry| Some(Rc::clone(&entry.snapshot)))
            .expect("the badge moved to a different tab");
        assert!(!Rc::ptr_eq(&moved, &settled));
        browser.host.set_media_pip_open(&first, false);
        browser.redraw(cx);
        crate::sidebar::motion_clock::advance(badge);
        browser.redraw(cx);
        let resumed = cached(&slot, |entry| Some(Rc::clone(&entry.snapshot)))
            .expect("rows recached after PiP closes");
        assert!(!Rc::ptr_eq(&resumed, &rows));
        browser.host.set_now_playing(&music, None, now_ms());
        browser.redraw(cx);
        assert!(browser.bounds(cx, "sidebar-player").is_none());
        assert_ne!(
            cached(&slot, |entry| Some(Rc::ptr_eq(&entry.snapshot, &resumed))),
            Some(true)
        );
    }

    #[test]
    fn a_settled_pair_stays_warm_at_rest_for_the_next_swipe() {
        let mut map = HashMap::new();
        page(&mut map, "w", "a");
        page(&mut map, "w", "b");
        keep_at_rest(
            &mut map,
            "w",
            &ProfileId::new("b"),
            &order(&["a", "b", "c"]),
        );
        assert_eq!(kept(&map), ["w:a", "w:b"]);
    }

    #[test]
    fn rest_keeps_the_current_page_and_both_neighbours_even_if_older() {
        let mut map = HashMap::new();
        page(&mut map, "w", "c");
        page(&mut map, "w", "a");
        page(&mut map, "w", "b");
        page(&mut map, "w", "d");
        keep_at_rest(
            &mut map,
            "w",
            &ProfileId::new("b"),
            &order(&["a", "b", "c", "d"]),
        );
        assert_eq!(kept(&map), ["w:a", "w:b", "w:c"]);
    }

    #[test]
    fn reversing_a_swipe_keeps_the_page_just_left() {
        let mut map = HashMap::new();
        let profiles = order(&["a", "b", "c", "d", "e"]);
        for name in ["a", "b", "c", "d", "c", "b", "a"] {
            if !map.contains_key(&format!("w:{name}")) {
                page(&mut map, "w", name);
            }
            keep_at_rest(&mut map, "w", &ProfileId::new(name), &profiles);
        }
        assert!(map.contains_key("w:b"));
    }

    #[test]
    fn every_five_profile_cache_protects_eligible_neighbours_within_budget() {
        let profiles = order(&["a", "b", "c", "d", "e"]);
        for (index, current) in profiles.iter().enumerate() {
            for present in 0u8..32 {
                for hovered in 0u8..32 {
                    let mut map = HashMap::new();
                    for (i, profile) in profiles.iter().enumerate() {
                        if present & (1 << i) != 0 {
                            page(&mut map, "w", profile.as_str());
                            map.get_mut(&format!("w:{profile}")).unwrap().hovered =
                                hovered & (1 << i) != 0;
                        }
                    }
                    page(&mut map, "w", "gone");
                    page(&mut map, "w1", "other");
                    keep_at_rest(&mut map, "w", current, &profiles);
                    assert!(map.contains_key("w1:other"));
                    assert!(!map.contains_key("w:gone"));
                    let eligible = present & !hovered;
                    assert_eq!(map.len() - 1, (eligible.count_ones() as usize).min(3));
                    for (i, profile) in profiles.iter().enumerate() {
                        let retained = map.contains_key(&format!("w:{profile}"));
                        if eligible & (1 << i) == 0 {
                            assert!(!retained);
                        } else if i.abs_diff(index) <= 1 {
                            assert!(retained);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rest_without_a_current_page_keeps_the_three_newest() {
        let mut map = HashMap::new();
        page(&mut map, "w", "e");
        page(&mut map, "w", "a");
        page(&mut map, "w", "c");
        page(&mut map, "w", "d");
        keep_at_rest(
            &mut map,
            "w",
            &ProfileId::new("b"),
            &order(&["a", "b", "c", "d", "e"]),
        );
        assert_eq!(kept(&map), ["w:a", "w:c", "w:d"]);
    }

    #[test]
    fn removed_profiles_are_dropped_at_rest() {
        let mut map = HashMap::new();
        page(&mut map, "w", "gone");
        page(&mut map, "w", "b");
        keep_at_rest(&mut map, "w", &ProfileId::new("b"), &order(&["a", "b"]));
        assert_eq!(kept(&map), ["w:b"]);
    }

    #[test]
    fn rest_in_one_window_leaves_other_windows_alone() {
        let mut map = HashMap::new();
        page(&mut map, "w", "a");
        page(&mut map, "w1", "a");
        page(&mut map, "w1", "b");
        page(&mut map, "w1", "c");
        keep_at_rest(&mut map, "w", &ProfileId::new("a"), &order(&["a"]));
        assert_eq!(kept(&map), ["w1:a", "w1:b", "w1:c", "w:a"]);
    }

    #[test]
    fn a_rest_mark_changes_with_settings_or_favicons_and_holds_across_frames() {
        let settings = Arc::new(Settings::default());
        let first = RestMark::now(&settings, 0, &[]);
        assert_eq!(first, RestMark::now(&settings, 0, &[]));
        let replaced = Arc::new((*settings).clone());
        assert_ne!(first, RestMark::now(&replaced, 0, &[]));
        assert_ne!(first, RestMark::now(&settings, 1, &[]));
    }

    #[test]
    fn a_rest_mark_changes_when_the_tab_selection_does() {
        let settings = Arc::new(Settings::default());
        let one = [TabId::new("tab-1")];
        let both = [TabId::new("tab-1"), TabId::new("tab-2")];
        let selected = RestMark::now(&settings, 0, &one);
        assert_eq!(selected, RestMark::now(&settings, 0, &one));
        assert_ne!(selected, RestMark::now(&settings, 0, &[]));
        assert_ne!(selected, RestMark::now(&settings, 0, &both));
        assert_ne!(
            selected,
            RestMark::now(&settings, 0, &[TabId::new("tab-2")])
        );
    }
}
