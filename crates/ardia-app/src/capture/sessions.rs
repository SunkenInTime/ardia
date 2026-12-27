use std::collections::HashMap;
use std::sync::Arc;

use ardia_engine::CaptureArea;
use ardia_state::{TabId, WindowId};
use ardia_ui::window::capture::{CaptureLookup, CapturePage, CaptureRect, CaptureShown};
use gpui::RenderImage;

use super::preview::{Preview, Ready};
use crate::counted::Token;

pub(crate) type Taken = (Arc<RenderImage>, (u32, u32), (f32, f32), u64);

#[derive(Default)]
pub struct Captures {
    sessions: HashMap<WindowId, Session>,
    next_attempt: u64,
    next_scroll: u64,
    pub(crate) kept: super::save::Kept,
    pub(crate) pages: super::full_page::FullPages,
    pub(crate) told: HashMap<WindowId, u64>,
}

struct Session {
    tab: TabId,
    consent: Token,
    attempt: u64,
    taking: bool,
    take_again: bool,
    scrolls: u64,
    asked_at_scroll: u64,
    shown: Option<Shown>,
    lookup: Option<CaptureLookup>,
    world: Option<i64>,
    preview: Option<Preview>,
    held: bool,
}

impl Session {
    fn settled(&self) -> Option<&Shown> {
        self.shown
            .as_ref()
            .filter(|shown| !self.taking && shown.scroll == self.scrolls)
    }
}

struct Shown {
    frame: u64,
    scroll: u64,
    picture: Arc<RenderImage>,
    pixels: (u32, u32),
    points: (f32, f32),
}

pub struct Ended {
    pub tab: TabId,
    pub consent: Token,
    pub frame: Option<u64>,
    pub picture: Option<Arc<RenderImage>>,
    pub pixels: (u32, u32),
    pub points: (f32, f32),
}

impl Ended {
    pub fn area(&self, rect: CaptureRect) -> Option<CaptureArea> {
        self.frame?;
        pixel_area(rect, self.pixels, self.points)
    }
}

#[derive(Default)]
pub struct Arrival {
    pub released: Vec<u64>,
    pub failed: Option<Token>,
    pub again: bool,
}

pub fn pixel_area(
    rect: CaptureRect,
    pixels: (u32, u32),
    points: (f32, f32),
) -> Option<CaptureArea> {
    if points.0 <= 0.0 || points.1 <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
        return None;
    }
    let across = f64::from(pixels.0) / f64::from(points.0);
    let down = f64::from(pixels.1) / f64::from(points.1);
    Some(CaptureArea {
        x: (f64::from(rect.x) * across).round(),
        y: (f64::from(rect.y) * down).round(),
        width: (f64::from(rect.w) * across).round(),
        height: (f64::from(rect.h) * down).round(),
        points_width: f64::from(rect.w),
        points_height: f64::from(rect.h),
    })
}

impl Captures {
    pub fn begin(&mut self, window: &WindowId, tab: &TabId, consent: Token) -> bool {
        if self.sessions.contains_key(window) {
            return false;
        }
        self.sessions.insert(
            window.clone(),
            Session {
                tab: tab.clone(),
                consent,
                attempt: 0,
                taking: false,
                take_again: false,
                scrolls: 0,
                asked_at_scroll: 0,
                shown: None,
                lookup: None,
                world: None,
                preview: None,
                held: false,
            },
        );
        true
    }

    pub fn shown(&self, window: &WindowId) -> Option<CaptureShown> {
        let session = self.sessions.get(window)?;
        Some(CaptureShown {
            tab: session.tab.clone(),
            frame: session.shown.as_ref().map_or(0, |shown| shown.frame),
            current: session
                .shown
                .as_ref()
                .is_some_and(|shown| shown.scroll == session.scrolls),
            picture: session
                .shown
                .as_ref()
                .map(|shown| Arc::clone(&shown.picture)),
            picture_points: session
                .shown
                .as_ref()
                .map_or((0.0, 0.0), |shown| shown.points),
            lookup: session.lookup.clone(),
            preview: session.preview.as_ref().map(Preview::shown),
        })
    }

