use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use ardia_engine::NativeWindowHandle;
use ardia_fs::durable;
use ardia_state::WindowId;
use ardia_state::model::Frame;
use ardia_state::windows::WindowKind;
use ardia_ui::window::saved_frame;
pub use ardia_ui::window::saved_frame::flush;
use ardia_ui::{UtilityPlacement, UtilityWindowKind};
use gpui::{App, AppContext as _, Context, Task, Window};
use serde_json::{Map, Value};

use crate::window_frames::{
    AUX_FRAME_SAVE_DELAY, FrameSink, Placement, aux_frame_key, aux_keeps_saved_size, aux_sizes,
    interface_size,
};

const PLACES_FILE: &str = "window-places.json";

#[derive(Default)]
struct Places {
    saved: Option<Map<String, Value>>,
    unsaved: BTreeMap<&'static str, Frame>,
}

thread_local! {
    static PLACES: RefCell<HashMap<PathBuf, Places>> = RefCell::default();
}

impl Places {
    fn saved(&mut self, path: &Path) -> Option<&mut Map<String, Value>> {
        if self.saved.is_none() {
            self.saved = match std::fs::read(path) {
                Ok(bytes) => Some(serde_json::from_slice(&bytes).unwrap_or_default()),
                Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => Some(Map::new()),
                Err(problem) => {
                    log::warn!("couldn't read the saved window places: {problem}");
                    None
                }
            };
        }
        self.saved.as_mut()
    }

    fn frame(&mut self, path: &Path, key: &str) -> Option<Frame> {
        if let Some(frame) = self.unsaved.get(key) {
            return Some(*frame);
        }
        let entry = self.saved(path)?.get(key)?.clone();
        serde_json::from_value(entry).ok().filter(Frame::is_valid)
    }

    fn flush(&mut self, path: &Path) {
        if self.unsaved.is_empty() {
            return;
        }
        let unsaved = std::mem::take(&mut self.unsaved);
        let Some(saved) = self.saved(path) else {
            self.unsaved = unsaved;
            return;
        };
        for (key, frame) in unsaved {
            saved.insert(key.to_owned(), serde_json::json!(frame));
        }
        let bytes = serde_json::json!(saved).to_string().into_bytes();
        durable::save_later(path.to_owned(), bytes, durable::Options::PLAIN);
    }
}

fn flush_utilities() {
    PLACES.with_borrow_mut(|folders| {
        for (path, places) in folders {
            places.flush(path);
        }
    });
}

pub fn flush_all() {
    saved_frame::flush_all();
    flush_utilities();
}

pub fn saved_utility_placement(
    kind: UtilityWindowKind,
    data_dir: Option<&Path>,
    app_places: bool,
    cx: &App,
) -> Option<UtilityPlacement> {
    let (design, minimum) = aux_sizes(kind)?;
    let saved = aux_frame_key(kind).zip(data_dir).and_then(|(key, dir)| {
        let path = dir.join(PLACES_FILE);
        PLACES.with_borrow_mut(|folders| {
            let places = folders.entry(path.clone()).or_default();
            places.frame(&path, key)
        })
    });
    let (content, scale) = match saved {
        Some(frame) if aux_keeps_saved_size(kind) => (
            [
                (frame.width as f32).max(minimum[0]),
                (frame.height as f32).max(minimum[1]),
            ],
            1.0,
        ),
        _ if app_places => (design, ardia_ui::scale::current()),
        _ => return None,
    };
    let origin = saved
        .filter(|_| app_places)
        .map(|frame| [frame.x as f32, frame.y as f32]);
    let visible = cx
        .primary_display()
        .filter(|_| origin.is_none())
        .map(|display| {
            let size = display.visible_bounds().size;
            [size.width.into(), size.height.into()]
        });
    let [width, height] = interface_size(content, scale, visible);
    Some(UtilityPlacement {
        origin,
        size: [width as f32, height as f32],
        shown: true,
    })
}

pub fn remember_utility_frame(
    window: &mut Window,
    kind: UtilityWindowKind,
    data_dir: Option<&Path>,
    cx: &mut App,
) {
    if kind == UtilityWindowKind::PluginInspector {
        return;
    }
    let Some((key, dir)) = aux_frame_key(kind).zip(data_dir) else {
        return;
    };
    let path = dir.join(PLACES_FILE);
    let mut last = saved_frame::placement(window.window_bounds());
    cx.new(|cx: &mut Context<Option<Task<()>>>| {
        let lives_with_the_window = cx.entity();
        cx.on_release(|_, _| flush_utilities()).detach();
        cx.observe_window_bounds(window, move |save_later, window, cx| {
            let _ = &lives_with_the_window;
            if !window.is_visible() || window.is_fullscreen() {
                return;
            }
            let placed = saved_frame::placement(window.window_bounds());
            let Some((frame, false)) = placed else {
                return;
            };
            if std::mem::replace(&mut last, placed) == placed {
                return;
            }
            PLACES.with_borrow_mut(|folders| {
                let places = folders.entry(path.clone()).or_default();
                places.unsaved.insert(key, frame);
            });
            *save_later = Some(cx.spawn(async move |_, cx| {
                cx.background_executor().timer(AUX_FRAME_SAVE_DELAY).await;
                flush_utilities();
            }));
        })
        .detach();
        None
    });
}

