use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use ardia_state::model::Frame;
use ardia_state::window_fit::{Display, Rect, fit_on_displays};
use ardia_state::windows::{BrowserWindow, WindowKind};
use ardia_state::{Action, BrowserState, WindowId};
use gpui::{
    App, Bounds, Context, Pixels, Task, Window, WindowBounds, WindowOptions, point, px, size,
};

use crate::host::UiHost;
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

pub fn restore(options: &mut WindowOptions, saved: &BrowserWindow, cx: &App) {
    let Some(WindowBounds::Windowed(mut bounds)) = options.window_bounds else {
        return;
    };
    if saved.frame.is_some() {
        let displays = cx.displays();
        let (mut shapes, primary) = display_shapes(&displays, cx);
        use_workspace_origins(&mut shapes);
        if let Some((index, fitted)) = fit_on_displays(fit_rect(bounds), &shapes, primary) {
            bounds = pixel_bounds(fitted);
            options.display_id = Some(displays[index].id());
        }
    }
    options.window_bounds = Some(if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    });
}

pub(super) fn placement_for_drop(screen: Frame, cx: &App) -> Frame {
    let rect = Rect {
        x: screen.x,
        y: screen.y,
        w: screen.width,
        h: screen.height,
    };
    let (shapes, primary) = display_shapes(&cx.displays(), cx);
    let Some((_, fitted)) = fit_drop(rect, &shapes, primary) else {
        return screen;
    };
    Frame::new(fitted.x, fitted.y, fitted.w, fitted.h)
}

fn display_shapes(
    displays: &[Rc<dyn gpui::PlatformDisplay>],
    cx: &App,
) -> (Vec<Display>, Option<usize>) {
    let shapes = displays
        .iter()
        .map(|display| Display {
            bounds: fit_rect(display.bounds()),
            visible: fit_rect(display.visible_bounds()),
        })
        .collect();
    let primary = cx.primary_display().map(|primary| primary.id());
    let primary = displays
        .iter()
        .position(|display| Some(display.id()) == primary);
    (shapes, primary)
}

fn use_workspace_origins(displays: &mut [Display]) {
    for display in displays {
        display.visible.x = display.bounds.x;
        display.visible.y = display.bounds.y;
    }
}

fn fit_drop(frame: Rect, displays: &[Display], primary: Option<usize>) -> Option<(usize, Rect)> {
    let (index, mut fitted) = fit_on_displays(frame, displays, primary)?;
    let display = displays[index];
    fitted.x -= display.visible.x - display.bounds.x;
    fitted.y -= display.visible.y - display.bounds.y;
    Some((index, fitted))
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

fn placement(bounds: WindowBounds) -> Option<(Frame, bool)> {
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

pub fn watch(
    host: Arc<dyn UiHost>,
    id: WindowId,
    window: &mut Window,
    cx: &mut Context<BrowserWindowView>,
) {
    let mut timer: Option<Task<()>> = None;
    let mut last = placement(window.window_bounds());
    cx.observe_window_bounds(window, move |_, window, cx| {
        if !window.is_visible() {
            return;
        }
        let Some(placed) = placement(window.window_bounds()) else {
            return;
        };
        if last.replace(placed) == Some(placed) {
            return;
        }
        note(&host, &id, placed);
        let id = id.clone();
        let save_later = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            flush(&id);
        });
        drop(timer.replace(save_later));
    })
    .detach();
}

fn note(host: &Arc<dyn UiHost>, id: &WindowId, placed: (Frame, bool)) {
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

    #[test]
    fn a_drop_and_restore_apply_the_target_monitors_work_area_offset_once() {
        let screen = |x, y| Rect {
            x,
            y,
            w: 1600.,
            h: 1000.,
        };
        let primary = Display {
            bounds: screen(0., 0.),
            visible: screen(0., 0.),
        };
        for (x, y) in [(-1600., -100.), (1600., 50.)] {
            for (left, top, right, bottom) in [
                (0., 0., 0., 0.),
                (48., 0., 0., 0.),
                (0., 40., 0., 0.),
                (0., 0., 48., 40.),
                (24., 36., 0., 0.),
            ] {
                let target = Display {
                    bounds: screen(x, y),
                    visible: Rect {
                        x: x + left,
                        y: y + top,
                        w: 1600. - left - right,
                        h: 1000. - top - bottom,
                    },
                };
                let screens = [primary, target];
                let mut workspaces = screens;
                use_workspace_origins(&mut workspaces);
                for (dx, dy) in [(0., 0.), (5., 8.), (180., 120.)] {
                    let drop = Rect {
                        x: target.visible.x + dx,
                        y: target.visible.y + dy,
                        w: 1000.,
                        h: 700.,
                    };
                    let saved = Rect {
                        x: x + dx,
                        y: y + dy,
                        ..drop
                    };
                    assert_eq!(fit_drop(drop, &screens, Some(0)), Some((1, saved)));
                    assert_eq!(
                        fit_on_displays(saved, &workspaces, Some(0)),
                        Some((1, saved))
                    );
                }
            }
        }
        assert_eq!(fit_drop(screen(0., 0.), &[], None), None);
    }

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

    #[gpui::test]
    fn a_window_saved_maximized_opens_maximized_on_its_display(cx: &mut TestAppContext) {
        let mut saved = BrowserWindow::new(
            WindowId::from("w"),
            WindowKind::Main,
            ProfileId::default_profile(),
            0,
        );
        saved.frame = placement(WindowBounds::Windowed(bounds())).map(|(frame, _)| frame);
        saved.maximized = true;
        let mut options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds())),
            ..WindowOptions::default()
        };
        cx.update(|cx| {
            restore(&mut options, &saved, cx);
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
                restore(&mut options, &saved, cx);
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
}