    pub fn lookup_target(&self, window: &WindowId) -> Option<(TabId, Option<i64>, f32)> {
        let session = self.sessions.get(window)?;
        let shown = session.shown.as_ref()?;
        let backing = if shown.points.0 > 0.0 {
            shown.pixels.0 as f32 / shown.points.0
        } else {
            2.0
        };
        Some((session.tab.clone(), session.world, backing))
    }

    pub fn answered(
        &mut self,
        window: &WindowId,
        lookup: CaptureLookup,
        world: Option<i64>,
    ) -> bool {
        let Some(session) = self.sessions.get_mut(window) else {
            return false;
        };
        session.world = world;
        if session
            .lookup
            .as_ref()
            .is_some_and(|kept| kept.ask > lookup.ask)
        {
            return false;
        }
        session.lookup = Some(lookup);
        true
    }

    pub fn tab_of(&self, window: &WindowId) -> Option<TabId> {
        self.sessions.get(window).map(|session| session.tab.clone())
    }

    pub fn windows_of(&self, tab: &TabId) -> Vec<WindowId> {
        self.sessions
            .iter()
            .filter(|(_, session)| &session.tab == tab)
            .map(|(window, _)| window.clone())
            .collect()
    }

    pub fn ask_frame(&mut self, window: &WindowId) -> Option<(TabId, u64)> {
        self.next_attempt += 1;
        let attempt = self.next_attempt;
        let session = self.sessions.get_mut(window)?;
        if session.held {
            return None;
        }
        if session.taking {
            session.take_again = true;
            return None;
        }
        session.taking = true;
        session.attempt = attempt;
        session.asked_at_scroll = session.scrolls;
        Some((session.tab.clone(), attempt))
    }

    pub fn frame_arrived(
        &mut self,
        window: &WindowId,
        attempt: u64,
        taken: Option<Taken>,
    ) -> Arrival {
        let mut arrival = Arrival::default();
        let Some(session) = self
            .sessions
            .get_mut(window)
            .filter(|s| s.attempt == attempt && s.taking)
        else {
            if let Some((_, _, _, frame)) = taken {
                arrival.released.push(frame);
            }
            return arrival;
        };
        session.taking = false;
        arrival.again = std::mem::take(&mut session.take_again);
        if session.held {
            arrival.again = false;
            arrival.released.extend(taken.map(|(_, _, _, frame)| frame));
            return arrival;
        }
        match taken {
            Some((picture, pixels, points, frame)) => {
                if let Some(old) = session.shown.replace(Shown {
                    frame,
                    scroll: session.asked_at_scroll,
                    picture,
                    pixels,
                    points,
                }) {
                    arrival.released.push(old.frame);
                }
            }
            None => {
                if let Some(ended) = self.sessions.remove(window) {
                    if let Some(shown) = ended.shown {
                        arrival.released.push(shown.frame);
                    }
                    arrival.failed = Some(ended.consent);
                }
                arrival.again = false;
            }
        }
        arrival
    }

    pub fn hold(&mut self, window: &WindowId, held: bool) {
        if let Some(session) = self.sessions.get_mut(window) {
            session.held = held;
        }
    }

    pub fn note_scroll(&mut self, window: &WindowId) -> u64 {
        self.next_scroll += 1;
        let scroll = self.next_scroll;
        self.sessions.get_mut(window).map_or(0, |session| {
            session.scrolls = scroll;
            session.lookup = None;
            scroll
        })
    }

    pub fn is_latest_scroll(&self, window: &WindowId, scroll: u64) -> bool {
        self.sessions
            .get(window)
            .is_some_and(|session| session.scrolls == scroll)
    }

