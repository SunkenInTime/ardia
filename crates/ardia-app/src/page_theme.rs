use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ardia_engine::{CaptureFrame, EngineTabId};
use ardia_state::TabId;
use ardia_state::actions::{Action, PageUpdate};
use ardia_theme::RgbaColor;

use crate::coordinator::AppCoordinator;

#[derive(Default, Debug, PartialEq)]
pub(crate) struct PageTheme {
    pub stale: bool,
    pub picture: u64,
    pub picture_shown: bool,
    pub picture_read: u64,
    pub picture_reading: Option<u64>,
    pub picture_aside: bool,
    pub reported: Option<RgbaColor>,
}

impl PageTheme {
    pub(crate) fn drop_picture(&mut self) {
        self.picture = next_picture_generation();
        self.picture_shown = false;
        self.picture_aside = false;
    }

    fn set_picture_aside(&mut self) {
        let aside = self.picture_aside || self.picture_shown;
        self.drop_picture();
        self.picture_aside = aside;
    }

    fn bring_picture_back(&mut self) {
        if std::mem::take(&mut self.picture_aside) {
            self.picture_shown = true;
            self.picture = next_picture_generation();
        }
    }

    fn finish_reading(&mut self, generation: u64) -> bool {
        let ours = self.picture_reading == Some(generation);
        if ours {
            self.picture_reading = None;
        }
        ours
    }
}

const SHOWN_PICTURE_DELAY: Duration = Duration::from_millis(150);

static APP_WIDE_PICTURE_GENERATION: AtomicU64 = AtomicU64::new(0);

fn next_picture_generation() -> u64 {
    APP_WIDE_PICTURE_GENERATION.fetch_add(1, Ordering::Relaxed) + 1
}

const PROBE_Y_POINTS: f64 = 1.0;
const MAX_CHANNEL_SPREAD: u8 = 64;
const MAX_LUMA_SPREAD: f32 = 16.0;
const LUMA_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];

pub(crate) fn top_band_picture_color(frame: &CaptureFrame) -> Option<RgbaColor> {
    if !frame.is_whole() || frame.points_width <= 0.0 {
        return None;
    }
    let width = frame.width as usize;
    let scale = frame.width as f64 / frame.points_width;
    let row = ((PROBE_Y_POINTS * scale).floor() as usize).min(frame.height as usize - 1);
    let last = width - 1;
    let xs = [0, last / 4, last / 2, (3 * last) / 4, last];
    let pixels = xs.map(|x| {
        let at = (row * width + x) * 4;
        [frame.bgra[at + 2], frame.bgra[at + 1], frame.bgra[at]]
    });
    let mut mean = [0u8; 3];
    let mut luma_spread = 0.0;
    for channel in 0..3 {
        let values = pixels.map(|pixel| pixel[channel]);
        let low = *values.iter().min()?;
        let high = *values.iter().max()?;
        if high - low > MAX_CHANNEL_SPREAD {
            return None;
        }
        luma_spread += LUMA_WEIGHTS[channel] * f32::from(high - low);
        let sum: u32 = values.iter().map(|&value| u32::from(value)).sum();
        mean[channel] = ((sum + values.len() as u32 / 2) / values.len() as u32) as u8;
    }
    (luma_spread <= MAX_LUMA_SPREAD).then(|| RgbaColor::rgb8(mean[0], mean[1], mean[2]))
}

