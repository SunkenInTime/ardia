use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use ardia_state::model::Frame;
use ardia_state::window_fit::{Display, Rect, beside, fit_on_displays};
use ardia_state::windows::{BrowserWindow, WindowKind};
use ardia_state::{Action, BrowserState, WindowId};
use gpui::{
    App, Bounds, Context, DisplayId, Pixels, Task, Window, WindowBounds, WindowOptions, point, px,
    size,
};

use crate::host::{Opening, UiHost};
use crate::window::browser_window::BrowserWindowView;

pub const APP_SAVES_FRAMES: bool = ardia_state::platform::PlatformProfile::current()
    .capabilities
    .app_saves_frames();
const SAVE_DEBOUNCE: Duration = Duration::from_millis(250);

type Unsaved = (Arc<dyn UiHost>, (Frame, bool));

crate::window::forget::window_state! {
    static UNSAVED: HashMap<WindowId, Unsaved>;
}

pub fn place_like_last(
    host: &Arc<dyn UiHost>,
    state: &BrowserState,
    window: &mut Arc<BrowserWindow>,
) {
    let only_main = window.kind == WindowKind::Main
        && state
            .windows
            .values()
            .all(|other| other.id == window.id || other.kind != WindowKind::Main);
    if !only_main || window.frame.is_some() {
        return;
    }
    let Some(last) = state.last_window_placement() else {
        return;
    };
    let window = Arc::make_mut(window);
    window.frame = Some(last.frame);
    window.maximized = last.maximized;
    note(host, &window.id, (last.frame, last.maximized));
}

fn open_frames(cx: &mut App) -> Vec<Rect> {
    let windows = cx.windows().into_iter();
    let browsers = windows.filter_map(|window| window.downcast::<BrowserWindowView>());
    browsers
        .filter_map(|browser| {
            let bounds = browser.update(cx, |_, window, _| window.window_bounds());
            match bounds.ok()? {
                WindowBounds::Windowed(bounds) => Some(fit_rect(bounds)),
                _ => None,
            }
        })
        .collect()
}

pub fn restore(
    options: &mut WindowOptions,
    saved: &BrowserWindow,
    opening: Opening,
    cx: &mut App,
) -> Option<Frame> {
    let Some(WindowBounds::Windowed(mut bounds)) = options.window_bounds else {
        return None;
    };
    let mut aside = None;
    let has_frame = saved.frame.as_ref().is_some_and(Frame::is_valid);
    let wayland = cx.compositor_name() == super::WAYLAND_COMPOSITOR;
    let may_step_aside = opening == Opening::New && !saved.maximized && !wayland;
    if has_frame && wayland {
        bounds.origin = Default::default();
    } else if has_frame || may_step_aside {
        let (ids, shapes): (Vec<_>, Vec<_>) = cx
            .displays()
            .into_iter()
            .flat_map(|display| {
                let id = display.id();
                display
                    .monitor_bounds()
                    .into_iter()
                    .map(move |(monitor, visible)| {
                        (
                            id,
                            Display {
                                bounds: fit_rect(monitor),
                                visible: fit_rect(visible),
                            },
                        )
                    })
            })
            .unzip();
        let primary = cx.primary_display().map(|primary| primary.id());
        let primary = ids.iter().position(|id| Some(*id) == primary);
        let asked = fit_rect(bounds);
        let named = match opening {
            Opening::ExactPlace(Some(display)) => ids.iter().position(|id| *id == display),
            _ => None,
        };
        let among = named.map_or(0..shapes.len(), |at| at..at + 1);
        let first = among.start;
        if let Some((index, mut fitted)) = fit_on_displays(asked, &shapes[among], primary) {
            let index = first + index;
            if matches!(opening, Opening::ExactPlace(_))
                && asked.overlap(shapes[index].bounds) > 0.0
            {
                fitted = asked;
            }
            let spot = if may_step_aside {
                beside(fitted, &open_frames(cx), shapes[index].visible)
            } else {
                fitted
            };
            if has_frame || spot != fitted {
                bounds = pixel_bounds(spot);
                options.display_id = Some(ids[index]);
                options.restore_position = true;
            }
            aside = (spot != fitted).then(|| Frame::new(spot.x, spot.y, spot.w, spot.h));
        }
    }
    options.window_bounds = Some(if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    });
    aside
}