pub fn place_utility(_handle: NativeWindowHandle, _kind: UtilityWindowKind, _focus: bool) -> bool {
    false
}

pub fn rescale_utility(
    _handle: NativeWindowHandle,
    _kind: UtilityWindowKind,
    _was: f32,
    _now: f32,
) {
}

pub fn utility_native(_window: &mut Window) -> Option<NativeWindowHandle> {
    None
}

pub fn place(_handle: NativeWindowHandle, _placement: &Placement<'_>) -> Option<[f64; 2]> {
    None
}

pub fn watch(
    _handle: NativeWindowHandle,
    _window: WindowId,
    _kind: WindowKind,
    _fit: Option<[f64; 2]>,
    _sink: FrameSink,
) {
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use ardia_engine::MockBrowserEngine;
    use ardia_state::ids::IdGen;
    use gpui::{AnyWindowHandle, Bounds, TestAppContext, WindowBounds, point, px, size};

    use super::*;
    use crate::{AppCoordinator, CoordinatorConfig};

    const SETTINGS: UtilityWindowKind = UtilityWindowKind::Settings;
    const IMPORT: UtilityWindowKind = UtilityWindowKind::Import;

    struct Blank;

    impl gpui::Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
            gpui::Empty
        }
    }

    fn window_at(
        kind: UtilityWindowKind,
        dir: &Path,
        [x, y, w, h]: [f32; 4],
        cx: &mut TestAppContext,
    ) -> AnyWindowHandle {
        let options = gpui::WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(x), px(y)),
                size(px(w - 1.0), px(h)),
            ))),
            ..Default::default()
        };
        let window: AnyWindowHandle = cx
            .update(|cx| {
                cx.open_window(options, |window, cx| {
                    remember_utility_frame(window, kind, Some(dir), cx);
                    cx.new(|_| Blank)
                })
            })
            .unwrap()
            .into();
        cx.simulate_window_resize(window, size(px(w), px(h)));
        window
    }

    fn saved(
        kind: UtilityWindowKind,
        dir: &Path,
        app_places: bool,
        cx: &mut TestAppContext,
    ) -> Option<UtilityPlacement> {
        cx.update(|cx| saved_utility_placement(kind, Some(dir), app_places, cx))
    }

    fn origin(kind: UtilityWindowKind, dir: &Path, cx: &mut TestAppContext) -> Option<[f32; 2]> {
        saved(kind, dir, true, cx).unwrap().origin
    }

    fn restart(dir: &Path) {
        flush_all();
        durable::try_now();
        assert!(durable::flush_path(
            &dir.join(PLACES_FILE),
            Duration::from_secs(20)
        ));
        PLACES.take();
    }

    #[gpui::test]
    fn settings_and_import_moved_while_the_disk_is_stuck_both_come_back(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let stuck = durable::refuse_writes_to(&dir.path().join(PLACES_FILE));
        window_at(SETTINGS, dir.path(), [40.0, 60.0, 1000.0, 700.0], cx);
        flush_utilities();
        window_at(IMPORT, dir.path(), [90.0, 80.0, 640.0, 600.0], cx);
        window_at(IMPORT, other.path(), [10.0, 20.0, 640.0, 600.0], cx);
        flush_utilities();
        drop(stuck);
        restart(dir.path());
        restart(other.path());

        let settings = saved(SETTINGS, dir.path(), true, cx).unwrap();
        assert_eq!(settings.origin, Some([40.0, 60.0]));
        assert_eq!(settings.size, [1000.0, 700.0]);
        assert_eq!(origin(IMPORT, dir.path(), cx), Some([90.0, 80.0]));
        assert_eq!(origin(IMPORT, other.path(), cx), Some([10.0, 20.0]));
        assert_eq!(origin(SETTINGS, other.path(), cx), None);
    }

    #[gpui::test]
    fn closing_the_window_or_waiting_saves_its_place(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let unsaved = || PLACES.with_borrow(|all| all.values().any(|p| !p.unsaved.is_empty()));
        let settings = window_at(SETTINGS, dir.path(), [40.0, 60.0, 1000.0, 700.0], cx);
        assert!(unsaved());
        settings
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert!(!unsaved());

        window_at(IMPORT, dir.path(), [90.0, 80.0, 640.0, 600.0], cx);
        assert!(unsaved());
        cx.executor().advance_clock(AUX_FRAME_SAVE_DELAY);
        cx.run_until_parked();
        assert!(!unsaved());
        restart(dir.path());
    }

    #[gpui::test]
    fn a_broken_entry_costs_only_itself(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(PLACES_FILE);
        let mut places = Map::new();
        let [settings, import] = [SETTINGS, IMPORT].map(|kind| aux_frame_key(kind).unwrap());
        places.insert(settings.into(), "broken".into());
        places.insert(
            import.into(),
            serde_json::json!(Frame::new(90.0, 80.0, 640.0, 600.0)),
        );
        places.insert("from a newer Ardia".into(), 1.into());
        std::fs::write(&path, Value::Object(places).to_string()).unwrap();

        assert_eq!(origin(SETTINGS, dir.path(), cx), None);
        assert_eq!(origin(IMPORT, dir.path(), cx), Some([90.0, 80.0]));
        window_at(SETTINGS, dir.path(), [40.0, 60.0, 1000.0, 700.0], cx);
        restart(dir.path());
        assert_eq!(origin(SETTINGS, dir.path(), cx), Some([40.0, 60.0]));
        assert_eq!(origin(IMPORT, dir.path(), cx), Some([90.0, 80.0]));
        let bytes = std::fs::read(&path).unwrap();
        let kept: Map<String, Value> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(kept["from a newer Ardia"], 1);
    }

    #[gpui::test]
    fn places_that_cannot_be_read_yet_are_not_overwritten(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(PLACES_FILE);
        std::fs::create_dir(&path).unwrap();
        window_at(SETTINGS, dir.path(), [40.0, 60.0, 1000.0, 700.0], cx);
        flush_utilities();
        assert!(!durable::is_pending(&path));

        std::fs::remove_dir(&path).unwrap();
        let import = serde_json::json!({
            aux_frame_key(IMPORT).unwrap(): Frame::new(90.0, 80.0, 640.0, 600.0)
        });
        std::fs::write(&path, import.to_string()).unwrap();
        restart(dir.path());
        assert_eq!(origin(SETTINGS, dir.path(), cx), Some([40.0, 60.0]));
        assert_eq!(origin(IMPORT, dir.path(), cx), Some([90.0, 80.0]));
    }

    #[gpui::test]
    fn a_move_reported_before_the_monitor_change_keeps_its_new_coordinates(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let window = window_at(SETTINGS, dir.path(), [2400.0, 80.0, 1000.0, 700.0], cx);
        let old_monitor = window
            .update(cx, |_, window, cx| window.display(cx).unwrap().bounds())
            .unwrap();
        assert!(old_monitor.right() < px(2400.0));
        restart(dir.path());
        assert_eq!(origin(SETTINGS, dir.path(), cx), Some([2400.0, 80.0]));
    }

    #[gpui::test]
    fn settings_saved_on_a_screen_that_is_gone_opens_on_one_that_is_there(cx: &mut TestAppContext) {
        let _scope = crate::control_scope::ControlScope::isolated();
        let dir = tempfile::tempdir().unwrap();
        cx.update(ardia_ui::bind_global_keybindings);
        window_at(SETTINGS, dir.path(), [5000.0, 100.0, 1000.0, 700.0], cx);
        restart(dir.path());
        let engine = MockBrowserEngine::started();
        engine.set_service_handler("ac_downloads_settings", |_, _| {
            Ok(serde_json::json!({ "folder": "/downloads" }))
        });
        let app = AppCoordinator::new(
            Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
                "window-places",
            ))),
            Arc::new(engine),
            CoordinatorConfig::default(),
        );
        let placement = saved(SETTINGS, dir.path(), true, cx);
        let window = cx
            .update(|cx| ardia_ui::open_settings_window_with_focus(app, placement, false, cx))
            .unwrap();
        let bounds = window.update(cx, |_, window, _| window.bounds()).unwrap();
        assert_eq!(
            bounds,
            Bounds::new(point(px(460.0), px(190.0)), size(px(1000.0), px(700.0)))
        );
    }

    #[gpui::test]
    fn where_the_app_cannot_place_windows_only_the_size_of_settings_comes_back(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(saved(SETTINGS, dir.path(), false, cx), None);
        window_at(SETTINGS, dir.path(), [40.0, 60.0, 3000.0, 300.0], cx);
        window_at(IMPORT, dir.path(), [90.0, 80.0, 640.0, 600.0], cx);
        let settings = saved(SETTINGS, dir.path(), false, cx).unwrap();
        assert_eq!(settings.origin, None);
        assert_eq!(settings.size, [1920.0, 480.0]);
        assert_eq!(saved(IMPORT, dir.path(), false, cx), None);
    }
}
