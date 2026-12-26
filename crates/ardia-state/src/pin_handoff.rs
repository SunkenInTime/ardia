use std::collections::HashMap;
use std::time::Duration;

use crate::ids::{ProfileId, TabId, WindowId};
use crate::pin_share::{holder_of, holder_of_page};
use crate::state::BrowserState;
use crate::tabs::Tab;

pub const CAPTURE_DEADLINE: Duration = Duration::from_millis(250);
pub const PAINT_DEADLINE: Duration = Duration::from_millis(120);
pub const SECOND_LOOK: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq)]
pub struct HandoffRequest {
    pub token: u64,
    pub family: String,
    pub copy: TabId,
    pub target: WindowId,
    pub source: WindowId,
    pub holder: TabId,
    pub on_screen: bool,
    before: std::sync::Arc<crate::windows::BrowserWindow>,
}

impl HandoffRequest {
    fn selection_matches(&self, s: &BrowserState) -> bool {
        let Some(window) = s.windows.get(&self.target) else {
            return false;
        };
        let before = &self.before;
        before.chrome.popover == window.chrome.popover
            && before.chrome.command_bar == window.chrome.command_bar
            && before.profile_id == window.profile_id
            && (before.active_tab_ids == window.active_tab_ids
                || (self.returned(s)
                    && before.active_tab() == Some(&self.copy)
                    && window.active_tab() == Some(&self.holder)))
    }

    fn returned(&self, s: &BrowserState) -> bool {
        !s.windows.contains_key(&self.source)
            && !s.tabs.contains_key(&self.copy)
            && s.tabs
                .get(&self.holder)
                .is_some_and(|t| t.window_id == self.target && t.page.has_page())
    }
}