pub fn fit_to_displays(options: &mut WindowOptions, cx: &App) {
    let displays: Vec<(DisplayId, Display)> = cx
        .displays()
        .into_iter()
        .flat_map(|display| {
            let id = display.id();
            display
                .monitor_bounds()
                .into_iter()
                .map(move |(monitor, visible)| {
                    (
                        id,
                        Display {
                            bounds: fit_rect(monitor),
                            visible: fit_rect(visible),
                        },
                    )
                })
        })
        .collect();
    fit_among(
        options,
        &displays,
        cx.primary_display().map(|primary| primary.id()),
    );
}

fn fit_among(
    options: &mut WindowOptions,
    displays: &[(DisplayId, Display)],
    primary: Option<DisplayId>,
) {
    let Some(WindowBounds::Windowed(bounds)) = options.window_bounds else {
        return;
    };
    let shapes: Vec<Display> = displays.iter().map(|(_, shape)| *shape).collect();
    let primary = displays.iter().position(|(id, _)| Some(*id) == primary);
    if let Some((index, fitted)) = fit_on_displays(fit_rect(bounds), &shapes, primary) {
        options.window_bounds = Some(WindowBounds::Windowed(pixel_bounds(fitted)));
        options.display_id = Some(displays[index].0);
        options.restore_position = true;
    }
}

fn fit_rect(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        x: f32::from(bounds.origin.x).into(),
        y: f32::from(bounds.origin.y).into(),
        w: f32::from(bounds.size.width).into(),
        h: f32::from(bounds.size.height).into(),
    }
}

fn pixel_bounds(rect: Rect) -> Bounds<Pixels> {
    Bounds::new(
        point(px(rect.x as f32), px(rect.y as f32)),
        size(px(rect.w as f32), px(rect.h as f32)),
    )
}

pub fn placement(bounds: WindowBounds) -> Option<(Frame, bool)> {
    let (bounds, maximized) = match bounds {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) => (bounds, true),
        WindowBounds::Fullscreen(_) => return None,
    };
    let frame = Frame::new(
        bounds.origin.x.into(),
        bounds.origin.y.into(),
        bounds.size.width.into(),
        bounds.size.height.into(),
    );
    Some((frame, maximized))
}

fn observed_placement(
    bounds: WindowBounds,
    last: Option<(Frame, bool)>,
    x11: bool,
) -> Option<(Frame, bool)> {
    match bounds {
        WindowBounds::Fullscreen(normal) if x11 && matches!(last, Some((_, false))) => {
            placement(WindowBounds::Windowed(normal))
        }
        _ => placement(bounds),
    }
}

fn note_change(
    host: &Arc<dyn UiHost>,
    id: &WindowId,
    last: &Cell<Option<(Frame, bool)>>,
    bounds: WindowBounds,
    x11: bool,
) -> bool {
    let Some(placed) = observed_placement(bounds, last.get(), x11) else {
        return false;
    };
    if last.replace(Some(placed)) == Some(placed) {
        return false;
    }
    note(host, id, placed);
    true
}

#[derive(Default)]
struct Observation {
    last: Cell<Option<(Frame, bool)>>,
    pending: Cell<Option<(Bounds<Pixels>, WindowBounds)>>,
}

impl Observation {
    fn observe(&self, host: &Arc<dyn UiHost>, id: &WindowId, window: &Window, x11: bool) -> bool {
        let bounds = window.window_bounds();
        let geometry_changed = x11 && {
            let geometry = (window.bounds(), bounds);
            self.pending.replace(Some(geometry)) != Some(geometry)
        };
        let changed = window.is_visible() && note_change(host, id, &self.last, bounds, x11);
        changed || geometry_changed
    }
}