    pub fn end_showing(&mut self, window: &WindowId, frame: u64) -> Option<Ended> {
        let shown = self.sessions.get(window)?.shown.as_ref()?.frame;
        if shown != frame {
            return None;
        }
        self.end(window)
    }

    pub fn end(&mut self, window: &WindowId) -> Option<Ended> {
        let session = self.sessions.remove(window)?;
        let (frame, picture, pixels, points) =
            session
                .shown
                .map_or((None, None, (0, 0), (0.0, 0.0)), |shown| {
                    (
                        Some(shown.frame),
                        Some(shown.picture),
                        shown.pixels,
                        shown.points,
                    )
                });
        Some(Ended {
            tab: session.tab,
            consent: session.consent,
            frame,
            picture,
            pixels,
            points,
        })
    }

    pub fn begin_preview(&mut self, window: &WindowId, page: CapturePage) -> Option<(TabId, u64)> {
        let session = self.sessions.get_mut(window)?;
        if session.shown.is_none() || session.preview.is_some() {
            return None;
        }
        self.next_attempt += 1;
        session.preview = Some(Preview {
            attempt: self.next_attempt,
            page,
            waits: page == CapturePage::Visible,
            ready: None,
        });
        Some((session.tab.clone(), self.next_attempt))
    }

    pub fn visible_to_preview(&mut self, window: &WindowId) -> Option<(u64, Arc<RenderImage>)> {
        let session = self.sessions.get_mut(window)?;
        let picture = Arc::clone(&session.settled()?.picture);
        let preview = session.preview.as_mut().filter(|preview| preview.waits)?;
        preview.waits = false;
        Some((preview.attempt, picture))
    }

    pub fn preview_arrived(
        &mut self,
        window: &WindowId,
        attempt: u64,
        ready: Option<Ready>,
    ) -> Option<Token> {
        let session = self.sessions.get_mut(window)?;
        let preview = session
            .preview
            .as_mut()
            .filter(|preview| preview.attempt == attempt && preview.ready.is_none())?;
        match ready {
            Some(ready) => preview.ready = Some(ready),
            None => session.preview = None,
        }
        Some(session.consent.clone())
    }

    pub fn drop_preview(&mut self, window: &WindowId) -> bool {
        self.sessions.get_mut(window).is_some_and(|session| {
            session.held = false;
            session.preview.take().is_some()
        })
    }