#[derive(Clone, Debug)]
struct PendingSelection {
    request: HandoffRequest,
    revision: u64,
    moved_on: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Place {
    window: WindowId,
    profile: ProfileId,
}

impl Place {
    fn of(tab: &Tab) -> Place {
        Place {
            window: tab.window_id.clone(),
            profile: tab.profile_id.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct Frame<P> {
    picture: P,
    holder: TabId,
    place: Place,
    while_loading: bool,
    turn: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PictureRequest {
    pub copy: TabId,
    pub holder: TabId,
    pub loading: bool,
    place: Place,
    second_look: bool,
    reloaded: bool,
    stay: u64,
    turn: u64,
}

#[derive(Clone, Debug)]
pub struct PinHandoffs<P> {
    requests: u64,
    pending: HashMap<String, u64>,
    latest_in: HashMap<WindowId, PendingSelection>,
    frames: HashMap<TabId, Frame<P>>,
    asked: HashMap<TabId, PictureRequest>,
    turns: u64,
    bridges: HashMap<WindowId, (u64, TabId, P)>,
    committing: Option<TabId>,
}

impl<P> Default for PinHandoffs<P> {
    fn default() -> Self {
        PinHandoffs {
            requests: 0,
            pending: HashMap::new(),
            latest_in: HashMap::new(),
            frames: HashMap::new(),
            asked: HashMap::new(),
            turns: 0,
            bridges: HashMap::new(),
            committing: None,
        }
    }
}

pub fn family_key(s: &BrowserState, tab: &TabId) -> Option<String> {
    let t = s.tabs.get(tab)?;
    Some(format!("{}\u{1}{}", t.profile_id, t.pin_key()))
}

fn active_in(s: &BrowserState, window: &WindowId) -> Option<TabId> {
    s.windows.get(window)?.active_tab().cloned()
}

impl<P: Clone> PinHandoffs<P> {
    pub fn needs_handoff(s: &BrowserState, copy: &TabId) -> bool {
        s.tabs.get(copy).is_some_and(|t| !t.page.has_page()) && holder_of(s, copy).is_some()
    }

    pub fn is_moving(&self, s: &BrowserState, tab: &TabId) -> bool {
        family_key(s, tab).is_some_and(|family| self.pending.contains_key(&family))
    }

    pub fn pending_for(&self, window: &WindowId, s: &BrowserState) -> Option<u64> {
        let request = &self.latest_in.get(window)?.request;
        self.still_wanted(request, s).then_some(request.token)
    }

    pub fn note_selections(&mut self, revision: u64, s: &BrowserState) {
        for selection in self.latest_in.values_mut() {
            if revision > selection.revision {
                selection.moved_on |= !selection.request.selection_matches(s);
            }
        }
    }

    pub fn is_committing(&self, copy: &TabId) -> bool {
        self.committing.as_ref() == Some(copy)
    }

    pub fn committing(&mut self, copy: Option<TabId>) {
        self.committing = copy;
    }

    pub fn begin(
        &mut self,
        s: &BrowserState,
        copy: &TabId,
        revision: u64,
    ) -> Option<HandoffRequest> {
        let tab = s.tabs.get(copy)?;
        let holder = holder_of(s, copy)?;
        let family = family_key(s, copy)?;
        let before = s.windows.get(&tab.window_id)?.clone();
        self.requests += 1;
        let token = self.requests;
        self.pending.insert(family.clone(), token);
        let target = tab.window_id.clone();
        let source = holder.window_id.clone();
        let request = HandoffRequest {
            token,
            family,
            copy: copy.clone(),
            on_screen: active_in(s, &source).as_ref() == Some(&holder.id),
            holder: holder.id.clone(),
            source,
            before,
            target,
        };
        self.latest_in.insert(
            request.target.clone(),
            PendingSelection {
                request: request.clone(),
                revision,
                moved_on: false,
            },
        );
        Some(request)
    }

    pub fn still_wanted(&self, request: &HandoffRequest, s: &BrowserState) -> bool {
        self.pending.get(&request.family) == Some(&request.token)
            && self
                .latest_in
                .get(&request.target)
                .is_some_and(|next| next.request.token == request.token && !next.moved_on)
            && request.selection_matches(s)
    }

    pub fn activation_target(&self, request: &HandoffRequest, s: &BrowserState) -> Option<TabId> {
        if !self.still_wanted(request, s) {
            return None;
        }
        if request.returned(s) {
            return Some(request.holder.clone());
        }
        let tab = s.tabs.get(&request.copy)?;
        (tab.window_id == request.target && holder_of(s, &request.copy).is_some())
            .then(|| request.copy.clone())
    }

    pub fn settle(&mut self, request: &HandoffRequest) {
        if self.pending.get(&request.family) == Some(&request.token) {
            self.pending.remove(&request.family);
        }
        if self
            .latest_in
            .get(&request.target)
            .map(|entry| entry.request.token)
            == Some(request.token)
        {
            self.latest_in.remove(&request.target);
        }
    }

    pub fn keep_frame(&mut self, copy: &TabId, holder: &Tab, while_loading: bool, picture: P) {
        self.frames.insert(
            copy.clone(),
            Frame {
                picture,
                holder: holder.id.clone(),
                place: Place::of(holder),
                while_loading,
                turn: self.turns,
            },
        );
    }

    pub fn needs_no_pictures(&self, s: &BrowserState) -> bool {
        s.frozen_count == 0 && self.frames.is_empty() && self.asked.is_empty()
    }

    fn has_frame_for(&self, request: &PictureRequest) -> bool {
        self.frames
            .get(&request.copy)
            .is_some_and(|frame| !frame.while_loading || request.loading && !request.second_look)
    }

    fn picture_request(&self, s: &BrowserState, window: &WindowId) -> Option<PictureRequest> {
        let copy = s.tabs.get(&active_in(s, window)?)?;
        let holder = s.tabs.get(holder_of_page(Some(copy))?)?;
        if copy.profile_id.is_incognito()
            || !holder.page.has_page()
            || holder.live.discarded
            || self.is_moving(s, &copy.id)
        {
            return None;
        }
        let (stay, turn, second_look) = self
            .asked
            .get(&copy.id)
            .map_or((0, 0, false), |a| (a.stay, a.turn, a.second_look));
        Some(PictureRequest {
            copy: copy.id.clone(),
            holder: holder.id.clone(),
            place: Place::of(copy),
            loading: holder.live.loading,
            second_look,
            reloaded: false,
            stay,
            turn,
        })
    }

    pub fn note_update(&mut self, s: &BrowserState) {
        if self.needs_no_pictures(s) {
            return;
        }
        self.forget_stale(s);
        self.asked.retain(|copy, asked| {
            let same_stay = s.tabs.get(copy).is_some_and(|copy| {
                holder_of_page(Some(copy)) == Some(&asked.holder) && Place::of(copy) == asked.place
            });
            let loading = s.tabs.get(&asked.holder).is_some_and(|h| h.live.loading);
            asked.reloaded |= loading && !asked.loading;
            same_stay
        });
    }

    pub fn note_load_began(&mut self, holder: &TabId) {
        for asked in self.asked.values_mut().filter(|a| a.holder == *holder) {
            asked.reloaded |= !asked.loading;
        }
    }

    pub fn missing_pictures(&mut self, s: &BrowserState) -> Vec<PictureRequest> {
        self.note_update(s);
        let shown: Vec<PictureRequest> = s
            .windows
            .keys()
            .filter_map(|window| self.picture_request(s, window))
            .collect();
        self.asked
            .retain(|copy, _| shown.iter().any(|request| request.copy == *copy));
        shown
            .into_iter()
            .filter(|request| {
                !self.has_frame_for(request) && self.asked.get(&request.copy) != Some(request)
            })
            .collect()
    }

    pub fn ask_picture(&mut self, mut request: PictureRequest) -> PictureRequest {
        self.turns += 1;
        request.turn = self.turns;
        request.second_look = false;
        request.reloaded = false;
        if !self.asked.contains_key(&request.copy) {
            request.stay = self.turns;
        }
        self.asked.insert(request.copy.clone(), request.clone());
        request
    }

    pub fn look_again(
        &mut self,
        s: &BrowserState,
        first: &PictureRequest,
    ) -> Option<PictureRequest> {
        let asked = self.asked.get_mut(&first.copy)?;
        let still_loading = s.tabs.get(&first.holder)?.live.loading;
        if asked != first || first.second_look || !still_loading {
            return None;
        }
        asked.second_look = true;
        Some(asked.clone())
    }

    pub fn picture_answered(
        &mut self,
        s: &BrowserState,
        request: &PictureRequest,
        picture: P,
    ) -> bool {
        let Some(latest) = self
            .asked
            .get(&request.copy)
            .filter(|asked| asked.stay == request.stay)
        else {
            return false;
        };
        let while_loading = request.loading || latest != request;
        let still_there = s.tabs.get(&request.copy).is_some_and(|copy| {
            holder_of_page(Some(copy)) == Some(&request.holder) && Place::of(copy) == request.place
        });
        let newer_shown = self
            .frames
            .get(&request.copy)
            .is_some_and(|frame| frame.turn > request.turn);
        if !still_there || newer_shown || self.has_frame_for(request) {
            return false;
        }
        self.frames.insert(
            request.copy.clone(),
            Frame {
                picture,
                holder: request.holder.clone(),
                place: request.place.clone(),
                while_loading,
                turn: request.turn,
            },
        );
        true
    }

    pub fn page_stayed(&mut self, s: &BrowserState, request: &HandoffRequest) {
        if !self.is_moving(s, &request.copy)
            && let Some(copy) = s.tabs.get(&request.copy)
            && let Some(frame) = self.frames.get_mut(&request.copy)
        {
            frame.place = Place::of(copy);
        }
    }

    fn frame(&self, copy: &TabId) -> Option<P> {
        self.frames.get(copy).map(|frame| frame.picture.clone())
    }

    pub fn bridge(&mut self, request: &HandoffRequest, picture: P) {
        self.bridges.insert(
            request.source.clone(),
            (request.token, request.copy.clone(), picture),
        );
    }

    pub fn unbridge(&mut self, request: &HandoffRequest) -> bool {
        if self
            .bridges
            .get(&request.source)
            .is_some_and(|(token, _, _)| *token == request.token)
        {
            self.bridges.remove(&request.source);
            return true;
        }
        false
    }

    pub fn bridged(&self, window: &WindowId) -> bool {
        self.bridges.contains_key(window)
    }

    pub fn picture_in(&self, s: &BrowserState, window: &WindowId) -> Option<P> {
        let active = active_in(s, window);
        let frozen = active
            .as_ref()
            .filter(|t| holder_of_page(s.tabs.get(*t).map(|t| &**t)).is_some());
        match frozen {
            Some(tab) => self
                .frame(tab)
                .or_else(|| self.bridges.get(window).map(|(_, _, p)| p.clone())),
            None => self
                .bridges
                .get(window)
                .map(|(_, copy, p)| self.frame(copy).unwrap_or_else(|| p.clone())),
        }
    }

    pub fn picture_of(&self, s: &BrowserState, tab: &TabId) -> Option<P> {
        holder_of_page(s.tabs.get(tab).map(|t| &**t))?;
        self.frame(tab)
    }

    pub fn forget_stale(&mut self, s: &BrowserState) -> bool {
        let before = self.frames.len();
        let bridged: Vec<TabId> = self.bridges.values().map(|(_, c, _)| c.clone()).collect();
        let mut frames = std::mem::take(&mut self.frames);
        frames.retain(|id, frame| {
            s.tabs.get(id).is_some_and(|copy| {
                holder_of_page(Some(copy)) == Some(&frame.holder) && Place::of(copy) == frame.place
            }) || bridged.contains(id)
                || self.is_committing(id)
                || self.is_moving(s, id)
        });
        self.frames = frames;
        self.frames.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin_share::swap_pin_page;
    use std::sync::Arc;

    fn shared() -> BrowserState {
        crate::pin_share::tests::two_windows()
    }

    #[test]
    fn finishing_a_capture_only_clears_its_own_handoff() {
        use crate::windows::{BrowserWindow, WindowKind};
        let target = WindowId::new("t");
        let before = BrowserWindow::new(
            target.clone(),
            WindowKind::Main,
            crate::ProfileId::new("p"),
            0,
        );
        for tokens in 0..3u64.pow(4) {
            for moved_on in [false, true] {
                let [finished, pending, current, bridged] =
                    [1, 3, 9, 27].map(|place| tokens / place % 3);
                let request = HandoffRequest {
                    token: finished,
                    family: "f".into(),
                    copy: TabId::new("b"),
                    target: target.clone(),
                    source: WindowId::new("s"),
                    holder: TabId::new("a"),
                    on_screen: true,
                    before: Arc::new(before.clone()),
                };
                let of = |token| HandoffRequest {
                    token,
                    ..request.clone()
                };
                let mut handoffs = PinHandoffs::<u8>::default();
                handoffs.pending.insert(request.family.clone(), pending);
                handoffs.latest_in.insert(
                    target.clone(),
                    PendingSelection {
                        request: of(current),
                        revision: 0,
                        moved_on,
                    },
                );
                handoffs.bridge(&of(bridged), 1);
                handoffs.settle(&request);
                assert_eq!(handoffs.pending.is_empty(), pending == finished);
                assert_eq!(handoffs.latest_in.is_empty(), current == finished);
                assert_eq!(handoffs.unbridge(&request), bridged == finished);
                assert_eq!(handoffs.bridged(&request.source), bridged != finished);
            }
        }
    }

    #[test]
    fn every_interleaving_of_two_captures_and_a_selection_round_trip() {
        let initial = shared();
        let copy = TabId::new("b");
        let target = WindowId::new("w2");
        let mut moved = initial.clone();
        Arc::make_mut(Arc::make_mut(&mut moved.windows).get_mut(&target).unwrap())
            .active_tab_ids
            .insert(crate::ProfileId::default_profile(), TabId::new("c"));
        let states = [&initial, &moved, &initial];
        let mut checked = 0;
        for mut order in 0..3usize.pow(8) {
            let mut handoffs = PinHandoffs::<u64>::default();
            let mut requests = [None, None];
            let mut steps = [0; 3];
            let mut wanted = None;
            let mut bridge = None;
            for revision in 1..=8 {
                let actor = order % 3;
                order /= 3;
                let step = steps[actor];
                if step == [3, 3, 2][actor] {
                    break;
                }
                steps[actor] += 1;
                let state = states[steps[2]];
                if actor == 2 {
                    handoffs.note_selections(revision, state);
                    wanted = None;
                } else if step == 0 {
                    let request = handoffs.begin(state, &copy, revision).unwrap();
                    wanted = Some(request.token);
                    requests[actor] = Some(request);
                    let stale = if steps[2] == 1 { &initial } else { &moved };
                    handoffs.note_selections(revision - 1, stale);
                } else {
                    let request = requests[actor].as_ref().unwrap();
                    let current = wanted == Some(request.token);
                    assert_eq!(
                        handoffs.activation_target(request, state),
                        current.then(|| copy.clone())
                    );
                    if step == 1 && current {
                        handoffs.bridge(request, request.token);
                        bridge = Some(request.token);
                    } else if step == 2 {
                        handoffs.settle(request);
                        if current {
                            wanted = None;
                        }
                        let owns_bridge = bridge == Some(request.token);
                        assert_eq!(handoffs.unbridge(request), owns_bridge);
                        if owns_bridge {
                            bridge = None;
                        }
                    }
                }
                assert_eq!(handoffs.pending_for(&target, state), wanted);
                assert_eq!(handoffs.picture_in(state, &WindowId::new("w1")), bridge);
            }
            if steps == [3, 3, 2] {
                assert!(handoffs.pending.is_empty());
                assert!(handoffs.latest_in.is_empty());
                assert!(handoffs.bridges.is_empty());
                checked += 1;
            }
        }
        assert_eq!(checked, 560);
    }

    #[test]
    fn closing_the_source_during_capture_keeps_the_surviving_page_available() {
        let mut state = shared();
        let copy = TabId::new("b");
        for tab in Arc::make_mut(&mut state.tabs)
            .values_mut()
            .filter(|t| t.pin.is_some())
        {
            Arc::make_mut(tab).pin = Some(crate::model::TabPin::Row);
        }
        let swapped = swap_pin_page(&state, &copy).unwrap();
        let frozen = swap_pin_page(&swapped.state, &copy).unwrap().state;
        let store =
            crate::BrowserStore::in_memory(frozen, crate::ids::IdGen::with_launch("handoff"));
        store
            .dispatch(crate::Action::ActivateTab {
                tab: TabId::new("c"),
            })
            .unwrap();
        let before = store.snapshot();
        let mut handoffs = PinHandoffs::<u8>::default();
        let request = handoffs.begin(&before, &copy, 1).unwrap();
        store
            .dispatch(crate::Action::CloseWindow {
                window: request.source.clone(),
            })
            .unwrap();
        let now = store.snapshot();
        assert!(!now.tabs.contains_key(&copy));
        assert_eq!(now.tabs[&request.holder].window_id, request.target);
        let tab = handoffs.activation_target(&request, &now).unwrap();
        assert_eq!(tab, request.holder);
        let mut typing = (*now).clone();
        let window = Arc::make_mut(
            Arc::make_mut(&mut typing.windows)
                .get_mut(&request.target)
                .unwrap(),
        );
        window.chrome.command_bar.open = true;
        assert!(handoffs.activation_target(&request, &typing).is_none());
        store.dispatch(crate::Action::ActivateTab { tab }).unwrap();
        assert_eq!(
            active_in(&store.snapshot(), &request.target),
            Some(request.holder)
        );
    }

    #[test]
    fn a_handoff_stays_current_until_the_window_moves_on() {
        let s = shared();
        let copy = TabId::new("b");
        assert!(PinHandoffs::<u8>::needs_handoff(&s, &copy));
        let mut handoffs = PinHandoffs::<u8>::default();
        let request = handoffs.begin(&s, &copy, 1).unwrap();
        assert!(request.on_screen);
        assert_eq!(request.source.as_str(), "w1");
        assert!(handoffs.activation_target(&request, &s).is_some());
        let mut moved = s.clone();
        let mut w = (*moved.windows[&WindowId::new("w2")]).clone();
        w.active_tab_ids
            .insert(crate::ProfileId::default_profile(), TabId::new("c"));
        w.chrome.popover = Some(crate::windows::Popover::Custom("x".into()));
        Arc::make_mut(&mut moved.windows).insert(w.id.clone(), Arc::new(w));
        assert!(handoffs.activation_target(&request, &moved).is_none());
        handoffs.note_selections(2, &moved);
        handoffs.note_selections(3, &s);
        assert!(handoffs.activation_target(&request, &s).is_none());
        let newer = handoffs.begin(&moved, &copy, 4).unwrap();
        handoffs.note_selections(3, &s);
        assert_eq!(
            handoffs.pending_for(&newer.target, &moved),
            Some(newer.token)
        );
        assert!(handoffs.activation_target(&request, &s).is_none());
        assert!(handoffs.activation_target(&newer, &moved).is_some());
        handoffs.settle(&newer);
        assert!(handoffs.activation_target(&newer, &moved).is_none());
    }

    #[test]
    fn the_source_window_shows_the_bridge_then_the_kept_frame() {
        let s = shared();
        let copy = TabId::new("b");
        let mut handoffs = PinHandoffs::<u8>::default();
        handoffs.keep_frame(&copy, &s.tabs[&TabId::new("a")], false, 7);
        let first = handoffs.begin(&s, &copy, 1).unwrap();
        let next = handoffs.begin(&s, &copy, 1).unwrap();
        handoffs.bridge(&next, 7);
        assert!(!handoffs.unbridge(&first));
        assert_eq!(handoffs.picture_in(&s, &WindowId::new("w1")), Some(7));
        let swapped = swap_pin_page(&s, &copy).unwrap().state;
        assert!(handoffs.unbridge(&next));
        assert_eq!(handoffs.picture_in(&swapped, &WindowId::new("w1")), Some(7));
        assert_eq!(handoffs.picture_in(&swapped, &WindowId::new("w2")), None);
        assert!(!handoffs.forget_stale(&swapped));
        handoffs.settle(&next);
        assert!(handoffs.forget_stale(&s));
        assert_eq!(handoffs.picture_in(&swapped, &WindowId::new("w1")), None);
    }

    fn edit(s: &mut BrowserState, id: &str, change: impl FnOnce(&mut Tab)) {
        let tabs = Arc::make_mut(&mut s.tabs);
        change(Arc::make_mut(tabs.get_mut(&TabId::new(id)).unwrap()));
    }

    fn show(s: &mut BrowserState, window: &str, id: &str) {
        let windows = Arc::make_mut(&mut s.windows);
        Arc::make_mut(windows.get_mut(&WindowId::new(window)).unwrap())
            .active_tab_ids
            .insert(ProfileId::default_profile(), TabId::new(id));
    }

    fn given_up() -> BrowserState {
        swap_pin_page(&shared(), &TabId::new("b")).unwrap().state
    }

    fn only(missing: Vec<PictureRequest>) -> PictureRequest {
        assert_eq!(missing.len(), 1, "{missing:?}");
        missing.into_iter().next().unwrap()
    }

    fn ask(handoffs: &mut PinHandoffs<u8>, s: &BrowserState) -> PictureRequest {
        let request = only(handoffs.missing_pictures(s));
        handoffs.ask_picture(request)
    }

    #[test]
    fn a_window_left_without_the_page_asks_for_one_picture_of_it() {
        let s = given_up();
        let mut handoffs = PinHandoffs::<u8>::default();
        let request = only(handoffs.missing_pictures(&s));
        assert_eq!((request.copy.as_str(), request.holder.as_str()), ("b", "a"));
        let request = handoffs.ask_picture(request);
        assert!(handoffs.missing_pictures(&s).is_empty());
        assert!(handoffs.picture_answered(&s, &request, 7));
        assert_eq!(handoffs.picture_in(&s, &WindowId::new("w1")), Some(7));
        assert!(handoffs.missing_pictures(&s).is_empty());
    }

    #[test]
    fn nothing_is_asked_for_when_no_window_shows_a_picture() {
        let s = shared();
        let mut handoffs = PinHandoffs::<u8>::default();
        assert!(handoffs.needs_no_pictures(&s));
        assert!(handoffs.missing_pictures(&s).is_empty());
        let mut hidden = given_up();
        show(&mut hidden, "w1", "elsewhere");
        assert!(!handoffs.needs_no_pictures(&hidden));
        assert!(handoffs.missing_pictures(&hidden).is_empty());
    }

    #[test]
    fn a_page_going_back_and_forth_never_leaves_an_old_picture() {
        let first = given_up();
        let mut handoffs = PinHandoffs::<u8>::default();
        let request = ask(&mut handoffs, &first);
        assert!(handoffs.picture_answered(&first, &request, 1));
        let back = swap_pin_page(&first, &TabId::new("b")).unwrap().state;
        let again = only(handoffs.missing_pictures(&back));
        assert_eq!(again.copy, request.copy);
        assert_eq!(handoffs.picture_in(&back, &WindowId::new("w2")), None);
        let again = handoffs.ask_picture(again);
        assert!(!handoffs.picture_answered(&back, &request, 1));
        assert!(handoffs.picture_answered(&back, &again, 2));
        assert_eq!(handoffs.picture_in(&back, &WindowId::new("w2")), Some(2));
    }

    #[test]
    fn a_picture_from_an_earlier_stay_is_not_shown_again() {
        let there = given_up();
        let mut taken_back = swap_pin_page(&there, &TabId::new("b")).unwrap().state;
        show(&mut taken_back, "w2", "c");
        for answered_late in [false, true] {
            let mut handoffs = PinHandoffs::<u8>::default();
            let request = ask(&mut handoffs, &there);
            if !answered_late {
                assert!(handoffs.picture_answered(&there, &request, 1));
            }
            assert!(handoffs.missing_pictures(&taken_back).is_empty());
            let again = ask(&mut handoffs, &there);
            assert!(!handoffs.picture_answered(&there, &request, 1));
            assert_eq!(handoffs.picture_in(&there, &WindowId::new("w1")), None);
            assert!(handoffs.picture_answered(&there, &again, 2));
        }
    }

    #[test]
    fn a_picture_taken_while_loading_is_replaced_once_the_page_is_there() {
        let mut loading = given_up();
        edit(&mut loading, "a", |t| t.live.loading = true);
        let loaded = given_up();
        for early_answer_is_late in [false, true] {
            let mut handoffs = PinHandoffs::<u8>::default();
            let early = ask(&mut handoffs, &loading);
            if !early_answer_is_late {
                assert!(handoffs.picture_answered(&loading, &early, 1));
                assert!(handoffs.missing_pictures(&loading).is_empty());
            }
            let full = ask(&mut handoffs, &loaded);
            assert!(handoffs.picture_answered(&loaded, &full, 2));
            assert!(!handoffs.picture_answered(&loaded, &early, 1));
            assert_eq!(handoffs.picture_of(&loaded, &TabId::new("b")), Some(2));
            assert!(handoffs.missing_pictures(&loading).is_empty());
            assert!(handoffs.missing_pictures(&loaded).is_empty());
        }
    }

    #[test]
    fn a_picture_answered_after_a_reload_began_is_replaced_too() {
        let loaded = given_up();
        let mut loading = given_up();
        edit(&mut loading, "a", |t| t.live.loading = true);
        for reload_ended in [false, true] {
            let mut handoffs = PinHandoffs::<u8>::default();
            let before = ask(&mut handoffs, &loaded);
            let during = ask(&mut handoffs, &loading);
            if !reload_ended {
                assert!(handoffs.picture_answered(&loading, &before, 1));
                assert!(!handoffs.picture_answered(&loading, &during, 1));
            }
            let after = ask(&mut handoffs, &loaded);
            if reload_ended {
                assert!(handoffs.picture_answered(&loaded, &before, 1));
            }
            assert!(handoffs.picture_answered(&loaded, &after, 2));
            assert_eq!(handoffs.picture_of(&loaded, &TabId::new("b")), Some(2));
        }
    }

    #[test]
    fn a_click_that_comes_to_nothing_leaves_the_picture_up() {
        let s = given_up();
        let copy = TabId::new("b");
        let mut handoffs = PinHandoffs::<u8>::default();
        let request = ask(&mut handoffs, &s);
        assert!(handoffs.picture_answered(&s, &request, 1));
        let click = handoffs.begin(&s, &copy, 1).unwrap();
        handoffs.keep_frame(&copy, &s.tabs[&TabId::new("a")], false, 2);
        handoffs.settle(&click);
        handoffs.page_stayed(&s, &click);
        assert!(handoffs.missing_pictures(&s).is_empty());
        assert_eq!(handoffs.picture_in(&s, &WindowId::new("w1")), Some(2));
    }

    #[test]
    fn a_failed_picture_is_asked_for_again_only_after_something_changed() {
        let s = given_up();
        let mut handoffs = PinHandoffs::<u8>::default();
        let failed = only(handoffs.missing_pictures(&s));
        handoffs.ask_picture(failed);
        assert!(handoffs.missing_pictures(&s).is_empty());

        let mut reloading = s.clone();
        edit(&mut reloading, "a", |t| t.live.loading = true);
        ask(&mut handoffs, &reloading);
        ask(&mut handoffs, &s);

        let mut behind = s.clone();
        show(&mut behind, "w2", "c");
        assert!(handoffs.missing_pictures(&behind).is_empty());

        let mut away = s.clone();
        show(&mut away, "w1", "elsewhere");
        assert!(handoffs.missing_pictures(&away).is_empty());
        only(handoffs.missing_pictures(&s));
    }

    #[test]
    fn sleeping_private_and_moving_pages_are_left_alone() {
        let missing = |s: &BrowserState| PinHandoffs::<u8>::default().missing_pictures(s).len();
        assert_eq!(missing(&given_up()), 1);
        let mut unloaded = given_up();
        edit(&mut unloaded, "a", |t| t.live.discarded = true);
        assert_eq!(missing(&unloaded), 0);
        let mut asleep = given_up();
        edit(&mut asleep, "a", |t| t.page = crate::model::TabPage::ASLEEP);
        assert_eq!(missing(&asleep), 0);
        let mut private = given_up();
        edit(&mut private, "b", |t| {
            t.profile_id = ProfileId::new("incognito:w@default");
        });
        assert_eq!(missing(&private), 0);

        let s = given_up();
        let mut handoffs = PinHandoffs::<u8>::default();
        let moving = handoffs.begin(&s, &TabId::new("b"), 1).unwrap();
        assert!(handoffs.missing_pictures(&s).is_empty());
        handoffs.settle(&moving);
        only(handoffs.missing_pictures(&s));
    }

    #[test]
    fn a_late_picture_of_a_window_that_moved_on_is_dropped() {
        let s = given_up();
        let mut handoffs = PinHandoffs::<u8>::default();
        let request = ask(&mut handoffs, &s);
        assert!(!handoffs.picture_answered(&shared(), &request, 1));
        let mut other_page = s.clone();
        edit(&mut other_page, "b", |t| {
            t.page.kind = crate::model::PageKind::Frozen {
                holder: TabId::new("c"),
            };
        });
        assert!(!handoffs.picture_answered(&other_page, &request, 1));
        let mut closed = s.clone();
        Arc::make_mut(&mut closed.tabs).retain(|id, _| id.as_str() != "b");
        assert!(!handoffs.picture_answered(&closed, &request, 1));
        assert!(handoffs.frames.is_empty());
    }

    #[test]
    fn a_page_that_keeps_loading_gets_one_more_picture() {
        let mut loading = given_up();
        edit(&mut loading, "a", |t| t.live.loading = true);
        let copy = TabId::new("b");
        for first_answered in [false, true] {
            let mut handoffs = PinHandoffs::<u8>::default();
            let first = ask(&mut handoffs, &loading);
            if first_answered {
                assert!(handoffs.picture_answered(&loading, &first, 1));
            }
            let second = handoffs.look_again(&loading, &first).unwrap();
            assert!(handoffs.missing_pictures(&loading).is_empty());
            assert!(handoffs.picture_answered(&loading, &second, 2));
            assert_eq!(handoffs.picture_of(&loading, &copy), Some(2));
            assert_eq!(handoffs.look_again(&loading, &first), None);
            assert_eq!(handoffs.look_again(&loading, &second), None);
            let last = ask(&mut handoffs, &given_up());
            assert!(handoffs.picture_answered(&given_up(), &last, 3));
            assert_eq!(handoffs.picture_of(&given_up(), &copy), Some(3));
        }
    }

    #[test]
    fn a_page_that_has_loaded_or_moved_on_gets_no_second_look() {
        let mut loading = given_up();
        edit(&mut loading, "a", |t| t.live.loading = true);
        let mut handoffs = PinHandoffs::<u8>::default();
        let first = ask(&mut handoffs, &loading);
        assert_eq!(handoffs.look_again(&given_up(), &first), None);
        ask(&mut handoffs, &given_up());
        ask(&mut handoffs, &loading);
        assert_eq!(handoffs.look_again(&loading, &first), None);
    }

    #[test]
    fn a_load_the_state_never_showed_still_brings_a_new_try() {
        let s = given_up();
        let mut handoffs = PinHandoffs::<u8>::default();
        ask(&mut handoffs, &s);
        handoffs.note_load_began(&TabId::new("c"));
        assert!(handoffs.missing_pictures(&s).is_empty());
        handoffs.note_load_began(&TabId::new("a"));
        let again = ask(&mut handoffs, &s);
        assert!(handoffs.missing_pictures(&s).is_empty());
        assert!(handoffs.picture_answered(&s, &again, 2));
    }

    #[test]
    fn a_copy_of_another_page_drops_the_picture_of_the_first() {
        let s = given_up();
        let mut handoffs = PinHandoffs::<u8>::default();
        let request = ask(&mut handoffs, &s);
        assert!(handoffs.picture_answered(&s, &request, 1));
        let mut other_page = s.clone();
        edit(&mut other_page, "c", |t| {
            t.page = crate::model::TabPage::LOADED;
        });
        edit(&mut other_page, "b", |t| {
            t.page.kind = crate::model::PageKind::Frozen {
                holder: TabId::new("c"),
            };
        });
        let request = ask(&mut handoffs, &other_page);
        assert_eq!(request.holder.as_str(), "c");
        assert_eq!(handoffs.picture_of(&other_page, &request.copy), None);
        assert!(handoffs.picture_answered(&other_page, &request, 2));
        assert_eq!(handoffs.picture_of(&other_page, &request.copy), Some(2));
    }

    #[test]
    fn an_older_answer_never_replaces_a_newer_picture() {
        let loaded = given_up();
        let mut loading = given_up();
        edit(&mut loading, "a", |t| t.live.loading = true);
        let mut handoffs = PinHandoffs::<u8>::default();
        let before = ask(&mut handoffs, &loaded);
        let during = ask(&mut handoffs, &loading);
        let second = handoffs.look_again(&loading, &during).unwrap();
        assert!(handoffs.picture_answered(&loading, &second, 2));
        assert!(!handoffs.picture_answered(&loading, &before, 1));
        assert_eq!(handoffs.picture_of(&loading, &TabId::new("b")), Some(2));
    }

    #[test]
    fn what_happens_between_two_looks_is_not_missed() {
        let s = given_up();
        let mut reloading = given_up();
        edit(&mut reloading, "a", |t| t.live.loading = true);
        let elsewhere = swap_pin_page(&s, &TabId::new("b")).unwrap().state;
        for between in [&reloading, &elsewhere] {
            let mut handoffs = PinHandoffs::<u8>::default();
            ask(&mut handoffs, &s);
            assert!(handoffs.missing_pictures(&s).is_empty());
            handoffs.note_update(between);
            handoffs.note_update(&s);
            let again = ask(&mut handoffs, &s);
            assert!(handoffs.missing_pictures(&s).is_empty());
            assert!(handoffs.picture_answered(&s, &again, 2));
        }
    }

    #[test]
    fn every_order_of_switching_loading_and_answering_keeps_to_the_current_stay() {
        #[derive(Clone, Copy)]
        struct Shot {
            stay: u32,
            whole: bool,
        }
        let copy = TabId::new("b");
        let holder = TabId::new("a");
        let mut checked = 0;
        for (batch, start) in (1..=2).flat_map(|b| (0..6usize.pow(6)).map(move |n| (b, n))) {
            let mut order = start;
            let mut s = given_up();
            let mut stay = 0;
            let mut loads = 0;
            let mut handoffs = PinHandoffs::<Shot>::default();
            let mut asked: Vec<(PictureRequest, u32, u32)> = Vec::new();
            for done in 1..=6 {
                let step = order % 6;
                order /= 6;
                match step {
                    0 => {
                        s = swap_pin_page(&s, &copy).unwrap().state;
                        stay += 1;
                    }
                    1 => {
                        edit(&mut s, "a", |t| t.live.loading = !t.live.loading);
                        loads += 1;
                    }
                    4 => drop(asked.pop()),
                    5 => {
                        let last = asked.last().map(|(request, ..)| request.clone());
                        let again = last.and_then(|first| handoffs.look_again(&s, &first));
                        asked.extend(again.map(|request| (request, stay, loads)));
                    }
                    _ if asked.is_empty() => {}
                    _ => {
                        let at = if step == 2 { 0 } else { asked.len() - 1 };
                        let (request, of, seen) = asked.remove(at);
                        let shot = Shot {
                            stay: of,
                            whole: seen == loads && loads % 2 == 0,
                        };
                        handoffs.picture_answered(&s, &request, shot);
                    }
                }
                handoffs.note_update(&s);
                let scanned = done % batch == 0;
                if scanned {
                    for request in handoffs.missing_pictures(&s) {
                        asked.push((handoffs.ask_picture(request), stay, loads));
                    }
                }
                let loading = s.tabs[&holder].live.loading;
                let frame = handoffs.frames.get(&copy);
                assert!(
                    frame.is_none_or(|f| f.picture.stay == stay),
                    "{start}: an old picture"
                );
                assert!(
                    frame.is_none_or(|f| f.while_loading || f.picture.whole),
                    "{start}: half a page counts as the page"
                );
                let request = handoffs.asked.get(&copy);
                assert!(
                    !scanned
                        || frame.is_some_and(|f| loading || !f.while_loading)
                        || request.is_some_and(|r| r.loading == loading),
                    "{start}: nothing was asked for"
                );
            }
            checked += 1;
        }
        assert_eq!(checked, 93_312);
    }
}