pub fn watch(
    host: Arc<dyn UiHost>,
    id: WindowId,
    window: &mut Window,
    cx: &mut Context<BrowserWindowView>,
) {
    let mut timer: Option<Task<()>> = None;
    let observation = Rc::new(Observation::default());
    observation.last.set(placement(window.window_bounds()));
    let x11 = cx.compositor_name() == super::X11_COMPOSITOR;
    cx.observe_window_bounds(window, move |_, window, cx| {
        if !observation.observe(&host, &id, window, x11) {
            return;
        }
        drop(timer.replace(schedule_save(
            Arc::clone(&host),
            id.clone(),
            Rc::clone(&observation),
            x11,
            window,
            cx,
        )));
    })
    .detach();
}

fn schedule_save(
    host: Arc<dyn UiHost>,
    id: WindowId,
    observation: Rc<Observation>,
    x11: bool,
    window: &mut Window,
    cx: &mut Context<BrowserWindowView>,
) -> Task<()> {
    cx.spawn_in(window, async move |view, cx| {
        cx.background_executor().timer(SAVE_DEBOUNCE).await;
        if x11 {
            observation.pending.take();
            let _ = view.update_in(cx, |_, window, _| {
                window.confirm_window_bounds();
                if window.is_visible() {
                    note_change(&host, &id, &observation.last, window.window_bounds(), true);
                }
            });
        }
        flush(&id);
    })
}

pub fn note(host: &Arc<dyn UiHost>, id: &WindowId, placed: (Frame, bool)) {
    UNSAVED.with(|unsaved| {
        unsaved
            .borrow_mut()
            .insert(id.clone(), (Arc::clone(host), placed));
    });
}

pub fn flush(id: &WindowId) -> bool {
    let Some((host, (frame, maximized))) = UNSAVED.with(|unsaved| unsaved.borrow_mut().remove(id))
    else {
        return false;
    };
    host.dispatch(Action::SetWindowFrame {
        window: id.clone(),
        frame: Some(frame),
        maximized,
        fitted: false,
    });
    true
}