impl AppCoordinator {
    pub(crate) fn note_page_theme(&self, tab: EngineTabId, json: &str) {
        let Some(state_tab) = self.state_tab(tab) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            return;
        };
        self.bridge.lock().take_theme_stale(&state_tab);
        let color = value
            .get("color")
            .and_then(serde_json::Value::as_str)
            .and_then(RgbaColor::parse);
        let picture = value
            .get("picture")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        self.dispatch_quietly(Action::UpdatePage {
            tab: state_tab.clone(),
            update: PageUpdate {
                theme_color: Some(color),
                ..PageUpdate::default()
            },
        });
        let covered = self.internal_page_of(&state_tab).is_some();
        let generation = {
            let mut bridge = self.bridge.lock();
            let theme = &mut bridge.runtime_mut(&state_tab).engine.theme;
            theme.picture = next_picture_generation();
            theme.picture_shown = picture && !covered;
            theme.picture_aside = picture && covered;
            theme.reported = color;
            theme.picture
        };
        if picture && !covered {
            self.read_picture_theme(state_tab, tab, generation);
        }
    }

    pub(crate) fn mark_page_theme_stale(&self, tab: &TabId) {
        if let Some(runtime) = self.bridge.lock().tab_runtime.get_mut(tab) {
            runtime.engine.theme.drop_picture();
        }
        if !Self::USES_PAGE_SCRIPT_TINT {
            return;
        }
        let had_theme = self
            .store
            .snapshot()
            .tab(tab.as_str())
            .is_some_and(|listed| listed.live.theme_color.is_some());
        if had_theme {
            self.bridge.lock().runtime_mut(tab).engine.theme.stale = true;
        }
    }

    pub(crate) fn reread_picture_theme(&self, tab: &TabId, engine_tab: Option<EngineTabId>) {
        let Some(engine_tab) = engine_tab else {
            return;
        };
        let generation = {
            let mut bridge = self.bridge.lock();
            let Some(runtime) = bridge.tab_runtime.get_mut(tab) else {
                return;
            };
            let theme = &mut runtime.engine.theme;
            if !theme.picture_shown {
                return;
            }
            theme.picture = next_picture_generation();
            theme.picture
        };
        self.read_picture_theme(tab.clone(), engine_tab, generation);
    }

    pub(crate) fn cover_page_theme(&self, tab: &TabId) {
        if let Some(runtime) = self.bridge.lock().tab_runtime.get_mut(tab) {
            runtime.engine.theme.stale = false;
            runtime.engine.theme.set_picture_aside();
        }
    }

    pub(crate) fn uncover_page_theme(&self, tab: &TabId) {
        if let Some(runtime) = self.bridge.lock().tab_runtime.get_mut(tab) {
            runtime.engine.theme.bring_picture_back();
        }
        self.read_picture_theme_when_shown(tab);
    }

    pub(crate) fn read_picture_theme_when_shown(&self, tab: &TabId) {
        if !Self::USES_PAGE_SCRIPT_TINT {
            return;
        }
        let unread = self
            .bridge
            .lock()
            .tab_runtime
            .get(tab)
            .is_some_and(|runtime| {
                let theme = &runtime.engine.theme;
                theme.picture_shown && theme.picture_read != theme.picture
            });
        if !unread {
            return;
        }
        let tab = tab.clone();
        let reread = move |me: &AppCoordinator| me.reread_picture_theme(&tab, me.engine_tab(&tab));
        #[cfg(test)]
        if crate::held_clock_tests::holds() {
            return crate::held_clock_tests::hold_for(self.weak(), SHOWN_PICTURE_DELAY, reread);
        }
        self.later_under(
            "ardia-picture-theme",
            crate::counted::token(),
            SHOWN_PICTURE_DELAY,
            reread,
        );
    }

    fn read_picture_theme(&self, tab: TabId, engine_tab: EngineTabId, generation: u64) {
        if !Self::USES_PAGE_SCRIPT_TINT {
            return;
        }
        let Some(engine) = self.engine() else {
            return;
        };
        {
            let mut bridge = self.bridge.lock();
            let Some(runtime) = bridge.tab_runtime.get_mut(&tab) else {
                return;
            };
            let reading = &mut runtime.engine.theme.picture_reading;
            if reading.is_some() {
                return;
            }
            *reading = Some(generation);
        }
        let reply = engine.capture_frame(engine_tab);
        let me = self.weak();
        let (crashed, read_for) = (me.clone(), tab.clone());
        self.spawn(async move {
            let _claim = crate::if_it_crashes::IfItCrashes(|| {
                if let Some(me) = crashed.upgrade()
                    && let Some(runtime) = me.bridge.lock().tab_runtime.get_mut(&read_for)
                {
                    runtime.engine.theme.finish_reading(generation);
                }
            });
            let frame = reply.await.ok().flatten();
            if let Some(me) = me.upgrade() {
                me.picture_theme_arrived(&tab, engine_tab, generation, frame);
            }
        });
    }

    fn picture_theme_arrived(
        &self,
        tab: &TabId,
        engine_tab: EngineTabId,
        generation: u64,
        frame: Option<CaptureFrame>,
    ) {
        let color = frame.as_ref().and_then(top_band_picture_color);
        if let (Some(frame), Some(engine)) = (&frame, self.engine()) {
            engine.release_capture(frame.frame);
        }
        let newer = {
            let mut bridge = self.bridge.lock();
            let bound = bridge.tabs.by_left(tab) == Some(&engine_tab);
            let Some(runtime) = bridge.tab_runtime.get_mut(tab) else {
                return;
            };
            let theme = &mut runtime.engine.theme;
            if !theme.finish_reading(generation) || !theme.picture_shown {
                return;
            }
            if bound && theme.picture == generation {
                if frame.is_none() {
                    return;
                }
                theme.picture_read = generation;
                let shown = color.or(theme.reported);
                drop(bridge);
                self.dispatch_quietly(Action::UpdatePage {
                    tab: tab.clone(),
                    update: PageUpdate {
                        theme_color: Some(shown),
                        ..PageUpdate::default()
                    },
                });
                return;
            }
            theme.picture
        };
        if let Some(current) = self.engine_tab(tab) {
            self.read_picture_theme(tab.clone(), current, newer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(
        width: u32,
        height: u32,
        points_width: f64,
        paint: impl Fn(u32, u32) -> [u8; 3],
    ) -> CaptureFrame {
        let mut bgra = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = paint(x, y);
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
        }
        CaptureFrame {
            frame: 7,
            width,
            height,
            points_width,
            points_height: points_width * f64::from(height) / f64::from(width),
            bgra,
        }
    }

    #[test]
    fn a_tab_reset_and_bound_again_never_reuses_an_in_flight_capture_generation() {
        let in_flight = next_picture_generation();
        let reset = PageTheme::default();
        assert_ne!(reset.picture, in_flight);
        for _ in 0..=in_flight {
            assert_ne!(next_picture_generation(), in_flight);
        }
    }

    #[test]
    fn a_capture_from_before_the_same_engine_tab_was_bound_again_leaves_the_theme_alone() {
        let world = crate::tab_lifecycle::tests::World::new(1);
        let tab = world.hidden[0].clone();
        let page = world.engine_tab(&tab);
        let window = world.app.window_of(&tab).expect("window");
        let theme_color = || {
            world
                .app
                .store()
                .snapshot()
                .tab(tab.as_str())
                .expect("the tab")
                .live
                .theme_color
        };
        let picture = r##"{"color":"#1a2081","picture":true}"##;
        world.app.note_page_theme(page, picture);
        world.pump();
        let old = world.app.bridge.lock().tab_runtime[&tab]
            .engine
            .theme
            .picture;
        let hero = || strip(400, 40, 200.0, |_, _| [0x03, 0x04, 0x1f]);

        world.app.unbind_tab(&tab);
        world.app.bind_tab(&tab, page, &window);
        assert_eq!(world.engine_tab(&tab), page, "the same engine tab again");
        world
            .app
            .picture_theme_arrived(&tab, page, old, Some(hero()));
        world.pump();
        assert_ne!(
            theme_color(),
            Some(RgbaColor::hex(0x03041f)),
            "nothing reported since the rebind, so the old capture shows nothing"
        );

        world
            .app
            .note_page_theme(page, r##"{"color":"#445566","picture":true}"##);
        world.pump();
        world
            .app
            .picture_theme_arrived(&tab, page, old, Some(hero()));
        world.pump();
        assert_eq!(
            theme_color(),
            Some(RgbaColor::hex(0x445566)),
            "the new document's report stands"
        );
        let bridge = world.app.bridge.lock();
        let theme = &bridge.tab_runtime[&tab].engine.theme;
        assert_ne!(theme.picture, old);
        assert_ne!(theme.picture_read, old, "the old capture is never applied");
    }

    const PICTURE: &str = r##"{"color":"#1a2081","picture":true}"##;
    const HERO: RgbaColor = RgbaColor::hex(0x03041f);

    struct Covered {
        world: crate::tab_lifecycle::tests::World,
        tab: TabId,
        page: EngineTabId,
    }

    impl Covered {
        fn reporting(report: &str) -> Self {
            let world = crate::tab_lifecycle::tests::World::new(1);
            let tab = world.hidden[0].clone();
            let page = world.engine_tab(&tab);
            world.app.note_page_theme(page, report);
            Self { world, tab, page }
        }

        fn starts_reading(&self) -> u64 {
            let mut bridge = self.world.app.bridge.lock();
            let theme = &mut bridge.runtime_mut(&self.tab).engine.theme;
            theme.picture_reading = Some(theme.picture);
            theme.picture
        }

        fn generation(&self) -> u64 {
            self.world.app.bridge.lock().tab_runtime[&self.tab]
                .engine
                .theme
                .picture
        }

        fn picture_arrives(&self, generation: u64) {
            let hero = strip(400, 40, 200.0, |_, _| [0x03, 0x04, 0x1f]);
            self.world
                .app
                .picture_theme_arrived(&self.tab, self.page, generation, Some(hero));
        }

        fn opens_history(&self) {
            self.world.app.show_internal_page(
                &self.tab,
                &ardia_ui::InternalPage::History {
                    query: String::new(),
                },
            );
        }

        fn color(&self) -> Option<RgbaColor> {
            let state = self.world.app.store().snapshot();
            state.tab(self.tab.as_str())?.live.theme_color
        }

        fn has_picture(&self) -> bool {
            self.world.app.bridge.lock().tab_runtime[&self.tab]
                .engine
                .theme
                .picture_shown
        }
    }

    #[test]
    fn a_capture_that_arrives_after_the_tab_left_its_page_never_colours_the_next_one() {
        for leaves in [true, false] {
            let covered = Covered::reporting(PICTURE);
            let asked = covered.starts_reading();
            if leaves {
                covered.opens_history();
            }
            covered.picture_arrives(asked);
            assert_eq!(covered.color() == Some(HERO), !leaves, "left: {leaves}");
        }
    }

    #[test]
    fn a_page_that_comes_back_from_under_an_internal_page_has_its_picture_read_again() {
        let covered = Covered::reporting(PICTURE);
        let clock = crate::held_clock_tests::HeldClock::start();
        let before = covered.starts_reading();
        covered.opens_history();
        covered.opens_history();
        covered.picture_arrives(before);
        assert!(!covered.has_picture());
        let others = clock.waiting();
        assert!(covered.world.app.back_from_internal_page(&covered.tab));
        assert!(covered.has_picture());
        let back = covered.generation();
        assert_ne!(back, before);
        let reads = usize::from(AppCoordinator::USES_PAGE_SCRIPT_TINT);
        assert_eq!(clock.waiting(), others + reads, "the read is scheduled");
        clock.advance(SHOWN_PICTURE_DELAY);
        assert_eq!(covered.generation() != back, reads == 1, "and it starts");
        let again = covered.starts_reading();
        covered.picture_arrives(again);
        assert_eq!(covered.color(), Some(HERO));

        let plain = Covered::reporting(r##"{"color":"#1a2081"}"##);
        plain.opens_history();
        let others = clock.waiting();
        assert!(plain.world.app.back_from_internal_page(&plain.tab));
        assert!(!plain.has_picture(), "a page without a picture gets none");
        assert_eq!(clock.waiting(), others, "and no read");
    }

    #[test]
    fn a_picture_reported_under_an_internal_page_waits_until_the_page_comes_back() {
        for (first, late, waits) in [
            (r##"{"color":"#445566"}"##, PICTURE, true),
            (PICTURE, PICTURE, true),
            (PICTURE, r##"{"color":"#445566"}"##, false),
        ] {
            let covered = Covered::reporting(first);
            let clock = crate::held_clock_tests::HeldClock::start();
            covered.opens_history();
            covered.world.app.note_page_theme(covered.page, late);
            assert!(!covered.has_picture(), "{first} then {late}");
            let under = covered.starts_reading();
            covered.picture_arrives(under);
            assert_ne!(covered.color(), Some(HERO), "{first} then {late}");
            let others = clock.waiting();
            assert!(covered.world.app.back_from_internal_page(&covered.tab));
            assert_eq!(covered.has_picture(), waits, "{first} then {late}");
            let reads = usize::from(waits && AppCoordinator::USES_PAGE_SCRIPT_TINT);
            assert_eq!(clock.waiting(), others + reads, "{first} then {late}");
        }
    }

    #[test]
    fn an_old_read_never_ends_the_one_running_now() {
        let mut theme = PageTheme {
            picture_reading: Some(2),
            ..PageTheme::default()
        };
        assert!(!theme.finish_reading(1));
        assert_eq!(theme.picture_reading, Some(2));
        assert!(theme.finish_reading(2));
        assert_eq!(theme.picture_reading, None);
    }

    #[test]
    fn leaving_a_page_drops_its_picture_and_its_stale_mark() {
        let world = crate::tab_lifecycle::tests::World::new(1);
        let tab = world.hidden[0].clone();
        let mut bridge = world.app.bridge.lock();
        let theme = &mut bridge.runtime_mut(&tab).engine.theme;
        theme.stale = true;
        theme.picture_shown = true;
        theme.picture_aside = true;
        let before = theme.picture;
        bridge.leave_page_theme(&tab);
        let theme = &bridge.tab_runtime[&tab].engine.theme;
        assert!(!theme.stale && !theme.picture_shown && !theme.picture_aside);
        assert_ne!(theme.picture, before);
    }

    #[test]
    fn a_uniform_picture_at_the_top_gives_its_colour_as_discord_does_in_dia() {
        let frame = strip(400, 40, 200.0, |_, _| [0x03, 0x04, 0x1f]);
        assert_eq!(
            top_band_picture_color(&frame),
            Some(RgbaColor::hex(0x03041f))
        );
    }

    fn five_points(points: [u32; 5]) -> CaptureFrame {
        strip(401, 4, 401.0, move |x, _| {
            let point = points[(x as usize + 50) / 100];
            [(point >> 16) as u8, (point >> 8) as u8, point as u8]
        })
    }

    #[test]
    fn the_discord_hero_as_measured_gives_the_colour_dia_shows() {
        let wide = five_points([0x000002, 0x01010f, 0x02021e, 0x050632, 0x090a3a]);
        assert_eq!(
            top_band_picture_color(&wide),
            Some(RgbaColor::hex(0x03041f))
        );
        for narrower in [
            [0x000003, 0x010111, 0x03021f, 0x05062f, 0x080b3b],
            [0x000001, 0x000108, 0x010112, 0x030425, 0x05062f],
            [0x000002, 0x01010b, 0x010112, 0x030320, 0x05062d],
        ] {
            assert!(top_band_picture_color(&five_points(narrower)).is_some());
        }
    }

    #[test]
    fn a_visible_change_across_the_width_is_not_uniform() {
        for points in [
            [0x000000, 0x080808, 0x101010, 0x181818, 0x202020],
            [0x000000, 0x000020, 0x000040, 0x000060, 0x000080],
            [0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xdddddd],
            [0x600000, 0x600000, 0x003000, 0x003000, 0x003000],
        ] {
            assert_eq!(top_band_picture_color(&five_points(points)), None);
        }
    }

    #[test]
    fn the_row_one_point_down_is_read_at_any_scale() {
        let frame = strip(400, 40, 200.0, |_, y| {
            if y == 2 { [10, 20, 30] } else { [200, 0, 0] }
        });
        assert_eq!(
            top_band_picture_color(&frame),
            Some(RgbaColor::rgb8(10, 20, 30))
        );
        let frame = strip(200, 40, 200.0, |_, y| {
            if y == 1 { [10, 20, 30] } else { [200, 0, 0] }
        });
        assert_eq!(
            top_band_picture_color(&frame),
            Some(RgbaColor::rgb8(10, 20, 30))
        );
    }

    #[test]
    fn small_grain_averages_out_but_a_gradient_across_the_width_is_not_uniform() {
        let grain = strip(400, 40, 200.0, |x, _| {
            if x % 2 == 0 {
                [20, 20, 20]
            } else {
                [26, 26, 26]
            }
        });
        assert_eq!(
            top_band_picture_color(&grain),
            Some(RgbaColor::rgb8(25, 25, 25))
        );
        let gradient = strip(400, 40, 200.0, |x, _| [(x * 255 / 399) as u8, 107, 107]);
        assert_eq!(top_band_picture_color(&gradient), None);
    }

    #[test]
    fn a_frame_missing_pixels_gives_nothing() {
        let mut frame = strip(400, 40, 200.0, |_, _| [1, 2, 3]);
        frame.bgra.truncate(10);
        assert_eq!(top_band_picture_color(&frame), None);
        let pointless = CaptureFrame {
            points_width: 0.0,
            ..strip(4, 4, 2.0, |_, _| [1, 2, 3])
        };
        assert_eq!(top_band_picture_color(&pointless), None);
    }
}
