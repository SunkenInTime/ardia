use gpui::NativeViewId;
use gpui_util::ResultExt as _;
use std::time::{Duration, Instant};
use x11rb::{
    connection::{Connection as _, RequestConnection as _},
    protocol::{
        damage::{self, ConnectionExt as _},
        xproto::{self, ConnectionExt as _},
    },
};

use super::{
    AttachedView, CHROMIUM_PAGE_PIXEL, NativeViewPlacement, PageBackground, X11NativeViews,
};

const GRACE_BEFORE_A_WIPE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FrameWatch {
    damage: damage::Damage,
    created_at: u16,
    armed_at: u16,
    replaced_at: Option<u16>,
    shows: [u16; 2],
}

impl FrameWatch {
    fn hears(&mut self, event: &damage::NotifyEvent) -> bool {
        if self.damage != event.damage {
            return false;
        }
        let since_created = |sequence: u16| sequence.wrapping_sub(self.created_at);
        let heard_at = since_created(event.sequence);
        let drawn = [event.area.width, event.area.height];
        if heard_at < since_created(self.armed_at) {
            self.shows = drawn;
            return false;
        }
        let covers = |quarters: [u32; 2]| {
            (0..2).all(|side| {
                u32::from(drawn[side]) * 4 >= u32::from(self.shows[side]) * quarters[side]
            })
        };
        (covers([3, 1]) || covers([1, 3]))
            && self
                .replaced_at
                .is_none_or(|replaced| heard_at <= since_created(replaced))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum FirstFrame {
    #[default]
    Hidden,
    Awaited {
        watches: Vec<FrameWatch>,
        keeps_page_below: bool,
        wipe_at: Option<Instant>,
    },
    Drawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Shown { covers_a_page: bool },
    Placed,
    Reshaped,
    Uncovered,
    EventsRead,
    Drew,
    Gone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Steps {
    drop: Option<damage::Damage>,
    wipe: bool,
    watch: bool,
}

impl FirstFrame {
    pub(super) fn keeps_page_below(&self) -> bool {
        matches!(
            self,
            Self::Awaited {
                keeps_page_below: true,
                ..
            }
        )
    }

    fn wipe_at(&self) -> Option<Instant> {
        match self {
            Self::Awaited { wipe_at, .. } => *wipe_at,
            Self::Hidden | Self::Drawn => None,
        }
    }

    fn live(&self) -> Option<damage::Damage> {
        match self {
            Self::Awaited { watches, .. } => watches
                .last()
                .filter(|watch| watch.replaced_at.is_none())
                .map(|watch| watch.damage),
            Self::Hidden | Self::Drawn => None,
        }
    }

    fn hears(&mut self, event: &damage::NotifyEvent) -> bool {
        let Self::Awaited { watches, .. } = self else {
            return false;
        };
        let Some(heard) = watches
            .iter()
            .position(|watch| watch.damage == event.damage)
        else {
            return false;
        };
        watches.drain(..heard);
        watches[0].hears(event)
    }

    fn after(self, change: Change, began_at: u16, now: Instant) -> (Self, Steps) {
        let drop = self.live();
        let ended = Steps {
            drop,
            ..Steps::default()
        };
        match (self, change) {
            (_, Change::Shown { covers_a_page }) => (
                Self::Awaited {
                    watches: Vec::new(),
                    keeps_page_below: covers_a_page,
                    wipe_at: None,
                },
                ended,
            ),
            (
                Self::Awaited {
                    mut watches,
                    keeps_page_below,
                    wipe_at,
                },
                Change::Placed | Change::Reshaped,
            ) => {
                if let Some(watch) = watches.last_mut() {
                    watch.replaced_at.get_or_insert(began_at);
                }
                (
                    Self::Awaited {
                        watches,
                        keeps_page_below,
                        wipe_at,
                    },
                    Steps {
                        drop,
                        watch: true,
                        ..Steps::default()
                    },
                )
            }
            (
                Self::Awaited {
                    watches,
                    keeps_page_below: true,
                    ..
                },
                Change::Uncovered,
            ) => (
                Self::Awaited {
                    watches,
                    keeps_page_below: false,
                    wipe_at: Some(now + GRACE_BEFORE_A_WIPE),
                },
                Steps::default(),
            ),
            (
                Self::Awaited {
                    keeps_page_below,
                    wipe_at: Some(at),
                    ..
                },
                Change::EventsRead,
            ) if at <= now => (
                Self::Awaited {
                    watches: Vec::new(),
                    keeps_page_below,
                    wipe_at: None,
                },
                Steps {
                    drop,
                    wipe: true,
                    watch: true,
                },
            ),
            (_, Change::Drew) => (Self::Drawn, ended),
            (_, Change::Gone) => (Self::Hidden, ended),
            (
                unchanged,
                Change::Placed | Change::Reshaped | Change::Uncovered | Change::EventsRead,
            ) => (unchanged, Steps::default()),
        }
    }
}

pub(super) fn covers_a_page_below(
    placement: NativeViewPlacement,
    mut below: impl Iterator<Item = NativeViewPlacement>,
) -> bool {
    below.any(|below| below.container == placement.container)
}

impl X11NativeViews {
    pub(super) fn reports_damage(&self) -> bool {
        if let Some(known) = self.damage.get() {
            return known;
        }
        let reports = self
            .xcb
            .extension_information(damage::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some()
            && self
                .xcb
                .damage_query_version(1, 1)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .is_some();
        self.damage.set(Some(reports));
        reports
    }

    pub(crate) fn frame_shown(&self, id: NativeViewId) -> Option<bool> {
        self.views
            .borrow()
            .iter()
            .find(|attached| attached.id == id && attached.view_alive)
            .filter(|attached| attached.watches_frames)
            .map(|attached| attached.first_frame == FirstFrame::Drawn)
    }

    pub(super) fn set_page_background(&self, attached: &AttachedView) {
        if !attached.view_alive {
            return;
        }
        let shows_below = attached.first_frame.keeps_page_below() && self.window_mapped.get();
        let attributes = xproto::ChangeWindowAttributesAux::new();
        let attributes = if shows_below || attached.background == PageBackground::KeepsPicture {
            attributes.background_pixmap(x11rb::NONE)
        } else if attached.watches_frames {
            attributes.background_pixel(attached.host_pixel | 0xFF00_0000)
        } else {
            attributes.background_pixel(CHROMIUM_PAGE_PIXEL)
        };
        self.xcb
            .change_window_attributes(attached.view, &attributes)
            .log_err();
    }

    pub(super) fn set_backgrounds(&self, attached: &AttachedView) {
        let host = xproto::ChangeWindowAttributesAux::new();
        let host = if attached.first_frame.keeps_page_below() && self.window_mapped.get() {
            host.background_pixmap(x11rb::NONE)
        } else {
            host.background_pixel(attached.host_pixel)
        };
        self.xcb
            .change_window_attributes(attached.container, &host)
            .log_err();
        self.set_page_background(attached);
    }

    fn wipe(&self, attached: &AttachedView) {
        self.xcb
            .change_window_attributes(
                attached.view,
                &xproto::ChangeWindowAttributesAux::new()
                    .background_pixel(attached.host_pixel | 0xFF00_0000),
            )
            .log_err();
        self.xcb
            .clear_area(true, attached.view, 0, 0, 0, 0)
            .log_err();
        self.set_page_background(attached);
    }

    pub(super) fn first_frame_changes(&self, attached: &mut AttachedView, change: Change) {
        let change = match change {
            Change::Shown { covers_a_page } => Change::Shown {
                covers_a_page: covers_a_page && attached.watches_frames,
            },
            Change::Placed | Change::Reshaped if !attached.watches_frames => return,
            change => change,
        };
        let showed_below = attached.first_frame.keeps_page_below();
        let (next, steps) = std::mem::take(&mut attached.first_frame).after(
            change,
            self.change_began_at.get(),
            Instant::now(),
        );
        attached.first_frame = next;
        if let Some(damage) = steps.drop {
            self.xcb.damage_destroy(damage).log_err();
        }
        if attached.first_frame.keeps_page_below() != showed_below {
            self.set_backgrounds(attached);
        }
        if steps.wipe {
            self.wipe(attached);
        }
        if steps.watch
            && let FirstFrame::Awaited { watches, .. } = &mut attached.first_frame
        {
            watches.extend(self.arm_frame_watch(attached.view).log_err());
            self.ask_for_a_frame(attached);
        }
    }

    pub(crate) fn events_read(&self) -> bool {
        let mut views = self.views.borrow_mut();
        let mut due = views
            .iter_mut()
            .filter(|attached| attached.first_frame.wipe_at().is_some())
            .peekable();
        if due.peek().is_none() {
            return false;
        }
        let mut waits = false;
        for attached in due {
            self.first_frame_changes(attached, Change::EventsRead);
            waits |= attached.first_frame.wipe_at().is_some();
        }
        self.xcb.flush().log_err();
        waits
    }

    fn ask_for_a_frame(&self, attached: &AttachedView) {
        let Some(placement) = attached.placement else {
            return;
        };
        let [_, _, width, height] = placement.view_window();
        let expose = xproto::ExposeEvent {
            response_type: xproto::EXPOSE_EVENT,
            sequence: 0,
            window: attached.view,
            x: 0,
            y: 0,
            width: width as u16,
            height: height as u16,
            count: 0,
        };
        self.xcb
            .send_event(false, attached.view, xproto::EventMask::EXPOSURE, expose)
            .log_err();
    }

    pub(super) fn change_begins(&self) {
        if let Some(mark) = self.xcb.no_operation().log_err() {
            self.change_began_at.set(mark.sequence_number() as u16);
        }
    }

    fn arm_frame_watch(&self, view: xproto::Window) -> anyhow::Result<FrameWatch> {
        let damage = self.xcb.generate_id()?;
        let created = self
            .xcb
            .damage_create(damage, view, damage::ReportLevel::BOUNDING_BOX)?;
        let armed = self.xcb.damage_subtract(damage, x11rb::NONE, x11rb::NONE)?;
        Ok(FrameWatch {
            damage,
            created_at: created.sequence_number() as u16,
            armed_at: armed.sequence_number() as u16,
            replaced_at: None,
            shows: [0; 2],
        })
    }

    pub(crate) fn view_damaged(&self, event: &damage::NotifyEvent) {
        let mut views = self.views.borrow_mut();
        let Some(attached) = views
            .iter_mut()
            .find(|attached| attached.view == event.drawable)
        else {
            return;
        };
        if attached.first_frame.hears(event) {
            self.first_frame_changes(attached, Change::Drew);
            self.xcb.flush().log_err();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Point, ScaledPixels, size};

    fn placed(container: [i32; 4]) -> NativeViewPlacement {
        NativeViewPlacement {
            container,
            view: [0, 0, container[2], container[3]],
            round_visible: false,
            layout: size(
                ScaledPixels(container[2] as f32),
                ScaledPixels(container[3] as f32),
            ),
            scales: Point { x: 1., y: 1. },
        }
    }

    fn damaged(damage: damage::Damage, sequence: u16) -> damage::NotifyEvent {
        damaged_by(damage, sequence, [100, 100])
    }

    fn damaged_by(
        damage: damage::Damage,
        sequence: u16,
        [width, height]: [u16; 2],
    ) -> damage::NotifyEvent {
        damage::NotifyEvent {
            response_type: 0,
            level: damage::ReportLevel::BOUNDING_BOX,
            sequence,
            drawable: 7,
            damage,
            timestamp: 0,
            area: xproto::Rectangle {
                x: 0,
                y: 0,
                width,
                height,
            },
            geometry: xproto::Rectangle::default(),
        }
    }

    #[test]
    fn only_damage_between_arming_and_replacing_a_watch_is_a_frame() {
        for created_at in [40, 0, u16::MAX - 1, u16::MAX] {
            let armed_at = created_at.wrapping_add(2);
            let mut watch = FrameWatch {
                damage: 3,
                created_at,
                armed_at,
                replaced_at: None,
                shows: [0; 2],
            };
            assert!(!watch.hears(&damaged(3, created_at)));
            assert!(!watch.hears(&damaged(3, created_at.wrapping_add(1))));
            for later in [0, 1, 1 << 14, 1 << 15, 50_000] {
                assert!(watch.hears(&damaged(3, armed_at.wrapping_add(later))));
            }
            assert!(!watch.hears(&damaged(4, armed_at.wrapping_add(1))));
            for (shows, frames, others) in [
                (
                    [100, 100],
                    vec![[75, 25], [25, 75], [100, 100]],
                    vec![[74, 74], [100, 24], [24, 100], [0, 0]],
                ),
                (
                    [400, 40],
                    vec![[300, 10], [100, 30]],
                    vec![[299, 29], [400, 9], [99, 40]],
                ),
                ([1, 0], vec![[1, 0]], vec![[0, 0]]),
                ([u16::MAX; 2], vec![[u16::MAX; 2]], vec![[1 << 15; 2]]),
            ] {
                assert!(!watch.hears(&damaged_by(3, created_at, shows)));
                for area in frames {
                    let frame = damaged_by(3, armed_at, area);
                    assert!(watch.hears(&frame), "{area:?} of {shows:?}");
                }
                for area in others {
                    let other = damaged_by(3, armed_at, area);
                    assert!(!watch.hears(&other), "{area:?} of {shows:?}");
                }
            }

            let mut replaced = FrameWatch {
                replaced_at: Some(armed_at.wrapping_add(5)),
                ..watch
            };
            assert!(!replaced.hears(&damaged(3, created_at)));
            for (later, before_the_change) in [(0, true), (5, true), (6, false), (1 << 15, false)] {
                let event = damaged(3, armed_at.wrapping_add(later));
                assert_eq!(replaced.hears(&event), before_the_change);
            }
        }
    }

    #[test]
    fn only_a_page_in_the_same_place_is_kept_below() {
        let page = placed([200, 50, 1000, 700]);
        let peek = placed([300, 80, 800, 600]);
        let beside = placed([1200, 50, 1000, 700]);
        assert!(covers_a_page_below(page, [page].into_iter()));
        assert!(covers_a_page_below(page, [beside, page].into_iter()));
        assert!(!covers_a_page_below(peek, [page].into_iter()));
        assert!(!covers_a_page_below(beside, [page].into_iter()));
        assert!(!covers_a_page_below(page, std::iter::empty()));
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Page {
        Hidden,
        Blank,
        Drew,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum DrawsWhile {
        Idle,
        PlacedUnwatched,
        WatchUnarmed,
        ArmedUnasked,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Event {
        Shown(bool, DrawsWhile),
        Moved(bool, DrawsWhile),
        Reshaped(DrawsWhile),
        PageDraws,
        NoticeArrives,
        AllReadEarly,
        AllRead { draws_before_the_wipe: bool },
        SomethingOverItGoes { across_a_whole_side: bool },
        Hidden,
    }

    #[derive(Clone, Debug)]
    struct World {
        frame: FirstFrame,
        page: Page,
        reported: bool,
        shows: [u16; 2],
        live: Option<(damage::Damage, bool)>,
        asked: bool,
        notices: Vec<damage::NotifyEvent>,
        made: damage::Damage,
    }

    const CREATED: u16 = 1;
    const ARMED: u16 = 2;
    const WATCHED: u16 = 3;
    const AFTER_THE_CHANGE: u16 = 4;
    const MOST_NOTICES: usize = 6;
    const WHOLE: [u16; 2] = [100, 100];
    const WITH_A_CORNER_CUT: [u16; 2] = [60, 50];
    const PATCH: [u16; 2] = [30, 30];
    static NOW: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

    impl World {
        fn new(shows: [u16; 2]) -> Self {
            Self {
                frame: FirstFrame::Hidden,
                page: Page::Hidden,
                reported: false,
                shows,
                live: None,
                asked: false,
                notices: Vec::new(),
                made: 0,
            }
        }

        fn key(&self) -> String {
            let wipe_due = self.frame.wipe_at().is_some();
            let watched =
                matches!(&self.frame, FirstFrame::Awaited { watches, .. } if !watches.is_empty());
            let notices: Vec<_> = self
                .notices
                .iter()
                .scan(self.frame.clone(), |frame, notice| {
                    Some(frame.hears(notice))
                })
                .collect();
            format!(
                "{:?} {} {wipe_due} {watched} {:?} {} {} {:?} {} {notices:?}",
                std::mem::discriminant(&self.frame),
                self.frame.keeps_page_below(),
                self.page,
                self.reported,
                self.shows[0],
                self.live.map(|(_, heard)| heard),
                self.asked,
            )
        }

        fn page_draws(&mut self) {
            self.page = Page::Drew;
            if let Some((damage, heard)) = &mut self.live {
                self.reported = true;
                if !std::mem::replace(heard, true) {
                    self.notices.push(damaged_by(*damage, WATCHED, self.shows));
                }
            }
        }

        fn change(&mut self, change: Change, draws: DrawsWhile) {
            self.change_at(change, draws, *NOW);
        }

        fn change_at(&mut self, change: Change, draws: DrawsWhile, now: Instant) {
            let (next, steps) = std::mem::take(&mut self.frame).after(change, WATCHED, now);
            self.frame = next;
            if let Some(dropped) = steps.drop {
                let (live, heard) = self.live.take().expect("the server has that watch");
                assert_eq!(dropped, live, "drops another watch");
                if steps.watch && !heard {
                    self.notices
                        .push(damaged_by(live, AFTER_THE_CHANGE, self.shows));
                }
            }
            if steps.wipe {
                assert!(!self.frame.keeps_page_below(), "wipes over the page below");
                assert_eq!(self.live, None, "the wipe looks like a frame");
                self.page = Page::Blank;
                self.reported = false;
            }
            if !steps.watch {
                return;
            }
            assert_eq!(self.live, None, "leaves a watch behind on the server");
            if draws == DrawsWhile::PlacedUnwatched {
                self.page_draws();
            }
            self.made += 1;
            self.notices
                .push(damaged_by(self.made, CREATED, self.shows));
            if draws == DrawsWhile::WatchUnarmed {
                self.page_draws();
            }
            self.live = Some((self.made, false));
            if draws == DrawsWhile::ArmedUnasked {
                self.page_draws();
            }
            let FirstFrame::Awaited { watches, .. } = &mut self.frame else {
                panic!("watches a page that isn't awaited");
            };
            watches.push(FrameWatch {
                damage: self.made,
                created_at: CREATED,
                armed_at: ARMED,
                replaced_at: None,
                shows: [0; 2],
            });
            self.asked = true;
        }

        fn after(&self, event: Event) -> Option<Self> {
            let mut world = self.clone();
            let shown = self.page != Page::Hidden;
            match event {
                Event::Shown(covers_a_page, draws) if !shown => {
                    world.page = Page::Blank;
                    world.reported = false;
                    world.change(Change::Shown { covers_a_page }, DrawsWhile::Idle);
                    world.change(Change::Placed, draws);
                }
                Event::Moved(covers_a_page, draws) if shown => {
                    if world.frame.keeps_page_below() && !covers_a_page {
                        world.change(Change::Uncovered, DrawsWhile::Idle);
                    }
                    world.change(Change::Placed, draws);
                }
                Event::Reshaped(draws) => world.change(Change::Reshaped, draws),
                Event::PageDraws if shown => {
                    world.asked = false;
                    world.page_draws();
                }
                Event::NoticeArrives if !self.notices.is_empty() => {
                    let notice = world.notices.remove(0);
                    if world.frame.hears(&notice) {
                        world.change(Change::Drew, DrawsWhile::Idle);
                    }
                }
                Event::AllRead {
                    draws_before_the_wipe,
                } if self.notices.is_empty() && (shown || !draws_before_the_wipe) => {
                    if draws_before_the_wipe {
                        world.page_draws();
                    }
                    let due = *NOW + GRACE_BEFORE_A_WIPE;
                    world.change_at(Change::EventsRead, DrawsWhile::Idle, due);
                }
                Event::AllReadEarly if self.notices.is_empty() => {
                    world.change(Change::EventsRead, DrawsWhile::Idle);
                    assert_eq!(world.frame, self.frame, "acts before the grace is over");
                }
                Event::SomethingOverItGoes {
                    across_a_whole_side,
                } => {
                    let (damage, _) = self.live.filter(|(_, heard)| !heard)?;
                    let area = if across_a_whole_side {
                        [self.shows[0] / 5, self.shows[1]]
                    } else {
                        PATCH
                    };
                    world.notices.push(damaged_by(damage, WATCHED, area));
                }
                Event::Hidden if shown => {
                    world.change(Change::Gone, DrawsWhile::Idle);
                    world.page = Page::Hidden;
                    world.asked = false;
                }
                _ => return None,
            }
            (world.notices.len() <= MOST_NOTICES).then_some(world)
        }

        fn reads_everything(mut self) -> Self {
            loop {
                while !self.notices.is_empty() {
                    self = self.after(Event::NoticeArrives).expect("a notice waits");
                }
                self = self
                    .after(Event::AllRead {
                        draws_before_the_wipe: false,
                    })
                    .expect("nothing waits");
                if self.notices.is_empty() {
                    return self;
                }
            }
        }

        fn holds(&self) {
            assert_eq!(
                self.live.map(|(damage, _)| damage),
                self.frame.live(),
                "the server and the app disagree on the watch: {self:?}"
            );
            assert_eq!(
                self.frame == FirstFrame::Hidden,
                self.page == Page::Hidden,
                "a page on screen is not followed: {self:?}"
            );
            if self.frame == FirstFrame::Drawn {
                assert_eq!(
                    self.page,
                    Page::Drew,
                    "counts as drawn but is blank: {self:?}"
                );
            }
            if self.page == Page::Hidden {
                return;
            }
            let read = self.clone().reads_everything();
            if let FirstFrame::Awaited { watches, .. } = &read.frame {
                assert_eq!(watches.len(), 1, "keeps finished watches: {self:?}");
            }
            assert!(
                read.frame == FirstFrame::Drawn || !self.reported,
                "a reported frame doesn't count: {self:?}"
            );
            assert!(
                read.frame != FirstFrame::Drawn || self.reported,
                "counts without a frame: {self:?}"
            );
            if !self.asked {
                return;
            }
            let mut answers = self.clone();
            answers.asked = false;
            answers.page_draws();
            let settled = answers.reads_everything();
            assert_eq!(
                (settled.frame, settled.page),
                (FirstFrame::Drawn, Page::Drew),
                "the page draws as asked and isn't noticed: {self:?}"
            );
        }
    }

    #[test]
    fn a_frame_read_after_up_to_three_changes_still_counts() {
        for covers_a_page in [false, true] {
            for change in [
                Event::Moved(covers_a_page, DrawsWhile::Idle),
                Event::Moved(false, DrawsWhile::Idle),
                Event::Reshaped(DrawsWhile::Idle),
            ] {
                for (changes, draws) in [(1, false), (1, true), (2, true), (3, true)] {
                    let mut world = World::new(WHOLE)
                        .after(Event::Shown(covers_a_page, DrawsWhile::Idle))
                        .unwrap()
                        .reads_everything();
                    if draws {
                        world = world.after(Event::PageDraws).unwrap();
                    }
                    for _ in 0..changes {
                        world = world.after(change).unwrap();
                    }
                    let read = world.reads_everything();
                    let page = if draws { Page::Drew } else { Page::Blank };
                    assert_eq!(read.frame == FirstFrame::Drawn, draws, "{change:?}");
                    assert_eq!(read.page, page, "{changes} times {change:?}");
                }
            }
        }
    }

    #[test]
    fn whatever_the_order_a_page_counts_as_drawn_exactly_when_its_frame_was_reported() {
        let moments = [
            DrawsWhile::Idle,
            DrawsWhile::PlacedUnwatched,
            DrawsWhile::WatchUnarmed,
            DrawsWhile::ArmedUnasked,
        ];
        let mut events = vec![
            Event::PageDraws,
            Event::NoticeArrives,
            Event::AllRead {
                draws_before_the_wipe: false,
            },
            Event::AllRead {
                draws_before_the_wipe: true,
            },
            Event::AllReadEarly,
            Event::SomethingOverItGoes {
                across_a_whole_side: false,
            },
            Event::SomethingOverItGoes {
                across_a_whole_side: true,
            },
            Event::Hidden,
        ];
        for draws in moments {
            events.push(Event::Reshaped(draws));
            for covers_a_page in [false, true] {
                events.push(Event::Shown(covers_a_page, draws));
                events.push(Event::Moved(covers_a_page, draws));
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut open = vec![World::new(WHOLE), World::new(WITH_A_CORNER_CUT)];
        let mut ended_drawn = false;
        while let Some(world) = open.pop() {
            world.holds();
            if !seen.insert(world.key()) {
                continue;
            }
            ended_drawn |= world.frame == FirstFrame::Drawn;
            open.extend(events.iter().filter_map(|event| world.after(*event)));
        }
        assert!(ended_drawn && seen.len() > 100, "{} states", seen.len());
    }
}