pub fn flush_all() {
    let ids: Vec<WindowId> = UNSAVED.with(|unsaved| unsaved.borrow().keys().cloned().collect());
    for id in ids {
        flush(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_state::ProfileId;
    use gpui::TestAppContext;

    fn bounds() -> Bounds<gpui::Pixels> {
        Bounds::new(point(px(40.), px(60.)), size(px(1100.), px(700.)))
    }

    #[test]
    fn a_maximized_window_saves_the_frame_it_restores_to() {
        let frame = Frame::new(40.0, 60.0, 1100.0, 700.0);
        assert_eq!(
            placement(WindowBounds::Maximized(bounds())),
            Some((frame, true))
        );
        assert_eq!(
            placement(WindowBounds::Windowed(bounds())),
            Some((frame, false))
        );
        assert_eq!(placement(WindowBounds::Fullscreen(bounds())), None);
    }

    #[test]
    fn fullscreen_corrects_an_early_x11_resize_and_preserves_a_previous_maximize() {
        let fullscreen = WindowBounds::Fullscreen(bounds());
        let early = Frame::new(0., 0., 1920., 1080.);
        assert_eq!(
            observed_placement(fullscreen, Some((early, false)), true),
            placement(WindowBounds::Windowed(bounds()))
        );
        assert_eq!(
            observed_placement(fullscreen, Some((early, true)), true),
            None
        );
        assert_eq!(
            observed_placement(fullscreen, Some((early, false)), false),
            None
        );
    }

    #[gpui::test]
    fn a_window_saved_maximized_opens_maximized_on_its_display(cx: &mut TestAppContext) {
        let mut saved = BrowserWindow::new(
            WindowId::from("w"),
            WindowKind::Main,
            ProfileId::default_profile(),
            0,
        );

        let mut options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds())),
            ..WindowOptions::default()
        };
        cx.update(|cx| {
            for frame in [None, Some(Frame::default())] {
                saved.frame = frame;
                restore(&mut options, &saved, Opening::Restored, cx);
                assert!(!options.restore_position);
            }
            saved.frame = placement(WindowBounds::Windowed(bounds())).map(|(frame, _)| frame);
            saved.maximized = true;
            restore(&mut options, &saved, Opening::Restored, cx);
            assert!(options.restore_position);
            assert_eq!(
                options.display_id,
                cx.primary_display().map(|display| display.id())
            );
        });
        assert_eq!(
            options.window_bounds,
            Some(WindowBounds::Maximized(bounds()))
        );
    }

    #[gpui::test]
    fn a_window_saved_on_an_unplugged_monitor_opens_on_a_connected_one(cx: &mut TestAppContext) {
        let gone = Bounds::new(point(px(2400.), px(300.)), size(px(1100.), px(700.)));
        let mut saved = BrowserWindow::new(
            WindowId::from("w"),
            WindowKind::Main,
            ProfileId::default_profile(),
            0,
        );
        saved.frame = placement(WindowBounds::Windowed(gone)).map(|(frame, _)| frame);
        for maximized in [false, true] {
            saved.maximized = maximized;
            let mut options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gone)),
                ..WindowOptions::default()
            };
            cx.update(|cx| {
                restore(&mut options, &saved, Opening::Restored, cx);
                assert!(options.restore_position);
                let primary = cx.primary_display().expect("a display");
                assert_eq!(options.display_id, Some(primary.id()));
                let placed = options.window_bounds.expect("placed").get_bounds();
                let screen = primary.visible_bounds();
                assert!(
                    placed.origin.x >= screen.origin.x
                        && placed.origin.y >= screen.origin.y
                        && placed.bottom_right().x <= screen.bottom_right().x
                        && placed.bottom_right().y <= screen.bottom_right().y,
                    "{placed:?}"
                );
                assert_eq!(placed.size, gone.size);
            });
            assert_eq!(
                matches!(options.window_bounds, Some(WindowBounds::Maximized(_))),
                maximized
            );
        }
    }

    #[test]
    fn a_saved_frame_picks_its_monitor_from_its_coordinates() {
        let screen = |x| {
            let bounds = fit_rect(Bounds::new(
                point(px(x), px(0.)),
                size(px(1920.), px(1080.)),
            ));
            Display {
                bounds,
                visible: bounds,
            }
        };
        let [left, right] = [1, 2].map(DisplayId::new);
        let displays = [(left, screen(0.)), (right, screen(1920.))];
        for (x, display) in [(100., left), (2400., right)] {
            let frame = Bounds::new(point(px(x), px(80.)), size(px(1000.), px(700.)));
            let mut options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(frame)),
                ..WindowOptions::default()
            };
            fit_among(&mut options, &displays, Some(left));
            assert_eq!(options.display_id, Some(display));
            assert_eq!(options.window_bounds, Some(WindowBounds::Windowed(frame)));
        }
    }

    #[gpui::test]
    fn settings_reopened_on_a_screen_below_its_minimum_size_still_fits(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let screen = cx.primary_display().unwrap().visible_bounds().size;
            let minimum = [
                f32::from(screen.width) + 40.0,
                f32::from(screen.height) + 40.0,
            ];
            let options = crate::utility_options(
                crate::window::WindowClass::Settings,
                "Settings",
                crate::UtilityPlacement {
                    origin: Some([0.0, 0.0]),
                    size: minimum,
                    shown: true,
                },
                minimum,
                true,
                cx,
            );
            assert_eq!(options.window_bounds.unwrap().get_bounds().size, screen);
            assert_eq!(options.window_min_size, Some(screen));
        });
    }

    #[gpui::test]
    fn the_last_resize_survives_a_restart_even_when_quitting_immediately(cx: &mut TestAppContext) {
        if !APP_SAVES_FRAMES {
            return;
        }
        let mut browser = crate::tests::support::Browser::open(cx);
        for (quit_now, width) in [(false, 1064.), (true, 1136.)] {
            let wanted = size(px(width), px(684.));
            for dimensions in [size(px(1024.), px(650.)), wanted] {
                cx.simulate_window_resize(browser.handle.into(), dimensions);
                cx.run_until_parked();
            }
            if quit_now {
                flush_all();
            } else {
                cx.executor().advance_clock(SAVE_DEBOUNCE);
                cx.run_until_parked();
            }
            browser = browser.reopened(cx);
            let reopened = browser.update(cx, |_, window, _| window.bounds().size);
            assert_eq!(reopened, wanted);
            assert!(!flush(&browser.window));
        }
    }

    #[gpui::test]
    fn a_confirmed_restore_replaces_the_pending_frame_before_flush(cx: &mut TestAppContext) {
        let browser = crate::tests::support::Browser::open(cx);
        let host: Arc<dyn UiHost> = browser.host.clone();
        let pending = WindowBounds::Windowed(bounds());
        let live = browser.update(cx, |_, window, _| WindowBounds::Windowed(window.bounds()));
        assert_ne!(pending, live);
        for (x11, initial) in [(false, pending), (true, pending), (true, live)] {
            let observation = Rc::new(Observation::default());
            cx.simulate_unconfirmed_window_bounds(browser.handle.into(), initial);
            let _timer = browser.update(cx, |_, window, cx| {
                let observed = window.window_bounds();
                assert_eq!(observed, initial);
                assert!(observation.observe(&host, &browser.window, window, x11));
                assert!(!observation.observe(&host, &browser.window, window, x11));
                schedule_save(
                    Arc::clone(&host),
                    browser.window.clone(),
                    Rc::clone(&observation),
                    x11,
                    window,
                    cx,
                )
            });
            cx.run_until_parked();
            cx.executor().advance_clock(SAVE_DEBOUNCE);
            cx.run_until_parked();
            assert!(!flush(&browser.window));
            let expected = placement(if x11 { live } else { pending }).expect("windowed");
            let state = browser.state();
            let saved = state.window(browser.window.as_str()).expect("open");
            assert_eq!(
                (saved.frame, saved.maximized),
                (Some(expected.0), expected.1)
            );
            assert_eq!(observation.last.get(), Some(expected));
            browser.update(cx, |_, window, _| {
                assert_eq!(
                    observation.observe(&host, &browser.window, window, x11),
                    x11
                );
            });
        }
    }

    #[gpui::test]
    fn a_window_closed_before_the_delay_still_saves_its_frame(cx: &mut TestAppContext) {
        let browser = crate::tests::support::Browser::open(cx);
        let host: Arc<dyn UiHost> = browser.host.clone();
        let frame = Frame::new(40.0, 60.0, 1100.0, 700.0);
        note(&host, &browser.window, (frame, true));
        assert!(flush(&browser.window));
        let state = browser.state();
        let saved = state.window(browser.window.as_str()).expect("open");
        assert_eq!((saved.frame, saved.maximized), (Some(frame), true));
        assert!(!flush(&browser.window));
    }

    #[gpui::test]
    fn a_fresh_window_opens_like_the_last_one_that_closed(cx: &mut TestAppContext) {
        let browser = crate::tests::support::Browser::open(cx);
        let host: Arc<dyn UiHost> = browser.host.clone();
        let frame = Frame::new(40.0, 60.0, 1100.0, 700.0);
        note(&host, &browser.window, (frame, true));
        assert!(flush(&browser.window));
        host.dispatch(Action::CloseWindow {
            window: browser.window,
        });
        let open = || {
            host.dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            });
            let state = host.store().snapshot();
            let id = state.window_order.last().expect("open").clone();
            let mut window = Arc::clone(state.window(id.as_str()).expect("open"));
            place_like_last(&host, &state, &mut window);
            window
        };
        let fresh = open();
        assert_eq!((fresh.frame, fresh.maximized), (Some(frame), true));
        assert!(flush(&fresh.id));
        let state = host.store().snapshot();
        let saved = state.window(fresh.id.as_str()).expect("open");
        assert_eq!((saved.frame, saved.maximized), (Some(frame), true));
        let second = open();
        assert_eq!((second.frame, second.maximized), (None, false));
    }

    fn show(
        host: &Arc<dyn UiHost>,
        id: &WindowId,
        first_opening: bool,
        cx: &mut TestAppContext,
    ) -> gpui::AnyWindowHandle {
        let target = crate::OpenWindowTarget {
            window_id: id.clone(),
            opening: if first_opening {
                Opening::New
            } else {
                Opening::Restored
            },
            ..Default::default()
        };
        let opened = cx.update(|cx| crate::open_browser_window(Arc::clone(host), target, cx));
        cx.run_until_parked();
        opened.expect("the window opens")
    }

    fn open(
        browser: &crate::tests::support::Browser,
        kind: WindowKind,
        first_opening: bool,
        cx: &mut TestAppContext,
    ) -> (WindowId, gpui::AnyWindowHandle) {
        let page = Some("https://example.com/second");
        let id = browser.host.open_window(kind, page).expect("a window");
        let host: Arc<dyn UiHost> = browser.host.clone();
        let handle = show(&host, &id, first_opening, cx);
        (id, handle)
    }

    fn origin(handle: gpui::AnyWindowHandle, cx: &mut TestAppContext) -> (f32, f32) {
        let bounds = handle
            .update(cx, |_, window, _| window.window_bounds().get_bounds())
            .expect("the window is open");
        (bounds.origin.x.into(), bounds.origin.y.into())
    }

    #[gpui::test]
    fn windows_a_person_opens_never_cover_each_other_exactly(cx: &mut TestAppContext) {
        if !APP_SAVES_FRAMES {
            return;
        }
        let browser = crate::tests::support::Browser::open(cx);
        let (x, y) = origin(browser.handle.into(), cx);
        for (step, kind) in [
            (28., WindowKind::Main),
            (56., WindowKind::Incognito),
            (84., WindowKind::Incognito),
            (112., WindowKind::Main),
        ] {
            let (id, handle) = open(&browser, kind, true, cx);
            assert_eq!(origin(handle, cx), (x + step, y + step), "{kind:?}");
            assert!(flush(&id));
            let state = browser.state();
            let saved = state.window(id.as_str()).and_then(|w| w.frame);
            let saved = saved.expect("the new place is saved");
            assert_eq!(
                (saved.x, saved.y),
                (f64::from(x + step), f64::from(y + step))
            );
        }
    }

    #[gpui::test]
    fn a_window_given_a_place_opens_there_even_partly_off_the_screen(cx: &mut TestAppContext) {
        if !APP_SAVES_FRAMES {
            return;
        }
        let browser = crate::tests::support::Browser::open(cx);
        let host: Arc<dyn UiHost> = browser.host.clone();
        let screen = cx.update(|cx| cx.primary_display().expect("a display").bounds());
        let right = f32::from(screen.size.width);
        let bottom = f32::from(screen.size.height);
        for (x, y) in [
            (-100., 80.),
            (40., -30.),
            (right - 500., 80.),
            (40., bottom - 300.),
        ] {
            for (opening, moves) in [
                (Opening::ExactPlace(None), false),
                (Opening::Restored, true),
            ] {
                let id = browser.host.open_window(WindowKind::Main, None);
                let id = id.expect("a window");
                browser.host.dispatch(Action::SetWindowFrame {
                    window: id.clone(),
                    frame: Some(Frame::new(x.into(), y.into(), 900.0, 500.0)),
                    maximized: false,
                    fitted: false,
                });
                let target = crate::OpenWindowTarget {
                    window_id: id,
                    opening,
                    ..Default::default()
                };
                let opened =
                    cx.update(|cx| crate::open_browser_window(Arc::clone(&host), target, cx));
                let place = origin(opened.expect("the window opens"), cx);
                assert_eq!(place != (x, y), moves, "{x},{y} {opening:?}: {place:?}");
            }
        }
    }

    #[gpui::test]
    fn a_window_given_a_screen_opens_on_it_where_screens_of_two_scales_overlap(
        cx: &mut TestAppContext,
    ) {
        let first = cx.update(|cx| cx.primary_display().expect("a display").id());
        let second = DisplayId::new(65537);
        let doubled = Bounds::new(point(px(960.), px(0.)), size(px(1920.), px(1080.)));
        cx.simulate_display_beside(second, doubled);
        for (x, opening, screen) in [
            (1000., Opening::ExactPlace(Some(second)), second),
            (900., Opening::ExactPlace(Some(second)), second),
            (1000., Opening::ExactPlace(Some(first)), first),
            (1000., Opening::ExactPlace(None), first),
            (1000., Opening::ExactPlace(Some(DisplayId::new(9))), first),
        ] {
            let asked = Bounds::new(point(px(x), px(100.)), size(px(600.), px(500.)));
            let mut saved = BrowserWindow::new(
                WindowId::from("w"),
                WindowKind::Main,
                ProfileId::default_profile(),
                0,
            );
            saved.frame = placement(WindowBounds::Windowed(asked)).map(|(frame, _)| frame);
            let mut options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(asked)),
                ..WindowOptions::default()
            };
            cx.update(|cx| restore(&mut options, &saved, opening, cx));
            assert_eq!(options.display_id, Some(screen), "{x} {opening:?}");
            assert_eq!(options.window_bounds, Some(WindowBounds::Windowed(asked)));
        }
    }

    #[gpui::test]
    fn windows_the_app_puts_back_open_exactly_where_they_were(cx: &mut TestAppContext) {
        let browser = crate::tests::support::Browser::open(cx);
        let place = origin(browser.handle.into(), cx);
        let (id, handle) = open(&browser, WindowKind::Main, false, cx);
        assert_eq!(origin(handle, cx), place);
        assert!(!flush(&id));
    }

    #[gpui::test]
    fn a_maximized_window_neither_steps_aside_nor_counts(cx: &mut TestAppContext) {
        if !APP_SAVES_FRAMES {
            return;
        }
        let browser = crate::tests::support::Browser::open(cx);
        let live = browser.update(cx, |_, window, _| window.bounds());
        let mut saved = BrowserWindow::new(
            WindowId::from("w"),
            WindowKind::Main,
            ProfileId::default_profile(),
            0,
        );
        saved.frame = placement(WindowBounds::Windowed(live)).map(|(frame, _)| frame);
        let aside = |saved: &BrowserWindow, cx: &mut TestAppContext| {
            let mut options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(live)),
                ..WindowOptions::default()
            };
            cx.update(|cx| restore(&mut options, saved, Opening::New, cx))
        };
        assert!(aside(&saved, cx).is_some());
        saved.maximized = true;
        assert_eq!(aside(&saved, cx), None);
        saved.maximized = false;
        for covering in [
            WindowBounds::Maximized(live),
            WindowBounds::Fullscreen(live),
        ] {
            cx.simulate_unconfirmed_window_bounds(browser.handle.into(), covering);
            assert_eq!(aside(&saved, cx), None);
        }
    }

    #[gpui::test]
    fn a_window_closed_and_reopened_ten_times_stays_in_its_place(cx: &mut TestAppContext) {
        if !APP_SAVES_FRAMES {
            return;
        }
        let browser = crate::tests::support::Browser::open(cx);
        let host: Arc<dyn UiHost> = browser.host.clone();
        let (mut id, mut handle) = open(&browser, WindowKind::Main, true, cx);
        let place = origin(handle, cx);
        assert_ne!(place, origin(browser.handle.into(), cx));
        for round in 0..10 {
            flush(&id);
            host.dispatch(Action::CloseWindow { window: id.clone() });
            let _ = handle.update(cx, |_, window, _| window.remove_window());
            cx.run_until_parked();
            host.dispatch(Action::ReopenClosed { window: None });
            id = browser.state().window_order.last().expect("open").clone();
            assert_ne!(id, browser.window, "round {round}");
            handle = show(&host, &id, true, cx);
            assert_eq!(origin(handle, cx), place, "round {round}");
        }
    }
}