    pub fn end_previewing(&mut self, window: &WindowId) -> Option<(Ended, &'static str, Ready)> {
        let preview = self.sessions.get(window)?.preview.as_ref()?;
        let (field, ready) = (preview.field(), preview.ready.clone()?);
        Some((self.end(window)?, field, ready))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Arc<RenderImage> {
        Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(2, 2),
        )]))
    }

    fn window() -> WindowId {
        WindowId::new("w1")
    }

    fn tab() -> TabId {
        TabId::new("t1")
    }

    fn taken(frame: u64) -> Option<Taken> {
        Some((picture(), (1600, 1200), (800.0, 600.0), frame))
    }

    fn ready() -> Ready {
        Ready {
            image: Arc::new(ardia_engine::CapturedImage {
                width: 2,
                height: 2,
                png: vec![1],
                copied: false,
            }),
            picture: picture(),
        }
    }

    #[test]
    fn only_the_newest_preview_is_shown_and_delivered() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        assert!(
            captures
                .begin_preview(&window(), CapturePage::Whole)
                .is_none()
        );
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), attempt, taken(1));
        let (_, first) = captures
            .begin_preview(&window(), CapturePage::Whole)
            .unwrap();
        assert!(
            captures
                .begin_preview(&window(), CapturePage::Visible)
                .is_none()
        );
        assert!(captures.end_previewing(&window()).is_none());
        assert!(captures.drop_preview(&window()));
        assert!(!captures.drop_preview(&window()));
        let (_, second) = captures
            .begin_preview(&window(), CapturePage::Visible)
            .unwrap();
        assert!(
            captures
                .preview_arrived(&window(), first, Some(ready()))
                .is_none()
        );
        assert!(
            captures
                .preview_arrived(&window(), second, Some(ready()))
                .is_some()
        );
        assert!(captures.preview_arrived(&window(), second, None).is_none());
        let (ended, field, _) = captures.end_previewing(&window()).unwrap();
        assert_eq!(
            (ended.frame, field),
            (Some(1), crate::capture::OF_VISIBLE_PAGES)
        );
        assert!(captures.shown(&window()).is_none());
    }

    #[test]
    fn a_visible_preview_waits_for_the_frame_asked_after_a_retake() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), attempt, taken(1));
        captures.note_scroll(&window());
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        let (_, preview) = captures
            .begin_preview(&window(), CapturePage::Visible)
            .unwrap();
        assert!(captures.visible_to_preview(&window()).is_none());
        let fresh = taken(2);
        let expected = fresh.as_ref().map(|(picture, ..)| Arc::clone(picture));
        captures.frame_arrived(&window(), attempt, fresh);
        let (waited, picture) = captures.visible_to_preview(&window()).unwrap();
        assert_eq!(waited, preview);
        assert!(Arc::ptr_eq(&picture, &expected.unwrap()));
        assert!(captures.visible_to_preview(&window()).is_none());
    }

    #[test]
    fn a_held_frame_stays_under_its_selection_until_it_is_let_go() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), attempt, taken(1));
        let (_, late) = captures.ask_frame(&window()).unwrap();
        captures.hold(&window(), true);
        assert_eq!(
            captures.frame_arrived(&window(), late, taken(2)).released,
            vec![2]
        );
        assert!(captures.ask_frame(&window()).is_none());
        assert_eq!(captures.shown(&window()).unwrap().frame, 1);
        captures.hold(&window(), false);
        let (_, next) = captures.ask_frame(&window()).unwrap();
        captures.hold(&window(), true);
        let failed = captures.frame_arrived(&window(), next, None);
        assert!(
            failed.failed.is_none(),
            "a selection outlives a failed frame"
        );
        assert_eq!(captures.shown(&window()).unwrap().frame, 1);
    }

    #[test]
    fn a_retake_lets_go_of_a_held_frame() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), attempt, taken(1));
        captures
            .begin_preview(&window(), CapturePage::Whole)
            .unwrap();
        captures.hold(&window(), true);
        assert!(captures.drop_preview(&window()));
        assert!(captures.ask_frame(&window()).is_some());
    }

    #[test]
    fn a_preview_that_fails_goes_back_to_choosing() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), attempt, taken(1));
        let (_, preview) = captures
            .begin_preview(&window(), CapturePage::Whole)
            .unwrap();
        assert!(captures.shown(&window()).unwrap().preview.is_some());
        assert!(captures.preview_arrived(&window(), preview, None).is_some());
        assert!(captures.shown(&window()).unwrap().preview.is_none());
    }

    #[test]
    fn an_area_in_points_maps_to_the_frames_pixels() {
        let area = pixel_area(
            CaptureRect {
                x: 10.0,
                y: 20.0,
                w: 90.0,
                h: 170.0,
            },
            (1600, 1200),
            (800.0, 600.0),
        )
        .unwrap();
        assert_eq!(
            (area.x, area.y, area.width, area.height),
            (20.0, 40.0, 180.0, 340.0)
        );
        assert_eq!((area.points_width, area.points_height), (90.0, 170.0));
        assert!(
            pixel_area(
                CaptureRect {
                    x: 0.0,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0
                },
                (10, 10),
                (0.0, 0.0)
            )
            .is_none()
        );
    }

    #[test]
    fn one_capture_per_window_and_its_frame_shows_once_taken() {
        let mut captures = Captures::default();
        assert!(captures.begin(&window(), &tab(), None));
        assert!(!captures.begin(&window(), &tab(), None));
        assert!(!captures.shown(&window()).unwrap().is_up());
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        let arrival = captures.frame_arrived(&window(), attempt, taken(7));
        assert!(arrival.released.is_empty() && arrival.failed.is_none());
        let shown = captures.shown(&window()).unwrap();
        assert!(shown.is_up());
        assert_eq!(shown.picture_points, (800.0, 600.0));
    }

    #[test]
    fn a_frame_asked_while_one_is_coming_is_taken_again_after_it() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, first) = captures.ask_frame(&window()).unwrap();
        assert!(captures.ask_frame(&window()).is_none());
        let arrival = captures.frame_arrived(&window(), first, taken(1));
        assert!(arrival.again);
        let (_, second) = captures.ask_frame(&window()).unwrap();
        let arrival = captures.frame_arrived(&window(), second, taken(2));
        assert_eq!(arrival.released, vec![1]);
    }

    #[test]
    fn a_frame_that_arrives_after_the_capture_ended_is_released() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        let ended = captures.end(&window()).unwrap();
        assert_eq!(ended.frame, None);
        assert_eq!(
            captures
                .frame_arrived(&window(), attempt, taken(9))
                .released,
            vec![9]
        );
    }

    #[test]
    fn a_missing_frame_ends_capture_and_releases_any_shown_frame() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, attempt) = captures.ask_frame(&window()).unwrap();
        assert!(
            captures
                .frame_arrived(&window(), attempt, None)
                .failed
                .is_some()
        );
        assert!(captures.shown(&window()).is_none());
        captures.begin(&window(), &tab(), None);
        let (_, first) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), first, taken(3));
        let (_, refresh) = captures.ask_frame(&window()).unwrap();
        let arrival = captures.frame_arrived(&window(), refresh, None);
        assert!(arrival.failed.is_some());
        assert_eq!(arrival.released, vec![3]);
        assert!(captures.shown(&window()).is_none());
    }

    #[test]
    fn a_new_document_in_the_captured_tab_names_its_window() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        assert_eq!(captures.windows_of(&tab()), vec![window()]);
        assert!(captures.windows_of(&TabId::new("other")).is_empty());
    }

    #[test]
    fn only_the_latest_scroll_settles() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let first = captures.note_scroll(&window());
        let second = captures.note_scroll(&window());
        assert!(!captures.is_latest_scroll(&window(), first));
        assert!(captures.is_latest_scroll(&window(), second));
        captures.end(&window());
        captures.begin(&window(), &tab(), None);
        assert!(!captures.is_latest_scroll(&window(), second));
        captures.note_scroll(&window());
        assert!(!captures.is_latest_scroll(&window(), second));
    }

    #[test]
    fn a_frame_asked_before_the_latest_scroll_is_not_current() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, first) = captures.ask_frame(&window()).unwrap();
        captures.note_scroll(&window());
        assert!(captures.ask_frame(&window()).is_none());
        let arrival = captures.frame_arrived(&window(), first, taken(1));
        assert!(arrival.again);
        assert!(!captures.shown(&window()).unwrap().current);
        let (_, second) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), second, taken(2));
        assert!(captures.shown(&window()).unwrap().current);
    }

    #[test]
    fn a_copy_comes_only_from_the_frame_it_was_drawn_on() {
        let mut captures = Captures::default();
        captures.begin(&window(), &tab(), None);
        let (_, first) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), first, taken(4));
        assert_eq!(captures.shown(&window()).unwrap().frame, 4);
        let (_, next) = captures.ask_frame(&window()).unwrap();
        captures.frame_arrived(&window(), next, taken(5));
        assert!(captures.end_showing(&window(), 4).is_none());
        assert!(captures.shown(&window()).is_some());
        assert_eq!(captures.end_showing(&window(), 5).unwrap().frame, Some(5));
        assert!(captures.shown(&window()).is_none());
    }
}
