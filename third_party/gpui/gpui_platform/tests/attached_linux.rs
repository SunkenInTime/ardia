#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    if std::env::args().any(|arg| arg == linux_host::UNREACHABLE_DISPLAY_CHILD) {
        linux_host::refuse_the_unreachable_display();
        return;
    }
    if std::env::args().any(|arg| arg == linux_host::NO_RANDR_CHILD) {
        linux_host::repaint_without_randr();
        return;
    }
    linux_host::run();
}

#[cfg(target_os = "linux")]
mod linux_host {
    use gpui::{
        AppContext as _, Bounds, ContentMask, Context, Corners, DispatchEventResult, FileDropEvent,
        FocusHandle, Focusable as _, HitboxId, HoveredPage, Hsla, InteractiveElement as _,
        IntoElement, MouseButton, NativeView, NativeViewId, NativeViewInputStep, PaintNativeView,
        ParentElement as _, Pixels, Platform, PlatformInput, PlatformWindow, Point, Quad, Render,
        ScaledPixels, Scene, Styled as _, Window, WindowBackgroundAppearance, WindowBounds,
        WindowHandle, WindowId, WindowKind, WindowOptions, WindowParams, div, point, px, rgba,
        size,
    };
    use gpui_platform::{ATTACHED_NEEDS_X11, FdInterest, HostLoop, HostWatch};
    use raw_window_handle::RawWindowHandle;
    use std::{
        cell::{Cell, RefCell},
        ffi::c_void,
        os::fd::RawFd,
        path::PathBuf,
        ptr::NonNull,
        rc::Rc,
        time::{Duration, Instant},
    };
    use x11rb::{
        connection::{Connection, RequestConnection as _},
        properties::{WmSizeHints, WmSizeHintsSpecification},
        protocol::{
            Event,
            shape::{self, ConnectionExt as _},
            xproto::{self, ConnectionExt as _},
            xtest::ConnectionExt as _,
        },
        rust_connection::RustConnection,
        wrapper::ConnectionExt as _,
    };

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    type Watch = (u64, RawFd, Rc<Cell<Option<Box<dyn FnMut()>>>>);
    type HostTask = Box<dyn FnOnce()>;

    #[derive(Default)]
    struct PollLoop {
        next_watch: Cell<u64>,
        watches: RefCell<Vec<Watch>>,
        tasks: RefCell<Vec<(Instant, HostTask)>>,
        quit_requested: Cell<bool>,
    }

    impl HostLoop for PollLoop {
        fn watch_fd(
            &self,
            fd: RawFd,
            interest: FdInterest,
            callback: Box<dyn FnMut()>,
        ) -> anyhow::Result<HostWatch> {
            anyhow::ensure!(
                interest == FdInterest::READABLE,
                "the test loop polls reads"
            );
            let id = self.next_watch.get() + 1;
            self.next_watch.set(id);
            self.watches
                .borrow_mut()
                .push((id, fd, Rc::new(Cell::new(Some(callback)))));
            Ok(HostWatch(id))
        }

        fn unwatch(&self, watch: HostWatch) {
            self.watches
                .borrow_mut()
                .retain(|(id, _, _)| *id != watch.0);
        }

        fn post_task(&self, delay: Duration, task: Box<dyn FnOnce()>) {
            self.tasks.borrow_mut().push((Instant::now() + delay, task));
        }

        fn request_quit(&self) {
            self.quit_requested.set(true);
        }
    }

    impl PollLoop {
        fn turn(&self, timeout: Duration) {
            let now = Instant::now();
            let due = {
                let mut tasks = self.tasks.borrow_mut();
                let (due, later): (Vec<_>, Vec<_>) =
                    tasks.drain(..).partition(|(at, _)| *at <= now);
                *tasks = later;
                due
            };
            for (_, task) in due {
                task();
            }
            let timeout = self
                .tasks
                .borrow()
                .iter()
                .map(|(at, _)| at.saturating_duration_since(Instant::now()))
                .min()
                .map_or(timeout, |next| next.min(timeout));
            let watches = self.watches.borrow().clone();
            let mut fds = watches
                .iter()
                .map(|(_, fd, _)| libc::pollfd {
                    fd: *fd,
                    events: libc::POLLIN,
                    revents: 0,
                })
                .collect::<Vec<_>>();
            let ready = unsafe {
                libc::poll(
                    fds.as_mut_ptr(),
                    fds.len() as libc::nfds_t,
                    timeout.as_millis() as libc::c_int,
                )
            };
            if ready <= 0 {
                return;
            }
            for (pollfd, (id, _, callback)) in fds.iter().zip(watches) {
                let still_watched = self
                    .watches
                    .borrow()
                    .iter()
                    .any(|(watched, _, _)| *watched == id);
                if pollfd.revents != 0
                    && still_watched
                    && let Some(mut running) = callback.take()
                {
                    running();
                    if callback.take().is_none() {
                        callback.set(Some(running));
                    }
                }
            }
        }

        fn pump_until(&self, mut done: impl FnMut() -> bool, what: &str) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !done() {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                self.turn(Duration::from_millis(10));
            }
        }

        fn pump_for(&self, duration: Duration) {
            let until = Instant::now() + duration;
            self.pump_until(|| Instant::now() >= until, "a short pump");
        }
    }

    const PAGE: [f32; 4] = [100., 80., 400., 300.];
    const SLOT_INSET: f32 = 12.;

    struct PageSlot {
        sidebar: f32,
        page: NativeView,
        chrome: FocusHandle,
        field: FocusHandle,
    }

    impl Render for PageSlot {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_row()
                .on_key_down(cx.listener(|slot, _, window, cx| window.focus(&slot.field, cx)))
                .child(div().track_focus(&self.field))
                .child(
                    div()
                        .track_focus(&self.chrome)
                        .flex_none()
                        .w(px(self.sidebar))
                        .h_full(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .p(px(SLOT_INSET))
                        .child(self.page.clone()),
                )
        }
    }

    fn slot_rect(sidebar: f32, viewport: [f32; 2]) -> [f32; 4] {
        [
            sidebar + SLOT_INSET,
            SLOT_INSET,
            viewport[0] - sidebar - 2. * SLOT_INSET,
            viewport[1] - 2. * SLOT_INSET,
        ]
    }

    fn near(actual: [i32; 4], expected: [i32; 4]) -> bool {
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| (actual - expected).abs() <= 1)
    }

    fn a_page_slot_follows_layout_and_takes_focus() {
        let host = Rc::new(PollLoop::default());
        let application =
            gpui_platform::attached_linux_application(host.clone()).expect("an attached X11 app");
        let handle = application.run_embedded(|_| {});
        let (engine, _) = x11rb::connect(None).expect("a second X connection, as the engine");
        let page = create_page(&engine);
        let window = handle.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(800.), px(600.)),
                    ))),
                    ..WindowOptions::default()
                },
                |window, cx| {
                    let raw = NonNull::new(page as usize as *mut c_void).expect("a page window");
                    let page = unsafe { NativeView::new(raw, window, cx) }
                        .expect("X11 shows a child window as a native view");
                    let chrome = cx.focus_handle();
                    let field = cx.focus_handle();
                    cx.new(|_| PageSlot {
                        sidebar: 200.,
                        page,
                        chrome,
                        field,
                    })
                },
            )
            .expect("an attached app opens windows")
        });
        host.pump_until(|| is_viewable(&engine, page), "the slot to show its page");
        let container = parent_of(&engine, page);
        let xid = parent_of(&engine, container);
        let (scale, viewport) = handle.update(|cx| {
            window
                .update(cx, |_, window, _| {
                    let viewport = window.viewport_size();
                    (
                        window.scale_factor(),
                        [f32::from(viewport.width), f32::from(viewport.height)],
                    )
                })
                .expect("the window is open")
        });
        let placed = |sidebar: f32| {
            near(
                rect_in(&engine, page, xid),
                device(slot_rect(sidebar, viewport), scale),
            )
        };
        host.pump_until(|| placed(200.), "the page to sit in its slot");

        handle.update(|cx| {
            window
                .update(cx, |slot, _, cx| {
                    slot.sidebar = 280.;
                    cx.notify();
                })
                .expect("the window is open")
        });
        host.pump_until(|| placed(280.), "the page to follow its slot's new layout");

        let focused = |handle: &gpui::ApplicationHandle, page: bool| {
            handle.update(|cx| {
                window
                    .update(cx, |slot, window, cx| {
                        if page {
                            slot.page.focus_handle(cx).is_focused(window)
                        } else {
                            slot.chrome.is_focused(window)
                        }
                    })
                    .expect("the window is open")
            })
        };
        let rect = slot_rect(280., viewport);
        let inside = device([rect[0] + 40., rect[1] + 40., 0., 0.], scale);
        engine_events(&engine);
        click_at(&engine, xid, inside[0] as i16, inside[1] as i16);
        let mut page_pressed = false;
        host.pump_until(
            || {
                page_pressed |= engine_events(&engine)
                    .iter()
                    .any(|event| matches!(event, Event::ButtonPress(press) if press.event == page));
                page_pressed
            },
            "the page to hear a click on it",
        );
        engine
            .set_input_focus(xproto::InputFocus::PARENT, page, x11rb::CURRENT_TIME)
            .unwrap();
        engine.sync().unwrap();
        host.pump_until(
            || focused(&handle, true),
            "the page the engine focused on its click to be GPUI's focus",
        );

        let beside = device([40., 40., 0., 0.], scale);
        click_at(&engine, xid, beside[0] as i16, beside[1] as i16);
        host.pump_until(
            || focused(&handle, false),
            "a click on GPUI's chrome to focus it",
        );
        assert!(
            !focused(&handle, true),
            "the page loses focus to the chrome"
        );
        host.pump_for(Duration::from_millis(20));
        let focus = engine.get_input_focus().unwrap().reply().unwrap().focus;
        assert_eq!(
            parent_of(&engine, focus),
            xid,
            "and keys go back to GPUI's own key window"
        );

        click_at(&engine, xid, inside[0] as i16, inside[1] as i16);
        press_key(&engine);
        let field_focused = || {
            handle.update(|cx| {
                window
                    .update(cx, |slot, window, _| slot.field.is_focused(window))
                    .expect("the window is open")
            })
        };
        host.pump_until(field_focused, "a key pressed right after a page click");
        host.pump_for(Duration::from_millis(100));
        assert!(
            field_focused(),
            "the page's late focus event doesn't undo the key's focus move"
        );
        let focus = engine.get_input_focus().unwrap().reply().unwrap().focus;
        assert_eq!(
            parent_of(&engine, focus),
            xid,
            "and the keys stay with GPUI"
        );

        handle.update(|cx| {
            window
                .update(cx, |_, window, _| window.remove_window())
                .expect("the window is open")
        });
        host.pump_for(Duration::from_millis(50));
        engine.sync().unwrap();
        assert!(
            engine.get_geometry(page).unwrap().reply().is_ok(),
            "closing the window keeps the page"
        );
        engine.destroy_window(page).unwrap();
        engine.sync().unwrap();
        drop(handle);
        host.pump_for(Duration::from_millis(20));
    }

    struct ClosesOnKey {
        focus: FocusHandle,
        closes: bool,
        presses: Rc<Cell<usize>>,
    }

    impl Render for ClosesOnKey {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, _| {
                    if event.keystroke.key == "s" {
                        return;
                    }
                    view.presses.set(view.presses.get() + 1);
                    if view.closes {
                        window.remove_window();
                    }
                }))
        }
    }

    fn a_held_key_closes_only_the_window_it_was_pressed_in() {
        const A: u8 = 38;
        const S: u8 = 39;
        const SHIFT: u8 = 50;
        const SLASH: u8 = 61;
        let host = Rc::new(PollLoop::default());
        let application =
            gpui_platform::attached_linux_application(host.clone()).expect("an attached X11 app");
        let handle = application.run_embedded(|_| {});
        let (engine, _) = x11rb::connect(None).expect("a second X connection, for the keys");
        let open = |closes: bool| {
            let presses = Rc::new(Cell::new(0));
            let seen = presses.clone();
            let xid = handle.update(|cx| {
                let window = cx
                    .open_window(WindowOptions::default(), |window, cx| {
                        let focus = cx.focus_handle();
                        window.focus(&focus, cx);
                        cx.new(|_| ClosesOnKey {
                            focus,
                            closes,
                            presses,
                        })
                    })
                    .expect("an attached app opens windows");
                window
                    .update(cx, |_, window, _| {
                        let raw = raw_window_handle::HasWindowHandle::window_handle(window)
                            .expect("an X11 window")
                            .as_raw();
                        match raw {
                            RawWindowHandle::Xcb(handle) => handle.window.get(),
                            RawWindowHandle::Xlib(handle) => handle.window as u32,
                            _ => panic!("an X11 window has an X window ID"),
                        }
                    })
                    .expect("the window is open")
            });
            host.pump_until(|| is_viewable(&engine, xid), "a window to map");
            (xid, seen)
        };
        let hold = |down: bool| {
            let kind = if down {
                xproto::KEY_PRESS_EVENT
            } else {
                xproto::KEY_RELEASE_EVENT
            };
            fake_pointer(&engine, kind, A, None);
        };
        let [first, second, stays, third, fourth, fifth, unrelated] =
            [true, true, false, true, true, true, false].map(open);

        let page_key_is_dropped = |name: &str| {
            handle.update(|cx| {
                let window = cx.windows()[0].window_id();
                let names = [name.to_owned()];
                cx.page_key_outlived_its_window(window, &names, false, gpui::key_hold(&names))
            })
        };

        focus_window(&host, &engine, first.0);
        fake_pointer(&engine, xproto::KEY_PRESS_EVENT, S, None);
        hold(true);
        host.pump_until(|| first.1.get() == 1, "the press to close its window");
        focus_window(&host, &engine, second.0);
        host.pump_for(Duration::from_millis(1200));
        assert_eq!(second.1.get(), 0, "the held key closed the window behind");
        assert!(page_key_is_dropped("a"), "a page gets the held key, too");
        hold(false);
        host.pump_for(Duration::from_millis(100));
        assert!(
            !page_key_is_dropped("a"),
            "a key let go runs again while another one stays down"
        );
        fake_pointer(&engine, xproto::KEY_RELEASE_EVENT, S, None);
        hold(true);
        host.pump_until(|| second.1.get() == 1, "a new press to close the window");
        hold(false);

        focus_window(&host, &engine, stays.0);
        hold(true);
        host.pump_until(|| stays.1.get() > 5, "a key to repeat in an open window");
        hold(false);

        focus_window(&host, &engine, third.0);
        fake_pointer(&engine, xproto::KEY_PRESS_EVENT, SHIFT, None);
        fake_pointer(&engine, xproto::KEY_PRESS_EVENT, SLASH, None);
        host.pump_until(|| third.1.get() == 1, "the slash key to close its window");
        focus_window(&host, &engine, fourth.0);
        fake_pointer(&engine, xproto::KEY_RELEASE_EVENT, SHIFT, None);
        host.pump_for(Duration::from_millis(1200));
        assert_eq!(fourth.1.get(), 0, "without Shift it is still the same key");
        fake_pointer(&engine, xproto::KEY_RELEASE_EVENT, SLASH, None);

        focus_window(&host, &engine, fifth.0);
        hold(true);
        host.pump_until(|| fifth.1.get() == 1, "a key to close its window");
        hold(false);
        host.pump_for(Duration::from_millis(100));
        engine
            .set_input_focus(xproto::InputFocus::NONE, x11rb::NONE, x11rb::CURRENT_TIME)
            .unwrap();
        hold(true);
        handle.update(|cx| {
            let xid = |window: &mut Window| match raw_window_handle::HasWindowHandle::window_handle(
                window,
            )
            .map(|handle| handle.as_raw())
            {
                Ok(RawWindowHandle::Xcb(handle)) => handle.window.get(),
                Ok(RawWindowHandle::Xlib(handle)) => handle.window as u32,
                _ => 0,
            };
            for window in cx.windows() {
                let _ = window.update(cx, |_, window, _| {
                    if xid(window) == unrelated.0 {
                        window.remove_window();
                    }
                });
            }
        });
        host.pump_for(Duration::from_millis(100));
        assert!(
            !page_key_is_dropped("a"),
            "a hold that began after its last window closed belongs to no closed window"
        );
        hold(false);

        handle.update(|cx| {
            for window in cx.windows() {
                window
                    .update(cx, |_, window, _| window.remove_window())
                    .expect("the window is open");
            }
        });
        drop(handle);
        host.pump_for(Duration::from_millis(20));
    }

    pub fn run() {
        let required = std::env::var_os("GPUI_ATTACHED_REQUIRE_DISPLAY").is_some();
        let display = std::env::var_os("DISPLAY").filter(|display| !display.is_empty());
        let Some(display) = display else {
            assert!(
                !required,
                "attached_linux needs an X server (run it under xvfb-run)"
            );
            eprintln!("attached_linux: skipped, DISPLAY is not set");
            return;
        };

        wayland_only_sessions_are_refused(&display);
        an_unreachable_x_server_is_refused();
        an_x_server_without_randr_still_repaints(required);
        an_attached_application_runs_embedded();
        a_page_slot_follows_layout_and_takes_focus();
        a_held_key_closes_only_the_window_it_was_pressed_in();

        let host = Rc::new(PollLoop::default());
        let platform: Rc<dyn Platform> =
            gpui_linux::attached_linux_platform(host.clone()).expect("an attached X11 platform");
        assert_eq!(
            host.watches.borrow().len(),
            1,
            "an attached platform watches its loop as soon as it exists"
        );
        let launched = Rc::new(Cell::new(false));
        platform.run(Box::new({
            let launched = launched.clone();
            move || launched.set(true)
        }));
        assert!(
            launched.get(),
            "run launches the app and returns to the host"
        );
        assert_eq!(
            host.watches.borrow().len(),
            1,
            "GPUI's loop is watched by the host"
        );

        foreground_tasks_run_from_the_host_loop(&host, &platform);
        let (engine, _) = x11rb::connect(None).expect("a second X connection, as the engine");
        let page = create_page(&engine);
        page_follows_the_scene_and_takes_routed_input(&host, &platform, &engine, page);
        page_survives_its_window(&host, &platform, &engine, page);
        a_destroyed_page_gives_its_keys_back_to_its_window(&host, &platform, &engine);
        a_switch_between_unpainted_translucent_pages_stays_opaque(
            &host, &platform, &engine, required,
        );
        a_page_stays_up_until_the_next_one_draws(&host, &platform, &engine);
        a_window_builds_no_pipelines_until_it_draws(&host, &platform, &engine);
        a_page_waits_for_its_window_while_another_app_has_the_keys(&host, &platform, &engine);
        a_window_manager_can_give_a_dialog_the_keys_after_ardia_moved_them(&host, &platform);
        keys_nobody_holds_follow_the_pointer_out_of_ardia_and_back(&host, &platform, &engine);
        a_late_answer_for_one_page_leaves_the_focus_on_the_next(&host, &platform, &engine);
        a_key_grab_never_activates_the_window_under_the_pointer(&host, &platform, &engine);
        a_popup_borrows_the_keyboard_from_another_app(&host, &platform, &engine);
        a_release_waits_for_what_the_server_sends_after_it(&host, &platform, &engine);
        input_waiting_after_a_late_frame_goes_before_the_hosts_work(&host, &platform, &engine);
        if window_manager_runs(&engine) {
            assert!(
                !required,
                "the placement checks need an X server without a window manager (run it under xvfb-run)"
            );
            eprintln!(
                "attached_linux: placement checks skipped, a window manager places windows here"
            );
        } else {
            openbox_refocusing_a_window_never_blurs_its_page(&host, &platform);
            initial_window_hints_match_the_requested_placement(&platform, &engine);
            a_window_opens_at_the_origin_it_asked_for(&host, &platform, &engine);
            a_window_moved_and_resized_at_once_reports_where_it_is(&host, &platform, &engine);
            maximized_and_fullscreen_windows_keep_their_normal_bounds(&host, &platform, &engine);
            a_page_that_moves_every_frame_leaves_the_host_its_turns(&host, &platform, &engine);
            a_frame_the_surface_refuses_is_asked_for_again(&host, &platform, &engine);
            a_rounded_window_covers_itself_once_maximized(&host, &platform, &engine);
            a_framed_window_reports_its_place_on_the_screen(&host, &platform, &engine);
            a_pointer_move_between_two_window_moves_lands_where_the_pointer_was(
                &host, &platform, &engine,
            );
            a_file_drag_lands_where_its_source_reported_it(&host, &platform, &engine);
            for taken in [true, false] {
                a_file_drag_is_reported_as_the_view_answered(&host, &platform, &engine, taken);
            }
            a_window_move_no_window_manager_takes_follows_the_pointer(&host, &platform, &engine);
            an_extra_press_neither_ends_the_move_nor_keeps_the_pointer(&host, &platform, &engine);
            unmapping_the_window_ends_the_move(&host, &platform, &engine);
            hyprlands_window_manager_gets_the_client_move(&host, &platform, &engine);
            any_other_window_manager_gets_only_the_move_request(&host, &platform, &engine);
            a_reused_floating_window_floats_over_the_window_it_was_brought_back_from(
                &host, &platform, &engine,
            );
            a_window_opened_without_focus_goes_below_the_one_used_last(&host, &platform, &engine);
            a_page_with_a_hole_comes_back_with_its_window_on_a_background(
                &host, &platform, &engine,
            );
            a_window_opened_by_a_press_tells_the_window_manager_when_it_was(
                &host, &platform, &engine,
            );
        }
        quit_asks_the_host(&host, &platform);

        drop(platform);
        assert!(
            host.watches.borrow().is_empty(),
            "dropping the platform unwatches its loop"
        );
        eprintln!("attached_linux: all checks passed");
    }

    fn wayland_only_sessions_are_refused(display: &std::ffi::OsStr) {
        let wayland = std::env::var_os("WAYLAND_DISPLAY");
        unsafe {
            std::env::remove_var("DISPLAY");
            std::env::set_var("WAYLAND_DISPLAY", "wayland-test");
        }
        let error = gpui_linux::attached_linux_platform(Rc::new(PollLoop::default()))
            .err()
            .expect("attached mode refuses a session with neither X11 nor a host Wayland display");
        assert_eq!(error.to_string(), ATTACHED_NEEDS_X11, "{error:#}");
        unsafe {
            std::env::set_var("DISPLAY", display);
            match wayland {
                Some(wayland) => std::env::set_var("WAYLAND_DISPLAY", wayland),
                None => std::env::remove_var("WAYLAND_DISPLAY"),
            }
        }
    }

    pub const UNREACHABLE_DISPLAY_CHILD: &str = "--unreachable-display-child";

    pub fn refuse_the_unreachable_display() {
        let host = Rc::new(PollLoop::default());
        let refused = gpui_linux::attached_linux_platform(host.clone()).is_err();
        assert!(
            refused,
            "an X server that can't be reached fails construction"
        );
        assert!(
            host.watches.borrow().is_empty(),
            "and leaves no watch behind"
        );
    }

    fn an_unreachable_x_server_is_refused() {
        let status = std::process::Command::new(std::env::current_exe().expect("this test"))
            .arg(UNREACHABLE_DISPLAY_CHILD)
            .env("DISPLAY", "gpui-attached-unreachable.invalid:0")
            .env_remove("WAYLAND_DISPLAY")
            .status()
            .expect("the unreachable display check runs");
        assert!(status.success(), "the unreachable display check failed");
    }

    pub const NO_RANDR_CHILD: &str = "--no-randr-child";

    pub fn repaint_without_randr() {
        let host = Rc::new(PollLoop::default());
        let platform: Rc<dyn Platform> =
            gpui_linux::attached_linux_platform(host.clone()).expect("an attached X11 platform");
        platform.run(Box::new(|| {}));
        let (engine, _) = x11rb::connect(None).expect("a second X connection");
        assert!(
            engine
                .extension_information(x11rb::protocol::randr::X11_EXTENSION_NAME)
                .unwrap()
                .is_none(),
            "this X server has no RANDR"
        );
        let (window, xid) = open_window(&platform, 63);
        let presents = Rc::new(Cell::new(0));
        window.on_request_frame(Box::new({
            let presents = presents.clone();
            move |options| {
                presents.set(presents.get() + usize::from(options.require_presentation));
            }
        }));
        host.pump_until(|| is_viewable(&engine, xid), "the GPUI window to map");
        host.pump_for(Duration::from_millis(50));
        let before = presents.get();
        engine
            .clear_area(true, xid, 0, 0, 20, 20)
            .unwrap()
            .check()
            .unwrap();
        host.pump_until(
            || presents.get() > before,
            "an uncovered area to be presented without RANDR",
        );
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn an_x_server_without_randr_still_repaints(required: bool) {
        use std::io::BufRead as _;

        let server = std::process::Command::new("Xvfb")
            .args(["-displayfd", "1", "-extension", "RANDR", "-noreset"])
            .args(["-screen", "0", "1280x1024x24"])
            .stdout(std::process::Stdio::piped())
            .spawn();
        let mut server = match server {
            Ok(server) => server,
            Err(error) => {
                assert!(!required, "the RANDR check needs Xvfb: {error}");
                eprintln!("attached_linux: RANDR check skipped, Xvfb didn't start: {error}");
                return;
            }
        };
        let mut number = String::new();
        std::io::BufReader::new(server.stdout.take().expect("the display number"))
            .read_line(&mut number)
            .expect("Xvfb says its display number");
        let status = std::process::Command::new(std::env::current_exe().expect("this test"))
            .arg(NO_RANDR_CHILD)
            .env("DISPLAY", format!(":{}", number.trim()))
            .env_remove("XAUTHORITY")
            .env_remove("WAYLAND_DISPLAY")
            .status();
        server.kill().expect("Xvfb stops");
        server.wait().expect("Xvfb ends");
        assert!(
            status.expect("the RANDR check runs").success(),
            "the RANDR check failed"
        );
    }

    fn an_attached_application_runs_embedded() {
        let host = Rc::new(PollLoop::default());
        let application =
            gpui_platform::attached_linux_application(host.clone()).expect("an attached X11 app");
        let launched = Rc::new(Cell::new(false));
        let handle = application.run_embedded({
            let launched = launched.clone();
            move |cx| {
                launched.set(true);
                assert!(cx.windows().is_empty());
            }
        });
        assert!(
            launched.get(),
            "run_embedded launches and returns to the host"
        );
        let ran = Rc::new(Cell::new(false));
        handle.update(|cx| {
            let ran = ran.clone();
            cx.spawn(async move |_| ran.set(true)).detach();
        });
        host.pump_until(|| ran.get(), "an app task to run from the host's loop");
        handle.update(|cx| cx.quit());
        host.pump_until(
            || host.quit_requested.get(),
            "the app's quit to reach the host",
        );
    }

    fn foreground_tasks_run_from_the_host_loop(host: &PollLoop, platform: &Rc<dyn Platform>) {
        let ran = Rc::new(Cell::new(false));
        platform
            .foreground_executor()
            .spawn({
                let ran = ran.clone();
                async move { ran.set(true) }
            })
            .detach();
        host.pump_until(
            || ran.get(),
            "a foreground task to run from the host's loop",
        );
    }

    fn window_params() -> WindowParams {
        WindowParams {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.))),
            titlebar: None,
            kind: WindowKind::Normal,
            is_movable: true,
            app_owns_titlebar_drag: false,
            restore_position: false,
            is_resizable: true,
            is_minimizable: true,
            focus: true,
            show: true,
            icon: None,
            display_id: None,
            app_id: None,
            window_min_size: None,
            host_window: None,
        }
    }

    fn open_window(
        platform: &Rc<dyn Platform>,
        id: u64,
    ) -> (Box<dyn PlatformWindow>, xproto::Window) {
        open_window_with(platform, id, window_params())
    }

    fn open_window_with(
        platform: &Rc<dyn Platform>,
        id: u64,
        params: WindowParams,
    ) -> (Box<dyn PlatformWindow>, xproto::Window) {
        let (mut window, xid) = unmapped_window(platform, id, params);
        window.map_window().expect("the window maps");
        (window, xid)
    }

    fn unmapped_window(
        platform: &Rc<dyn Platform>,
        id: u64,
        params: WindowParams,
    ) -> (Box<dyn PlatformWindow>, xproto::Window) {
        let handle = WindowHandle::<Blank>::new(WindowId::from(id)).into();
        let window = platform
            .open_window(handle, params)
            .expect("an attached platform opens windows");
        let xid = match window.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Xcb(handle)) => handle.window.get(),
            Ok(RawWindowHandle::Xlib(handle)) => handle.window as u32,
            _ => panic!("an X11 window has an X window ID"),
        };
        (window, xid)
    }

    fn create_page(engine: &RustConnection) -> xproto::Window {
        let screen = &engine.setup().roots[0];
        let page = engine.generate_id().expect("a page ID");
        engine
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                page,
                screen.root,
                0,
                0,
                10,
                10,
                0,
                xproto::WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &xproto::CreateWindowAux::new()
                    .background_pixel(screen.white_pixel)
                    .event_mask(
                        xproto::EventMask::BUTTON_PRESS
                            | xproto::EventMask::BUTTON_RELEASE
                            | xproto::EventMask::KEY_PRESS
                            | xproto::EventMask::FOCUS_CHANGE,
                    ),
            )
            .expect("a page window")
            .check()
            .expect("the page window exists");
        engine.flush().unwrap();
        page
    }

    fn scaled(rect: [f32; 4], scale: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(rect[0] * scale), ScaledPixels(rect[1] * scale)),
            size: size(ScaledPixels(rect[2] * scale), ScaledPixels(rect[3] * scale)),
        }
    }

    fn scene_with_page(id: NativeViewId, scale: f32) -> Scene {
        scene_with_clipped_page(id, scale, [0., 0., 800., 600.])
    }

    fn scene_with_clipped_page(id: NativeViewId, scale: f32, mask: [f32; 4]) -> Scene {
        let mut scene = Scene::default();
        scene.insert_primitive(PaintNativeView::new(
            id,
            HitboxId::placeholder(),
            scaled(PAGE, scale),
            ContentMask {
                bounds: scaled(mask, scale),
            },
            Hsla::default(),
        ));
        scene.finish();
        scene
    }

    fn a_growing_card_never_resizes_its_page(
        host: &PollLoop,
        engine: &RustConnection,
        window: &dyn PlatformWindow,
        (xid, container, page): (xproto::Window, xproto::Window, xproto::Window),
        id: NativeViewId,
        scale: f32,
    ) {
        let full = device(PAGE, scale);
        let listens = engine
            .get_window_attributes(page)
            .unwrap()
            .reply()
            .unwrap()
            .your_event_mask;
        let listen = |mask: xproto::EventMask| {
            engine
                .change_window_attributes(
                    page,
                    &xproto::ChangeWindowAttributesAux::new().event_mask(mask),
                )
                .unwrap()
                .check()
                .unwrap();
        };
        listen(listens | xproto::EventMask::STRUCTURE_NOTIFY);
        engine_events(engine);
        for grown in [0.12f32, 0.35, 0.6, 0.85, 1.] {
            let shown = [
                PAGE[0] + PAGE[2] * (1. - grown) / 2.,
                PAGE[1] + PAGE[3] * (1. - grown) / 2.,
                PAGE[2] * grown,
                PAGE[3] * grown,
            ];
            let mut scene = Scene::default();
            let mut view = PaintNativeView::new(
                id,
                HitboxId::placeholder(),
                scaled(shown, scale),
                ContentMask {
                    bounds: scaled([0., 0., 800., 600.], scale),
                },
                Hsla::default(),
            );
            view.layout_size = scaled(PAGE, scale).size;
            view.scale = grown;
            scene.insert_primitive(view);
            scene.finish();
            window.draw(&scene);
            let edges = scaled(shown, scale);
            let left = edges.origin.x.0.round() as i32;
            let top = edges.origin.y.0.round() as i32;
            let card = [
                left,
                top,
                (edges.origin.x.0 + edges.size.width.0).round() as i32 - left,
                (edges.origin.y.0 + edges.size.height.0).round() as i32 - top,
            ];
            host.pump_until(
                || rect_in(engine, container, xid) == card,
                "the page's host to follow the card",
            );
            assert_eq!(rect_in(engine, page, xid)[2..], full[2..], "at {grown}");
        }
        let sizes: Vec<_> = engine_events(engine)
            .into_iter()
            .filter_map(|event| match event {
                Event::ConfigureNotify(notify) if notify.window == page => {
                    Some([i32::from(notify.width), i32::from(notify.height)])
                }
                _ => None,
            })
            .filter(|size| size[..] != full[2..])
            .collect();
        assert!(sizes.is_empty(), "the page was resized to {sizes:?}");
        listen(listens);
        window.draw(&scene_with_page(id, scale));
        host.pump_until(
            || rect_in(engine, page, xid) == full,
            "the page to rest in place",
        );
    }

    fn parent_of(engine: &RustConnection, window: xproto::Window) -> xproto::Window {
        engine
            .query_tree(window)
            .unwrap()
            .reply()
            .expect("the window exists")
            .parent
    }

    fn is_viewable(engine: &RustConnection, window: xproto::Window) -> bool {
        engine
            .get_window_attributes(window)
            .unwrap()
            .reply()
            .is_ok_and(|attributes| attributes.map_state == xproto::MapState::VIEWABLE)
    }

    fn rect_in(
        engine: &RustConnection,
        window: xproto::Window,
        ancestor: xproto::Window,
    ) -> [i32; 4] {
        let geometry = engine.get_geometry(window).unwrap().reply().unwrap();
        let origin = engine
            .translate_coordinates(window, ancestor, 0, 0)
            .unwrap()
            .reply()
            .unwrap();
        [
            i32::from(origin.dst_x),
            i32::from(origin.dst_y),
            i32::from(geometry.width),
            i32::from(geometry.height),
        ]
    }

    fn child_at(engine: &RustConnection, window: xproto::Window, x: i16, y: i16) -> xproto::Window {
        engine
            .translate_coordinates(window, window, x, y)
            .unwrap()
            .reply()
            .unwrap()
            .child
    }

    fn device(rect: [f32; 4], scale: f32) -> [i32; 4] {
        rect.map(|value| (value * scale).round() as i32)
    }

    fn click_at(engine: &RustConnection, window: xproto::Window, x: i16, y: i16) {
        click_button_at(engine, window, x, y, 1);
    }

    fn click_button_at(
        engine: &RustConnection,
        window: xproto::Window,
        x: i16,
        y: i16,
        button: u8,
    ) {
        let screen_root = engine.setup().roots[0].root;
        let at = engine
            .translate_coordinates(window, screen_root, x, y)
            .unwrap()
            .reply()
            .unwrap();
        engine
            .xtest_fake_input(
                xproto::MOTION_NOTIFY_EVENT,
                0,
                x11rb::CURRENT_TIME,
                screen_root,
                at.dst_x,
                at.dst_y,
                0,
            )
            .unwrap();
        engine
            .xtest_fake_input(
                xproto::BUTTON_PRESS_EVENT,
                button,
                x11rb::CURRENT_TIME,
                x11rb::NONE,
                0,
                0,
                0,
            )
            .unwrap();
        engine
            .xtest_fake_input(
                xproto::BUTTON_RELEASE_EVENT,
                button,
                x11rb::CURRENT_TIME,
                x11rb::NONE,
                0,
                0,
                0,
            )
            .unwrap();
        engine.sync().unwrap();
    }

    fn engine_events(engine: &RustConnection) -> Vec<Event> {
        let mut events = Vec::new();
        while let Some(event) = engine.poll_for_event().unwrap() {
            events.push(event);
        }
        events
    }

    fn page_follows_the_scene_and_takes_routed_input(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        page: xproto::Window,
    ) {
        let (window, xid) = open_window(platform, 1);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let scale = window.scale_factor();
        let inputs = Rc::new(RefCell::new(Vec::<PlatformInput>::new()));
        window.on_input(Box::new({
            let inputs = inputs.clone();
            move |input| {
                inputs.borrow_mut().push(input);
                DispatchEventResult::default()
            }
        }));
        let page_id = NativeViewId::for_test(7);
        window.on_hit_test_native_view(Box::new(move |position| {
            let (x, y) = (f32::from(position.x), f32::from(position.y));
            (x >= PAGE[0] && y >= PAGE[1] && x < PAGE[0] + PAGE[2] && y < PAGE[1] + PAGE[3])
                .then_some(page_id)
        }));
        let active_changes = Rc::new(RefCell::new(Vec::new()));
        window.on_active_status_change(Box::new({
            let active_changes = active_changes.clone();
            move |active| active_changes.borrow_mut().push(active)
        }));
        let focused = Rc::new(RefCell::new(Vec::new()));
        window.on_native_view_focused(Box::new({
            let focused = focused.clone();
            move |id| focused.borrow_mut().push(id)
        }));

        focus_window(host, engine, xid);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment =
            unsafe { window.attach_native_view(page_id, view) }.expect("a child X window attaches");
        host.pump_for(Duration::from_millis(20));
        let container = parent_of(engine, page);
        assert_ne!(
            container,
            engine.setup().roots[0].root,
            "the page leaves the root"
        );
        assert_eq!(
            parent_of(engine, container),
            xid,
            "into a host inside the GPUI window"
        );
        assert!(!is_viewable(engine, page), "hidden until a scene paints it");
        assert!(
            unsafe { window.attach_native_view(NativeViewId::for_test(8), view) }.is_none(),
            "a page attaches once"
        );
        let missing = NonNull::new(0x7fff_fff0usize as *mut c_void).unwrap();
        assert!(
            unsafe { window.attach_native_view(NativeViewId::for_test(9), missing) }.is_none(),
            "a window that doesn't exist is refused"
        );

        window.draw(&scene_with_page(page_id, scale));
        host.pump_until(|| is_viewable(engine, page), "the page to show");
        host.pump_until(
            || engine.get_input_focus().unwrap().reply().unwrap().focus != xid,
            "a focused window to move its keys when a page shows",
        );
        assert_eq!(
            rect_in(engine, page, xid),
            device(PAGE, scale),
            "the page sits where the scene painted it"
        );
        let inside = device([150., 150., 0., 0.], scale);
        assert_eq!(
            child_at(engine, xid, inside[0] as i16, inside[1] as i16),
            container,
            "the X server routes the page's area to its host"
        );
        assert_eq!(
            child_at(engine, container, 50, 70),
            page,
            "and the host routes it to the page"
        );
        a_growing_card_never_resizes_its_page(
            host,
            engine,
            window.as_ref(),
            (xid, container, page),
            page_id,
            scale,
        );
        page_holes_show_what_gpui_draws_under_them(
            host,
            engine,
            window.as_ref(),
            (xid, container, page),
            page_id,
            scale,
        );
        rounded_corners_clip_the_page_host_around_its_holes(
            host,
            engine,
            window.as_ref(),
            (xid, container, page),
            page_id,
            scale,
            (&*inputs, &*focused),
        );
        a_moving_hole_repaints_only_its_own_part_of_a_rounded_page(
            host,
            engine,
            window.as_ref(),
            (xid, container, page),
            page_id,
            scale,
        );
        a_page_that_widens_under_a_hole_keeps_its_picture(
            host,
            engine,
            window.as_ref(),
            (xid, container, page),
            page_id,
            scale,
        );

        engine_events(engine);
        inputs.borrow_mut().clear();
        click_at(engine, xid, inside[0] as i16, inside[1] as i16);
        let mut page_pressed = false;
        host.pump_until(
            || {
                page_pressed |= engine_events(engine)
                    .iter()
                    .any(|event| matches!(event, Event::ButtonPress(press) if press.event == page));
                page_pressed
            },
            "the page to hear a click on it",
        );
        host.pump_for(Duration::from_millis(50));
        assert!(
            !inputs
                .borrow()
                .iter()
                .any(|input| matches!(input, PlatformInput::MouseDown(_))),
            "GPUI doesn't hear a click the page took"
        );
        an_overlay_over_the_page_takes_the_clicks_on_it(
            host,
            engine,
            window.as_ref(),
            (xid, page, page_id),
            &inputs,
            scale,
        );

        let outside = device([20., 20., 0., 0.], scale);
        click_at(engine, xid, outside[0] as i16, outside[1] as i16);
        host.pump_until(
            || {
                inputs
                    .borrow()
                    .iter()
                    .any(|input| matches!(input, PlatformInput::MouseDown(_)))
            },
            "GPUI to hear a click beside the page",
        );
        assert!(
            !engine_events(engine)
                .iter()
                .any(|event| matches!(event, Event::ButtonPress(_))),
            "the page doesn't hear a click beside it"
        );

        window.set_focused_native_view(Some(page_id));
        host.pump_for(Duration::from_millis(20));
        let focus = engine.get_input_focus().unwrap().reply().unwrap().focus;
        assert_eq!(focus, page, "focusing the view focuses the page");
        window.set_focused_native_view(None);
        host.pump_for(Duration::from_millis(20));
        let focus = engine.get_input_focus().unwrap().reply().unwrap().focus;
        assert_eq!(
            parent_of(engine, focus),
            xid,
            "unfocusing the view gives keys back to GPUI's own key window"
        );
        keys_follow_gpuis_focus_with_the_pointer_over_the_page(
            host,
            engine,
            window.as_ref(),
            (xid, page, page_id),
            (&inputs, &focused),
            scale,
        );
        focused.borrow_mut().clear();
        active_changes.borrow_mut().clear();
        engine_events(engine);
        inputs.borrow_mut().clear();
        click_button_at(engine, xid, inside[0] as i16, inside[1] as i16, 3);
        let mut buttons = Vec::new();
        host.pump_until(
            || {
                for event in engine_events(engine) {
                    match event {
                        Event::FocusIn(focus)
                            if focus.event == page
                                && focus.detail == xproto::NotifyDetail::NONLINEAR =>
                        {
                            buttons.push("focus")
                        }
                        Event::ButtonPress(press) if press.event == page && press.detail == 3 => {
                            buttons.push("press")
                        }
                        Event::ButtonRelease(release)
                            if release.event == page && release.detail == 3 =>
                        {
                            buttons.push("release")
                        }
                        _ => {}
                    }
                }
                buttons.contains(&"release")
            },
            "the page to receive the context click",
        );
        assert_eq!(
            buttons,
            ["focus", "press", "release"],
            "the page needs keyboard focus before its menu takes the pointer"
        );
        assert_eq!(
            engine.get_input_focus().unwrap().reply().unwrap().focus,
            page
        );
        assert!(!inputs.borrow().iter().any(|event| matches!(
            event,
            PlatformInput::MouseDown(_) | PlatformInput::MouseUp(_)
        )));
        host.pump_until(
            || !focused.borrow().is_empty(),
            "GPUI to hear the page took keyboard input",
        );
        assert_eq!(*focused.borrow(), [page_id]);
        assert!(
            !active_changes.borrow().contains(&false),
            "the window stays active while its page has focus"
        );

        window.draw(&Scene::default());
        host.pump_until(|| !is_viewable(engine, page), "the page to hide");

        drop(attachment);
        host.pump_for(Duration::from_millis(20));
        engine.sync().unwrap();
        assert_eq!(
            parent_of(engine, page),
            engine.setup().roots[0].root,
            "detaching gives the page back"
        );
        assert!(!is_viewable(engine, page), "hidden");
        assert!(
            engine.get_geometry(container).unwrap().reply().is_err(),
            "and destroys its host"
        );
        drop(window);
        host.pump_for(Duration::from_millis(50));
    }

    fn press_key(engine: &RustConnection) {
        const A: u8 = 38;
        fake_pointer(engine, xproto::KEY_PRESS_EVENT, A, None);
        fake_pointer(engine, xproto::KEY_RELEASE_EVENT, A, None);
    }

    fn keys_follow_gpuis_focus_with_the_pointer_over_the_page(
        host: &PollLoop,
        engine: &RustConnection,
        window: &dyn PlatformWindow,
        (xid, page, page_id): (xproto::Window, xproto::Window, NativeViewId),
        (inputs, focused): (&RefCell<Vec<PlatformInput>>, &RefCell<Vec<NativeViewId>>),
        scale: f32,
    ) {
        let root = engine.setup().roots[0].root;
        let inside = device([150., 150., 0., 0.], scale);
        let at = engine
            .translate_coordinates(xid, root, inside[0] as i16, inside[1] as i16)
            .unwrap()
            .reply()
            .unwrap();
        fake_pointer(
            engine,
            xproto::MOTION_NOTIFY_EVENT,
            0,
            Some((at.dst_x, at.dst_y)),
        );
        let crossings = || -> Vec<Option<NativeViewId>> {
            inputs
                .borrow()
                .iter()
                .filter_map(|input| match input {
                    PlatformInput::NativeViewPointer(crossed) => {
                        Some(crossed.page.map(|page| match page {
                            HoveredPage::View(id) => id,
                            HoveredPage::AtCursor => unreachable!("X11 names the page"),
                        }))
                    }
                    _ => None,
                })
                .collect()
        };
        host.pump_until(
            || crossings().last() == Some(&Some(page_id)),
            "the window to hear that the pointer is over the page",
        );
        fake_pointer(
            engine,
            xproto::MOTION_NOTIFY_EVENT,
            0,
            Some((
                at.dst_x - inside[0] as i16 + 5,
                at.dst_y - inside[1] as i16 + 5,
            )),
        );
        host.pump_until(
            || crossings().last() == Some(&None),
            "the window to hear that the pointer left the page",
        );
        fake_pointer(
            engine,
            xproto::MOTION_NOTIFY_EVENT,
            0,
            Some((at.dst_x, at.dst_y)),
        );
        host.pump_until(
            || crossings().last() == Some(&Some(page_id)),
            "the window to hear that the pointer is back over the page",
        );
        let key_reaches_page = |expected: bool, when: &str| {
            host.pump_for(Duration::from_millis(50));
            engine_events(engine);
            inputs.borrow_mut().clear();
            press_key(engine);
            let mut page_heard = 0;
            let gpui_heard = || {
                inputs
                    .borrow()
                    .iter()
                    .filter(|input| matches!(input, PlatformInput::KeyDown(_)))
                    .count()
            };
            let mut heard = || {
                page_heard += engine_events(engine)
                    .iter()
                    .filter(|event| matches!(event, Event::KeyPress(key) if key.event == page))
                    .count();
                page_heard
            };
            host.pump_until(|| heard() + gpui_heard() > 0, when);
            host.pump_for(Duration::from_millis(50));
            assert_eq!(
                (heard(), gpui_heard()),
                if expected { (1, 0) } else { (0, 1) },
                "{when}"
            );
        };
        let window_manager_focuses = |target: xproto::Window| {
            engine
                .set_input_focus(xproto::InputFocus::PARENT, target, x11rb::CURRENT_TIME)
                .unwrap();
            engine.sync().unwrap();
        };
        let grab_presses = |target: xproto::Window| {
            engine
                .grab_button(
                    false,
                    target,
                    xproto::EventMask::BUTTON_PRESS,
                    xproto::GrabMode::SYNC,
                    xproto::GrabMode::ASYNC,
                    x11rb::NONE,
                    x11rb::NONE,
                    xproto::ButtonIndex::M1,
                    xproto::ModMask::ANY,
                )
                .unwrap()
                .check()
        };
        let ungrab_presses = |target: xproto::Window| {
            engine
                .ungrab_button(xproto::ButtonIndex::M1, target, xproto::ModMask::ANY)
                .unwrap();
            engine.sync().unwrap();
        };
        let container = parent_of(engine, page);
        focused.borrow_mut().clear();

        key_reaches_page(false, "GPUI's focus takes a key typed over the page");
        window_manager_focuses(root);
        host.pump_for(Duration::from_millis(20));
        window_manager_focuses(xid);
        key_reaches_page(false, "and still does once the window is focused again");
        assert!(
            focused.borrow().is_empty(),
            "the pointer over a page doesn't move GPUI's focus to it"
        );
        let keys_follow_the_pointer =
            || window_manager_focuses(xproto::InputFocus::POINTER_ROOT.into());
        window.set_focused_native_view(Some(page_id));
        host.pump_for(Duration::from_millis(20));
        keys_follow_the_pointer();
        window.set_focused_native_view(None);
        key_reaches_page(
            false,
            "GPUI's focus takes the keys when no window holds them and the pointer is over the page",
        );
        keys_follow_the_pointer();
        click_at(engine, xid, inside[0] as i16, inside[1] as i16);
        host.pump_for(Duration::from_millis(50));
        assert_eq!(
            engine.get_input_focus().unwrap().reply().unwrap().focus,
            page,
            "a click gives the page the keys when no window holds them"
        );
        window.set_focused_native_view(Some(page_id));
        key_reaches_page(true, "a focused page takes its keys");
        grab_presses(container).expect("GPUI doesn't hold up clicks on a focused page");
        ungrab_presses(container);
        window_manager_focuses(root);
        host.pump_for(Duration::from_millis(20));
        window.set_focused_native_view(None);
        host.pump_for(Duration::from_millis(20));
        window_manager_focuses(xid);
        click_at(engine, xid, inside[0] as i16, inside[1] as i16);
        key_reaches_page(
            true,
            "a click that also focuses the window gives the page its keys",
        );
        window_manager_focuses(root);
        window.set_focused_native_view(None);
        host.pump_for(Duration::from_millis(20));
        grab_presses(xid).unwrap();
        click_at(engine, xid, inside[0] as i16, inside[1] as i16);
        window_manager_focuses(xid);
        host.pump_for(Duration::from_millis(50));
        engine
            .allow_events(xproto::Allow::REPLAY_POINTER, x11rb::CURRENT_TIME)
            .unwrap();
        ungrab_presses(xid);
        key_reaches_page(
            true,
            "a click a window manager replays gives the page its keys",
        );
        window.set_focused_native_view(Some(page_id));
        window_manager_focuses(xid);
        key_reaches_page(true, "and still does once the window is focused again");
        window.set_focused_native_view(None);
        host.pump_for(Duration::from_millis(20));
        window_manager_focuses(xid);
        key_reaches_page(false, "GPUI takes the keys back from the page");
        for button in [1, 3] {
            window.set_focused_native_view(None);
            host.pump_for(Duration::from_millis(20));
            engine_events(engine);
            click_button_at(engine, xid, inside[0] as i16, inside[1] as i16, button);
            host.pump_for(Duration::from_millis(50));
            let presses = engine_events(engine)
                .iter()
                .filter(|event| matches!(event, Event::ButtonPress(press) if press.event == page))
                .count();
            assert_eq!(
                presses, 1,
                "the page hears the click with button {button} once"
            );
            key_reaches_page(true, "a click on the page gives it the keys");
        }
        for page_had_keys in [false, true] {
            window.set_focused_native_view(page_had_keys.then_some(page_id));
            host.pump_for(Duration::from_millis(20));
            focused.borrow_mut().clear();
            window.leave_keys_to_pointer(true);
            window.set_focused_native_view(None);
            key_reaches_page(true, "no field has the focus, so the page scrolls");
            window_manager_focuses(xid);
            key_reaches_page(true, "and still does once the window is focused again");
            assert!(
                focused.borrow().is_empty(),
                "the pointer doesn't move GPUI's focus to the page"
            );
            window.leave_keys_to_pointer(false);
            window.set_focused_native_view(None);
            key_reaches_page(false, "a field takes the keys back");
        }
        let other_app = create_page(engine);
        engine.map_window(other_app).unwrap();
        engine.sync().unwrap();
        let leave_and_come_back = || {
            window_manager_focuses(other_app);
            host.pump_for(Duration::from_millis(20));
            engine_events(engine);
            window_manager_focuses(xid);
        };
        let beside_the_page = device([20., 20., 0., 0.], scale);
        let page_to_side = (
            inside[0] as i16 - beside_the_page[0] as i16,
            inside[1] as i16 - beside_the_page[1] as i16,
        );
        let beside = (at.dst_x - page_to_side.0, at.dst_y - page_to_side.1);
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some(beside));
        window.set_focused_native_view(Some(page_id));
        for _ in 0..3 {
            leave_and_come_back();
            key_reaches_page(
                true,
                "the page has its keys on every return, wherever the pointer is",
            );
        }
        window_manager_focuses(xid);
        host.pump_for(Duration::from_millis(20));
        assert_eq!(
            engine.get_input_focus().unwrap().reply().unwrap().focus,
            xid,
            "the page has used up its one return"
        );
        window.set_focused_native_view(None);
        host.pump_for(Duration::from_millis(20));
        window.set_focused_native_view(Some(page_id));
        key_reaches_page(true, "GPUI gives the page its keys again");
        window_manager_focuses(xid);
        key_reaches_page(
            true,
            "a page GPUI has just focused gets its keys back from a window that never lost them",
        );
        let over_the_page = Some((at.dst_x, at.dst_y));
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, over_the_page);
        window.set_focused_native_view(None);
        host.pump_for(Duration::from_millis(20));
        let refusals_of_the_page = || {
            let mut refusals = 0;
            for _ in 0..100 {
                host.pump_for(Duration::from_millis(2));
                for event in engine_events(engine) {
                    if matches!(event, Event::FocusIn(focus) if focus.event == page
                        && focus.detail != xproto::NotifyDetail::POINTER)
                    {
                        refusals += 1;
                        window_manager_focuses(xid);
                    }
                }
            }
            refusals
        };
        engine_events(engine);
        window.set_focused_native_view(Some(page_id));
        let refusals = refusals_of_the_page();
        assert!(
            (1..=2).contains(&refusals),
            "a window manager that takes the keys back from the page is asked {refusals} times"
        );
        for _ in 0..3 {
            leave_and_come_back();
            assert_eq!(refusals_of_the_page(), 1, "and once more on every return");
        }
        window.set_focused_native_view(None);
        assert_eq!(refusals_of_the_page(), 0, "and never about GPUI's own keys");
        key_reaches_page(false, "GPUI keeps its keys under such a window manager");
        engine.destroy_window(other_app).unwrap();
        engine.sync().unwrap();
        window.set_focused_native_view(Some(page_id));
        window.draw(&Scene::default());
        host.pump_until(|| !is_viewable(engine, page), "the page to hide");
        key_reaches_page(false, "a hidden page leaves its keys to GPUI");
        window.draw(&scene_with_page(page_id, scale));
        host.pump_until(|| is_viewable(engine, page), "the page to show again");
        key_reaches_page(true, "the page takes its keys back when it shows");
        window.set_focused_native_view(None);
        host.pump_for(Duration::from_millis(20));
    }

    fn an_overlay_over_the_page_takes_the_clicks_on_it(
        host: &PollLoop,
        engine: &RustConnection,
        window: &dyn PlatformWindow,
        (xid, page, page_id): (xproto::Window, xproto::Window, NativeViewId),
        inputs: &RefCell<Vec<PlatformInput>>,
        scale: f32,
    ) {
        let present = |steps: &[NativeViewInputStep]| {
            window.set_native_view_input(steps);
            window.draw(&scene_with_page(page_id, scale));
        };
        let page_bounds = Bounds::new(
            point(px(PAGE[0]), px(PAGE[1])),
            size(px(PAGE[2]), px(PAGE[3])),
        );
        let whole_window = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.)));
        let inside = device([150., 150., 0., 0.], scale);
        let gpui_pressed = |inputs: &RefCell<Vec<PlatformInput>>| {
            inputs
                .borrow()
                .iter()
                .any(|input| matches!(input, PlatformInput::MouseDown(_)))
        };
        let page_pressed = |events: &[Event]| {
            events
                .iter()
                .any(|event| matches!(event, Event::ButtonPress(press) if press.event == page))
        };
        present(&[
            NativeViewInputStep::ToView(page_bounds),
            NativeViewInputStep::ToWindow(whole_window),
        ]);
        host.pump_for(Duration::from_millis(20));
        engine_events(engine);
        inputs.borrow_mut().clear();
        click_at(engine, xid, inside[0] as i16, inside[1] as i16);
        host.pump_until(
            || gpui_pressed(inputs),
            "GPUI to hear a click on the page under an outside-click catcher",
        );
        assert!(
            !page_pressed(&engine_events(engine)),
            "the page under an outside-click catcher doesn't hear the click"
        );

        present(&[
            NativeViewInputStep::ToView(page_bounds),
            NativeViewInputStep::ScrollThrough(whole_window),
        ]);
        host.pump_for(Duration::from_millis(20));
        engine_events(engine);
        inputs.borrow_mut().clear();
        click_at(engine, xid, inside[0] as i16, inside[1] as i16);
        let mut page_heard = false;
        host.pump_until(
            || {
                page_heard |= page_pressed(&engine_events(engine));
                page_heard && gpui_pressed(inputs)
            },
            "the page and GPUI both to hear a click on the page under a scroll-through catcher",
        );
        host.pump_for(Duration::from_millis(20));
        let presses: Vec<(MouseButton, Point<Pixels>)> = inputs
            .borrow()
            .iter()
            .filter_map(|input| match input {
                PlatformInput::MouseDown(down) => Some((down.button, down.position)),
                _ => None,
            })
            .collect();
        assert_eq!(
            presses.len(),
            1,
            "GPUI hears the page click once: {presses:?}"
        );
        let (button, position) = presses[0];
        assert_eq!(button, MouseButton::Left);
        assert!(
            (f32::from(position.x) - inside[0] as f32 / scale).abs() < 1.
                && (f32::from(position.y) - inside[1] as f32 / scale).abs() < 1.,
            "GPUI hears the page click where it landed: {position:?}"
        );
        assert!(
            inputs
                .borrow()
                .iter()
                .any(|input| matches!(input, PlatformInput::MouseUp(_))),
            "and its release, so the click completes"
        );
        engine_events(engine);
        inputs.borrow_mut().clear();
        click_button_at(engine, xid, inside[0] as i16, inside[1] as i16, 4);
        let mut page_scrolled = false;
        host.pump_until(
            || {
                page_scrolled |= engine_events(engine).iter().any(|event| {
                    matches!(event, Event::ButtonPress(press) if press.event == page && press.detail == 4)
                });
                page_scrolled
            },
            "a wheel turn on the page under a scroll-through catcher to scroll the page",
        );
        assert!(
            !gpui_pressed(inputs),
            "a wheel turn under a scroll-through catcher isn't a click"
        );

        present(&[NativeViewInputStep::ToView(page_bounds)]);
        host.pump_for(Duration::from_millis(20));
        engine_events(engine);
        inputs.borrow_mut().clear();
        click_at(engine, xid, inside[0] as i16, inside[1] as i16);
        let mut heard = false;
        host.pump_until(
            || {
                heard |= page_pressed(&engine_events(engine));
                heard
            },
            "the page to take clicks again once the catcher is gone",
        );
        host.pump_for(Duration::from_millis(20));
        assert!(
            !gpui_pressed(inputs),
            "with no catcher over it a page click stays the page's own"
        );
        present(&[]);
        host.pump_for(Duration::from_millis(20));
        engine_events(engine);
        inputs.borrow_mut().clear();
        assert!(
            window.routes_native_view_input(),
            "a window hosting a page routes input between it and the page"
        );
    }

    fn shape_page(engine: &RustConnection, page: xproto::Window, kept: &[[i32; 4]]) {
        let rectangles: Vec<xproto::Rectangle> = kept.iter().copied().map(x11_rect).collect();
        engine
            .shape_rectangles(
                shape::SO::SET,
                shape::SK::BOUNDING,
                xproto::ClipOrdering::UNSORTED,
                page,
                0,
                0,
                &rectangles,
            )
            .unwrap();
        engine.sync().unwrap();
    }

    fn unshape_page(engine: &RustConnection, page: xproto::Window) {
        engine
            .shape_mask(shape::SO::SET, shape::SK::BOUNDING, page, 0, 0, x11rb::NONE)
            .unwrap();
        engine.sync().unwrap();
    }

    fn page_holes_show_what_gpui_draws_under_them(
        host: &PollLoop,
        engine: &RustConnection,
        window: &dyn PlatformWindow,
        (xid, container, page): (xproto::Window, xproto::Window, xproto::Window),
        page_id: NativeViewId,
        scale: f32,
    ) {
        let [left, top, width, height] = device(PAGE, scale);
        let hole_width = width / 4;
        let in_hole = ((left + hole_width / 2) as i16, (top + height / 2) as i16);
        let beside_hole = ((left + hole_width * 2) as i16, (top + height / 2) as i16);
        shape_page(engine, page, &[[hole_width, 0, width - hole_width, height]]);
        host.pump_until(
            || child_at(engine, xid, in_hole.0, in_hole.1) == x11rb::NONE,
            "a hole the engine cuts in its page to reach the GPUI window",
        );
        assert_eq!(
            child_at(engine, xid, beside_hole.0, beside_hole.1),
            container,
            "the rest of the page stays over the GPUI window"
        );

        unshape_page(engine, page);
        host.pump_until(
            || child_at(engine, xid, in_hole.0, in_hole.1) == container,
            "the page to cover its whole slot again once its hole closes",
        );

        let clip = 60.;
        window.draw(&scene_with_clipped_page(
            page_id,
            scale,
            [PAGE[0] + clip, 0., 800., 600.],
        ));
        let clip_left = device([PAGE[0] + clip, 0., 0., 0.], scale)[0];
        let clipped = clip_left - left;
        host.pump_until(
            || rect_in(engine, container, xid)[0] == clip_left,
            "the page's host to start where the mask clips the page",
        );
        shape_page(
            engine,
            page,
            &[
                [0, 0, clipped, height],
                [
                    clipped + hole_width,
                    0,
                    width - clipped - hole_width,
                    height,
                ],
            ],
        );
        let in_clipped_hole = (
            (left + clipped + hole_width / 2) as i16,
            (top + height / 2) as i16,
        );
        host.pump_until(
            || child_at(engine, xid, in_clipped_hole.0, in_clipped_hole.1) == x11rb::NONE,
            "a hole in a clipped page to open where the page shows it",
        );
        assert_eq!(
            child_at(
                engine,
                xid,
                (left + clipped + hole_width * 2) as i16,
                (top + height / 2) as i16
            ),
            container,
            "the clipped page stays over the GPUI window beside its hole"
        );

        unshape_page(engine, page);
        window.draw(&scene_with_page(page_id, scale));
        host.pump_until(
            || {
                rect_in(engine, page, xid) == device(PAGE, scale)
                    && child_at(engine, xid, in_hole.0, in_hole.1) == container
            },
            "the whole page to show again",
        );
    }

    fn server_applies_gpuis_requests(window: &dyn PlatformWindow) {
        window.mouse_position();
    }

    fn outline(engine: &RustConnection, window: xproto::Window) -> Option<Vec<[i32; 4]>> {
        let extents = engine.shape_query_extents(window).unwrap().reply().unwrap();
        extents.bounding_shaped.then(|| {
            let shown = engine
                .shape_get_rectangles(window, shape::SK::BOUNDING)
                .unwrap();
            let rect =
                |r: &xproto::Rectangle| [r.x.into(), r.y.into(), r.width.into(), r.height.into()];
            shown.reply().unwrap().rectangles.iter().map(rect).collect()
        })
    }

    fn a_rounded_window_covers_itself_once_maximized(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 131);
        host.pump_until(|| is_viewable(engine, xid), "the window to map");
        let draw = |radius: f32| {
            let mut scene = Scene::default();
            scene.client_corner_radii = Corners::all(ScaledPixels(radius));
            scene.finish();
            window.draw(&scene);
            server_applies_gpuis_requests(window.as_ref());
        };
        let resize = |size: [i32; 2]| {
            place(engine, xid, [0, 0, size[0], size[1]]);
            let arrived = || device_bounds(window.as_ref())[2..] == size;
            host.pump_until(arrived, "the new size to reach the window");
        };
        resize([400, 300]);
        draw(0.);
        assert_eq!(
            outline(engine, xid),
            None,
            "a square window needs no outline"
        );
        draw(16.);
        assert!(outline(engine, xid).is_some_and(|bands| bands.len() > 1));
        resize([900, 700]);
        draw(0.);
        assert_eq!(
            outline(engine, xid),
            Some(vec![[0, 0, 900, 700]]),
            "GNOME keeps the old outline of a window that drops its own"
        );
        resize([1000, 760]);
        server_applies_gpuis_requests(window.as_ref());
        assert_eq!(
            outline(engine, xid),
            Some(vec![[0, 0, 1000, 760]]),
            "a maximized window that grows isn't cut until it draws"
        );
        draw(0.);
        assert_eq!(outline(engine, xid), Some(vec![[0, 0, 1000, 760]]));
        resize([400, 300]);
        draw(16.);
        assert!(outline(engine, xid).is_some_and(|bands| bands.len() > 1));
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn host_is_shaped(engine: &RustConnection, container: xproto::Window) -> bool {
        engine
            .shape_query_extents(container)
            .unwrap()
            .reply()
            .expect("the host exists")
            .bounding_shaped
    }

    fn rounded_corners_clip_the_page_host_around_its_holes(
        host: &PollLoop,
        engine: &RustConnection,
        window: &dyn PlatformWindow,
        (xid, container, page): (xproto::Window, xproto::Window, xproto::Window),
        page_id: NativeViewId,
        scale: f32,
        (inputs, focused): (&RefCell<Vec<PlatformInput>>, &RefCell<Vec<NativeViewId>>),
    ) {
        let radius = 12.;
        let [left, top, width, height] = device(PAGE, scale);
        let reach = (radius * scale).ceil() as i32;
        let bottom = top + height - 1;
        let cut_left = (left as i16, bottom as i16);
        let cut_right = ((left + width - 1) as i16, bottom as i16);
        let kept_left = ((left + reach) as i16, bottom as i16);
        let top_left = (left as i16, top as i16);
        let at = |(x, y): (i16, i16)| child_at(engine, xid, x, y);

        window.draw(&scene_with_page(page_id, scale));
        window.set_native_view_corner_radius(
            page_id,
            Corners {
                top_left: px(0.),
                top_right: px(0.),
                bottom_right: px(radius),
                bottom_left: px(radius),
            },
        );
        host.pump_until(
            || at(cut_left) == x11rb::NONE && at(cut_right) == x11rb::NONE,
            "the page's bottom corners to reach the GPUI window",
        );
        assert_eq!(
            at(kept_left),
            container,
            "the page keeps its edge past the arc"
        );
        assert_eq!(
            at(top_left),
            container,
            "a top corner with no radius stays square"
        );

        engine_events(engine);
        inputs.borrow_mut().clear();
        focused.borrow_mut().clear();
        click_at(engine, xid, cut_left.0, cut_left.1);
        host.pump_until(
            || {
                inputs
                    .borrow()
                    .iter()
                    .any(|input| matches!(input, PlatformInput::MouseDown(_)))
            },
            "GPUI to hear a click on a corner pixel the page gave up",
        );
        host.pump_for(Duration::from_millis(20));
        assert!(
            focused.borrow().is_empty(),
            "a click on a cut corner never hands the page keyboard focus"
        );
        assert!(
            !engine_events(engine)
                .iter()
                .any(|event| matches!(event, Event::ButtonPress(_))),
            "and the page doesn't hear it"
        );

        let hole_width = width / 4;
        let in_hole = ((left + hole_width / 2) as i16, (top + height / 2) as i16);
        shape_page(engine, page, &[[hole_width, 0, width - hole_width, height]]);
        host.pump_until(
            || at(in_hole) == x11rb::NONE,
            "a hole the engine cuts to open while the page is rounded",
        );
        assert_eq!(
            at(cut_right),
            x11rb::NONE,
            "the corner stays cut while the hole is open"
        );
        assert_eq!(
            at(((left + width - 1 - reach) as i16, bottom as i16)),
            container,
            "and the page keeps its edge beside the corner"
        );

        unshape_page(engine, page);
        host.pump_until(
            || at(in_hole) == container,
            "the page to cover its hole again once it closes",
        );
        assert_eq!(at(cut_left), x11rb::NONE, "the rounding outlives the hole");
        assert_eq!(at(cut_right), x11rb::NONE, "on both corners");

        window.set_native_view_corner_radius(page_id, Corners::default());
        host.pump_until(
            || at(cut_left) == container && at(cut_right) == container,
            "a zero radius to give the page its square corners back",
        );
        assert!(
            !host_is_shaped(engine, container),
            "and to restore the host's whole rectangle"
        );
    }

    const HOLE_ROWS: i32 = 28;

    fn band_cut(top: i32, hole: [i32; 4]) -> Vec<[i32; 4]> {
        const INSETS: [i32; 8] = [6, 4, 3, 2, 2, 1, 1, 0];
        let body = HOLE_ROWS as usize - 2 * INSETS.len();
        let insets = INSETS
            .iter()
            .copied()
            .chain(std::iter::repeat_n(0, body))
            .chain(INSETS.iter().rev().copied())
            .collect::<Vec<_>>();
        cut_rows(top, hole, &insets)
    }

    fn cut_rows(top: i32, [left, right, width, height]: [i32; 4], insets: &[i32]) -> Vec<[i32; 4]> {
        let mut kept = vec![[0, 0, width, top]];
        for (row, inset) in insets.iter().enumerate() {
            let y = top + row as i32;
            kept.push([0, y, left + inset, 1]);
            kept.push([right - inset, y, width - right + inset, 1]);
        }
        let below = top + insets.len() as i32;
        kept.push([0, below, width, height - below]);
        kept.retain(|rect| rect[3] > 0);
        kept
    }

    fn a_moving_hole_repaints_only_its_own_part_of_a_rounded_page(
        host: &PollLoop,
        engine: &RustConnection,
        window: &dyn PlatformWindow,
        (xid, container, page): (xproto::Window, xproto::Window, xproto::Window),
        page_id: NativeViewId,
        scale: f32,
    ) {
        let [left, top, width, height] = device(PAGE, scale);
        let hole = [width / 3, width * 2 / 3, width, height];
        let (hole_x, untouched) = (width / 2, (height / 2) as i16);
        let at = |(x, y): (i32, i32)| child_at(engine, xid, x as i16, y as i16);
        window.draw(&scene_with_page(page_id, scale));
        let radius = px(12.);
        window.set_native_view_corner_radius(
            page_id,
            Corners {
                bottom_right: radius,
                bottom_left: radius,
                ..Corners::default()
            },
        );
        host.pump_until(
            || at((left, top + height - 1)) == x11rb::NONE,
            "the page's bottom corners to be cut",
        );
        let attributes = |mask| xproto::ChangeWindowAttributesAux::new().event_mask(mask);
        let before = engine
            .get_window_attributes(page)
            .unwrap()
            .reply()
            .unwrap()
            .your_event_mask;
        engine
            .change_window_attributes(page, &attributes(before | xproto::EventMask::EXPOSURE))
            .unwrap();
        let ink = engine.generate_id().unwrap();
        let drawn = 0x336699;
        engine
            .create_gc(ink, page, &xproto::CreateGCAux::new().foreground(drawn))
            .unwrap();
        let whole = x11_rect([0, 0, width, height]);
        engine.poly_fill_rectangle(page, ink, &[whole]).unwrap();
        engine.sync().unwrap();
        engine_events(engine);

        let center = |row: i32| at((left + hole_x, top + row));
        let mut shown = None;
        for step in [0, 5, 11, 18, 11, 5, 0] {
            let last = step + HOLE_ROWS - 1;
            let (opens, closes) = match shown.replace(step) {
                None => (step, None),
                Some(before) if before < step => (last, Some(before)),
                Some(before) => (step, Some(before + HOLE_ROWS - 1)),
            };
            shape_page(engine, page, &band_cut(step, hole));
            host.pump_until(
                || {
                    center(opens) == x11rb::NONE
                        && closes.is_none_or(|row| center(row) == container)
                },
                "the hole to move",
            );
            host.pump_for(Duration::from_millis(20));
        }
        unshape_page(engine, page);
        host.pump_until(|| center(HOLE_ROWS / 2) == container, "the hole to close");
        host.pump_for(Duration::from_millis(20));

        let lowest = engine_events(engine)
            .iter()
            .filter_map(|event| match event {
                Event::Expose(expose) if expose.window == page => {
                    Some(i32::from(expose.y) + i32::from(expose.height))
                }
                _ => None,
            })
            .max()
            .expect("a hole that moves uncovers a part of the page");
        assert!(
            lowest <= 18 + HOLE_ROWS,
            "the server repaints the page only where the hole was, not down to {lowest} of {height}"
        );
        let pixel = engine
            .get_image(
                xproto::ImageFormat::Z_PIXMAP,
                page,
                (width / 2) as i16,
                untouched,
                1,
                1,
                u32::MAX,
            )
            .unwrap()
            .reply()
            .expect("the page is on screen")
            .data;
        assert_eq!(
            pixel[..3],
            [0x99, 0x66, 0x33],
            "what the page drew away from the hole stays on screen"
        );
        assert_eq!(
            at((left, top + height - 1)),
            x11rb::NONE,
            "the corners stay cut all along"
        );

        engine.free_gc(ink).unwrap();
        engine
            .change_window_attributes(page, &attributes(before))
            .unwrap();
        engine.sync().unwrap();
        window.set_native_view_corner_radius(page_id, Corners::default());
        host.pump_until(
            || at((left, top + height - 1)) == container,
            "the page to be square again",
        );
    }

    fn a_page_that_widens_under_a_hole_keeps_its_picture(
        host: &PollLoop,
        engine: &RustConnection,
        window: &dyn PlatformWindow,
        (xid, container, page): (xproto::Window, xproto::Window, xproto::Window),
        page_id: NativeViewId,
        scale: f32,
    ) {
        const PILL: i32 = 34;
        const INK: u32 = 0x336699;
        let insets = (0..PILL)
            .map(|row| {
                let radius = PILL as f32 / 2.;
                let away = row as f32 + 0.5 - radius;
                (radius - (radius * radius - away * away).sqrt()) as i32
            })
            .collect::<Vec<_>>();
        let slot = |grown: f32| [PAGE[0], PAGE[1], PAGE[2] + grown, PAGE[3]];
        let show = |rect: [f32; 4]| {
            let mut scene = Scene::default();
            scene.insert_primitive(PaintNativeView::new(
                page_id,
                HitboxId::placeholder(),
                scaled(rect, scale),
                ContentMask {
                    bounds: scaled([0., 0., 800., 600.], scale),
                },
                Hsla::default(),
            ));
            scene.finish();
            window.draw(&scene);
            host.pump_until(
                || rect_in(engine, page, xid) == device(rect, scale),
                "the page to take its slot",
            );
        };
        let cut = |rect: [f32; 4]| {
            let [left, top, width, height] = device(rect, scale);
            let hole = [width / 2 - 40, width / 2 + 40, width, height];
            let above = height - PILL - 20;
            shape_page(engine, page, &cut_rows(above, hole, &insets));
            let at = |x: i32, y: i32| child_at(engine, xid, (left + x) as i16, (top + y) as i16);
            host.pump_until(
                || {
                    at(width / 2 + 30, above + PILL / 2) == x11rb::NONE
                        && at(width - 2, 2) == container
                },
                "the hole to follow the page",
            );
            host.pump_for(Duration::from_millis(20));
        };
        let attributes = xproto::ChangeWindowAttributesAux::new;
        let listens = engine
            .get_window_attributes(page)
            .unwrap()
            .reply()
            .unwrap()
            .your_event_mask;
        engine
            .change_window_attributes(
                page,
                &attributes()
                    .event_mask(listens | xproto::EventMask::EXPOSURE)
                    .bit_gravity(xproto::Gravity::NORTH_WEST),
            )
            .unwrap();
        let ink = engine.generate_id().unwrap();
        engine
            .create_gc(ink, page, &xproto::CreateGCAux::new().foreground(INK))
            .unwrap();
        let paint = || {
            let whole = x11_rect([0, 0, 2000, 2000]);
            engine.poly_fill_rectangle(page, ink, &[whole]).unwrap();
            engine.sync().unwrap();
        };
        let [_, _, width, height] = device(PAGE, scale);
        let shown = || {
            let pixel = engine
                .get_image(
                    xproto::ImageFormat::Z_PIXMAP,
                    page,
                    (width * 3 / 4) as i16,
                    (height / 3) as i16,
                    1,
                    1,
                    u32::MAX,
                )
                .unwrap()
                .reply()
                .expect("the page is on screen")
                .data;
            u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0])
        };
        let wiped = || {
            paint();
            engine.clear_area(false, page, 0, 0, 0, 0).unwrap();
            engine.sync().unwrap();
            shown() != INK
        };

        show(slot(0.));
        assert!(wiped(), "a page without a hole has a background");
        cut(slot(0.));
        paint();
        for grown in [9., 30., 52.] {
            show(slot(grown));
            cut(slot(grown));
            assert_eq!(
                shown(),
                INK,
                "a page {grown} wider keeps its picture beside the hole"
            );
        }
        assert!(!wiped(), "nothing wipes a page with a hole");

        window.draw(&Scene::default());
        host.pump_until(|| !is_viewable(engine, page), "the page to hide");
        host.pump_for(Duration::from_millis(50));
        let under = engine.generate_id().unwrap();
        engine
            .create_gc(
                under,
                xid,
                &xproto::CreateGCAux::new().foreground(0xFF00_0000 | INK),
            )
            .unwrap()
            .check()
            .unwrap();
        let whole = x11_rect([0, 0, 2000, 2000]);
        engine.poly_fill_rectangle(xid, under, &[whole]).unwrap();
        engine.map_window(container).unwrap().check().unwrap();
        assert_ne!(
            shown(),
            INK,
            "a page that hid with its hole open comes back over what was on screen"
        );
        engine.unmap_window(container).unwrap().check().unwrap();
        engine.free_gc(under).unwrap();
        unshape_page(engine, page);
        host.pump_for(Duration::from_millis(20));
        show(slot(0.));
        assert!(wiped(), "a page that was hidden has its background again");
        cut(slot(0.));
        assert!(!wiped(), "a new hole keeps the picture again");
        unshape_page(engine, page);
        host.pump_for(Duration::from_millis(50));
        assert!(wiped(), "a closed hole gives the background back");

        engine.free_gc(ink).unwrap();
        engine
            .change_window_attributes(
                page,
                &attributes()
                    .event_mask(listens)
                    .bit_gravity(xproto::Gravity::BIT_FORGET),
            )
            .unwrap();
        engine.sync().unwrap();
        window.draw(&scene_with_page(page_id, scale));
        host.pump_for(Duration::from_millis(20));
        engine_events(engine);
    }

    fn a_page_with_a_hole_comes_back_with_its_window_on_a_background(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        const INK: u32 = 0x336699;
        let (window, xid) = open_window(platform, 64);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let scale = window.scale_factor();
        let page = create_page(engine);
        let id = NativeViewId::for_test(64);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment = unsafe { window.attach_native_view(id, view) }.expect("a page attaches");
        window.draw(&scene_with_page(id, scale));
        host.pump_until(|| is_viewable(engine, page), "the page to show");
        let [left, top, width, height] = device(PAGE, scale);
        shape_page(
            engine,
            page,
            &[[0, 0, width, height - 40], [0, height - 20, width, 20]],
        );
        host.pump_until(
            || child_at(engine, xid, (left + 5) as i16, (top + height - 30) as i16) == x11rb::NONE,
            "the hole to open",
        );
        host.pump_for(Duration::from_millis(20));

        let brush = |target: xproto::Window| {
            let ink = engine.generate_id().unwrap();
            engine
                .create_gc(ink, target, &xproto::CreateGCAux::new().foreground(INK))
                .unwrap()
                .check()
                .unwrap();
            ink
        };
        let whole = x11_rect([0, 0, 2000, 2000]);
        let on_page = brush(page);
        let shown = || {
            let pixel = engine
                .get_image(
                    xproto::ImageFormat::Z_PIXMAP,
                    page,
                    (width / 2) as i16,
                    (height / 3) as i16,
                    1,
                    1,
                    u32::MAX,
                )
                .unwrap()
                .reply()
                .expect("the page is on screen")
                .data;
            u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0])
        };
        let keeps_its_picture = || {
            engine.poly_fill_rectangle(page, on_page, &[whole]).unwrap();
            engine.clear_area(false, page, 0, 0, 0, 0).unwrap();
            engine.sync().unwrap();
            shown() == INK
        };
        assert!(
            keeps_its_picture(),
            "a shown page with a hole keeps its picture"
        );

        engine.unmap_window(xid).unwrap().check().unwrap();
        host.pump_until(|| !is_viewable(engine, page), "the window to go away");
        host.pump_for(Duration::from_millis(50));
        let root = engine.setup().roots[0].root;
        let on_root = brush(root);
        engine.poly_fill_rectangle(root, on_root, &[whole]).unwrap();
        engine.map_window(xid).unwrap().check().unwrap();
        assert_ne!(
            shown(),
            INK,
            "a page comes back with its window over what was on screen"
        );
        host.pump_for(Duration::from_millis(50));
        assert!(
            keeps_its_picture(),
            "a page keeps its picture again once its window is back"
        );

        engine.free_gc(on_page).unwrap();
        engine.free_gc(on_root).unwrap();
        engine.clear_area(false, root, 0, 0, 0, 0).unwrap();
        drop(attachment);
        drop(window);
        host.pump_for(Duration::from_millis(20));
        engine.destroy_window(page).unwrap();
        engine.sync().unwrap();
    }

    fn x11_rect([x, y, width, height]: [i32; 4]) -> xproto::Rectangle {
        xproto::Rectangle {
            x: x as i16,
            y: y as i16,
            width: width as u16,
            height: height as u16,
        }
    }

    fn page_survives_its_window(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        page: xproto::Window,
    ) {
        let (window, xid) = open_window(platform, 2);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let page_id = NativeViewId::for_test(1);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment = unsafe { window.attach_native_view(page_id, view) }
            .expect("a page attaches again after detaching");
        window.draw(&scene_with_page(page_id, window.scale_factor()));
        drop(window);
        host.pump_for(Duration::from_millis(50));
        engine.sync().unwrap();
        assert!(
            engine.get_geometry(page).unwrap().reply().is_ok(),
            "closing a GPUI window never destroys an attached page"
        );
        assert_eq!(
            parent_of(engine, page),
            engine.setup().roots[0].root,
            "the page leaves with its window"
        );
        drop(attachment);
    }

    fn a_destroyed_page_gives_its_keys_back_to_its_window(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 3);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let scale = window.scale_factor();
        let keys = Rc::new(Cell::new(0));
        window.on_input(Box::new({
            let keys = keys.clone();
            move |input| {
                if matches!(input, PlatformInput::KeyDown(_)) {
                    keys.set(keys.get() + 1);
                }
                DispatchEventResult::default()
            }
        }));
        let root = engine.setup().roots[0].root;
        let focus = || engine.get_input_focus().unwrap().reply().unwrap().focus;
        let show_page = |id: NativeViewId| {
            let page = create_page(engine);
            let view = NonNull::new(page as usize as *mut c_void).unwrap();
            let attachment =
                unsafe { window.attach_native_view(id, view) }.expect("a page attaches");
            window.draw(&scene_with_page(id, scale));
            host.pump_until(|| is_viewable(engine, page), "the page to show");
            (page, parent_of(engine, page), attachment)
        };
        let wait_for_unmap = |container| {
            host.pump_until(
                || !is_viewable(engine, container),
                "GPUI to unmap the destroyed page's container",
            );
        };
        let detach = |container, attachment| {
            drop(attachment);
            host.pump_until(
                || engine.get_geometry(container).unwrap().reply().is_err(),
                "GPUI to destroy the detached page's container",
            );
        };
        let gpui_hears_a_key = |when: &str| {
            keys.set(0);
            press_key(engine);
            assert_ne!(focus(), x11rb::NONE, "{when}, X focus is on no window");
            host.pump_until(|| keys.get() > 0, when);
            assert_eq!(keys.get(), 1, "{when}, X focus is on {:#x}", focus());
        };
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((1000, 900)));

        let mut round = 20;
        for leaves_keys in [false, true] {
            for (destroyed, noticed) in [(true, true), (true, false), (false, false)] {
                focus_window(host, engine, xid);
                round += 1;
                let id = NativeViewId::for_test(round);
                let (page, container, attachment) = show_page(id);
                window.set_focused_native_view(Some(id));
                host.pump_until(|| focus() == page, "the page has the keys");
                window.leave_keys_to_pointer(leaves_keys);
                if leaves_keys && !destroyed {
                    engine
                        .set_input_focus(xproto::InputFocus::PARENT, page, x11rb::CURRENT_TIME)
                        .unwrap();
                    engine.sync().unwrap();
                }
                if destroyed {
                    engine.destroy_window(page).unwrap();
                    engine.sync().unwrap();
                }
                if noticed {
                    wait_for_unmap(container);
                    gpui_hears_a_key("a destroyed page gives its keys back");
                }
                detach(container, attachment);
                gpui_hears_a_key("a detached page gives its keys back");
                window.set_focused_native_view(None);
                gpui_hears_a_key("and GPUI keeps them");
                window.leave_keys_to_pointer(false);
                if !destroyed {
                    engine.destroy_window(page).unwrap();
                }
            }
        }

        let other_app = create_page(engine);
        engine.map_window(other_app).unwrap();
        engine.sync().unwrap();
        for (round, destroyed) in [(30, true), (31, false)] {
            focus_window(host, engine, xid);
            let id = NativeViewId::for_test(round);
            let (page, container, attachment) = show_page(id);
            window.set_focused_native_view(Some(id));
            host.pump_until(|| focus() == page, "the page has the keys");
            focus_window(host, engine, other_app);
            assert_eq!(focus(), other_app, "until another app takes them");
            if destroyed {
                engine.destroy_window(page).unwrap();
                engine.sync().unwrap();
                wait_for_unmap(container);
                assert_eq!(focus(), other_app, "which keeps them past a destroyed page");
            }
            detach(container, attachment);
            assert_eq!(focus(), other_app, "and past a detached one");
            window.set_focused_native_view(None);
            host.pump_for(Duration::from_millis(50));
            assert_eq!(focus(), other_app, "and past GPUI's own focus change");
            if !destroyed {
                engine.destroy_window(page).unwrap();
            }
        }
        engine.destroy_window(other_app).unwrap();
        focus_window(host, engine, root);

        if !window_manager_gives_out_keys(engine) {
            let nobody = u32::from(xproto::InputFocus::POINTER_ROOT);
            fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((790, 590)));
            for (round, destroyed) in [(40, true), (41, false)] {
                let id = NativeViewId::for_test(round);
                let (page, container, attachment) = show_page(id);
                focus_window(host, engine, nobody);
                window.set_focused_native_view(Some(id));
                host.pump_until(|| focus() == page, "a page borrows keys nobody holds");
                if destroyed {
                    engine.destroy_window(page).unwrap();
                    engine.sync().unwrap();
                    wait_for_unmap(container);
                    assert_eq!(focus(), nobody, "and a destroyed one gives them back");
                }
                detach(container, attachment);
                assert_eq!(focus(), nobody, "as a detached one does");
                gpui_hears_a_key("the window under the pointer hears them");
                window.set_focused_native_view(None);
                if !destroyed {
                    engine.destroy_window(page).unwrap();
                }
            }
            focus_window(host, engine, root);
        }
        drop(window);
        host.pump_for(Duration::from_millis(50));
    }

    fn translucent_page(
        engine: &RustConnection,
        visual: xproto::Visualid,
    ) -> (xproto::Window, xproto::Colormap) {
        let screen = &engine.setup().roots[0];
        let colormap = engine.generate_id().expect("a colormap ID");
        engine
            .create_colormap(xproto::ColormapAlloc::NONE, colormap, screen.root, visual)
            .unwrap()
            .check()
            .expect("a colormap for the translucent page");
        let page = engine.generate_id().expect("a page ID");
        engine
            .create_window(
                32,
                page,
                screen.root,
                0,
                0,
                10,
                10,
                0,
                xproto::WindowClass::INPUT_OUTPUT,
                visual,
                &xproto::CreateWindowAux::new()
                    .background_pixel(0)
                    .border_pixel(0)
                    .colormap(colormap),
            )
            .unwrap()
            .check()
            .expect("a translucent page window, as Chromium makes on X11");
        engine.flush().unwrap();
        (page, colormap)
    }

    fn alpha_at(engine: &RustConnection, window: xproto::Window, x: i16, y: i16) -> u8 {
        let image = engine
            .get_image(xproto::ImageFormat::Z_PIXMAP, window, x, y, 1, 1, !0)
            .unwrap()
            .reply()
            .expect("the window's pixels");
        assert_eq!(image.depth, 32, "a window with alpha reads back its alpha");
        match engine.setup().image_byte_order {
            xproto::ImageOrder::LSB_FIRST => image.data[3],
            _ => image.data[0],
        }
    }

    fn a_switch_between_unpainted_translucent_pages_stays_opaque(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        required: bool,
    ) {
        let (window, xid) = open_window(platform, 31);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let depth = engine.get_geometry(xid).unwrap().reply().unwrap().depth;
        if depth != 32 {
            assert!(
                !required,
                "the opacity checks need an X server with a visual that has alpha"
            );
            eprintln!("attached_linux: opacity checks skipped, this X server has no alpha visual");
            return;
        }
        let visual = engine
            .get_window_attributes(xid)
            .unwrap()
            .reply()
            .unwrap()
            .visual;
        let scale = window.scale_factor();
        let (outgoing, outgoing_colormap) = translucent_page(engine, visual);
        let (incoming, incoming_colormap) = translucent_page(engine, visual);
        let outgoing_id = NativeViewId::for_test(21);
        let incoming_id = NativeViewId::for_test(22);
        let outgoing_attachment = unsafe {
            window.attach_native_view(
                outgoing_id,
                NonNull::new(outgoing as usize as *mut c_void).unwrap(),
            )
        }
        .expect("the outgoing page attaches");
        let incoming_attachment = unsafe {
            window.attach_native_view(
                incoming_id,
                NonNull::new(incoming as usize as *mut c_void).unwrap(),
            )
        }
        .expect("the incoming page attaches");
        let [left, top, width, height] = device(PAGE, scale);
        let center = ((left + width / 2) as i16, (top + height / 2) as i16);

        window.draw(&scene_with_page(outgoing_id, scale));
        host.pump_until(
            || is_viewable(engine, outgoing),
            "the outgoing page to show",
        );
        assert_eq!(
            alpha_at(engine, xid, center.0, center.1),
            0xFF,
            "a page that has not drawn yet never lets the desktop through the window"
        );
        let holder = parent_of(engine, outgoing);
        let holder_depth = engine.get_geometry(holder).unwrap().reply().unwrap().depth;
        assert_eq!(holder_depth, 24, "a page's host has no alpha of its own");

        let hole_width = width / 4;
        let in_hole = ((left + hole_width / 2) as i16, center.1);
        shape_page(
            engine,
            outgoing,
            &[[hole_width, 0, width - hole_width, height]],
        );
        host.pump_until(
            || child_at(engine, xid, in_hole.0, in_hole.1) == x11rb::NONE,
            "a hole a translucent page cuts to reach through its opaque host",
        );
        assert_eq!(
            child_at(engine, xid, center.0, center.1),
            holder,
            "the rest of the translucent page stays in its host"
        );
        assert_eq!(
            alpha_at(engine, xid, center.0, center.1),
            0xFF,
            "beside its hole the translucent page stays opaque"
        );
        unshape_page(engine, outgoing);
        host.pump_until(
            || child_at(engine, xid, in_hole.0, in_hole.1) == holder,
            "the translucent page to cover its slot again once its hole closes",
        );

        window.draw(&scene_with_page(incoming_id, scale));
        host.pump_until(
            || is_viewable(engine, incoming) && !is_viewable(engine, outgoing),
            "the switch to the incoming page",
        );
        assert_eq!(
            alpha_at(engine, xid, center.0, center.1),
            0xFF,
            "switching to a page that has not drawn yet keeps its area opaque"
        );

        drop(incoming_attachment);
        drop(outgoing_attachment);
        drop(window);
        host.pump_for(Duration::from_millis(50));
        for (page, colormap) in [(outgoing, outgoing_colormap), (incoming, incoming_colormap)] {
            engine.destroy_window(page).unwrap();
            engine.free_colormap(colormap).unwrap();
        }
        engine.sync().unwrap();
    }

    const OLD_PAGE: u32 = 0xFF80_2020;
    const NEW_PAGE: u32 = 0xFF0A_5A28;
    const HOST_BACKGROUND: u32 = 0xFF00_00FF;

    fn scene_with_pages(pages: &[(NativeViewId, [f32; 4])], scale: f32) -> Scene {
        let mut scene = Scene::default();
        for (id, rect) in pages {
            scene.insert_primitive(PaintNativeView::new(
                *id,
                HitboxId::placeholder(),
                scaled(*rect, scale),
                ContentMask {
                    bounds: scaled([0., 0., 800., 600.], scale),
                },
                gpui::rgb(HOST_BACKGROUND & 0xFF_FFFF).into(),
            ));
        }
        scene.finish();
        scene
    }

    fn page_draws(engine: &RustConnection, page: xproto::Window, color: u32) {
        let gc = engine.generate_id().unwrap();
        engine
            .create_gc(gc, page, &xproto::CreateGCAux::new().foreground(color))
            .unwrap();
        let geometry = engine.get_geometry(page).unwrap().reply().unwrap();
        let area = xproto::Rectangle {
            x: 0,
            y: 0,
            width: geometry.width,
            height: geometry.height,
        };
        engine.poly_fill_rectangle(page, gc, &[area]).unwrap();
        engine.free_gc(gc).unwrap();
        engine.sync().unwrap();
    }

    fn asked_to_draw(engine: &RustConnection, page: xproto::Window) -> Vec<[i32; 2]> {
        engine.sync().unwrap();
        engine_events(engine)
            .into_iter()
            .filter_map(|event| match event {
                Event::Expose(asked) if asked.window == page => {
                    Some([i32::from(asked.width), i32::from(asked.height)])
                }
                _ => None,
            })
            .collect()
    }

    fn color_at(engine: &RustConnection, window: xproto::Window, (x, y): (i16, i16)) -> u32 {
        let image = engine
            .get_image(xproto::ImageFormat::Z_PIXMAP, window, x, y, 1, 1, !0)
            .unwrap()
            .reply()
            .expect("the window's pixels");
        let bytes = [image.data[0], image.data[1], image.data[2], 0xFF];
        match engine.setup().image_byte_order {
            xproto::ImageOrder::LSB_FIRST => u32::from_le_bytes(bytes),
            _ => u32::from_be_bytes([0xFF, image.data[1], image.data[2], image.data[3]]),
        }
    }

    fn a_page_stays_up_until_the_next_one_draws(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 41);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let scale = window.scale_factor();
        let [left, top, width, height] = device(PAGE, scale);
        let center = ((left + width / 2) as i16, (top + height / 2) as i16);
        let attributes = engine.get_window_attributes(xid).unwrap().reply().unwrap();
        let has = |extension: &[u8]| {
            let answer = engine.query_extension(extension).unwrap().reply();
            answer.unwrap().present
        };
        if engine.get_geometry(xid).unwrap().reply().unwrap().depth != 32
            || !has(b"DAMAGE")
            || !has(b"SHAPE")
        {
            eprintln!("attached_linux: page hold skipped, it needs alpha, DAMAGE and SHAPE");
            return;
        }
        for translucent in [false, true] {
            let mut colormaps = Vec::new();
            let pages = [61, 62, 63].map(|id| {
                let page = if translucent {
                    let (page, colormap) = translucent_page(engine, attributes.visual);
                    colormaps.push(colormap);
                    page
                } else {
                    create_page(engine)
                };
                let id = NativeViewId::for_test(id);
                let view = NonNull::new(page as usize as *mut c_void).unwrap();
                let attachment =
                    unsafe { window.attach_native_view(id, view) }.expect("the page attaches");
                (page, id, attachment)
            });
            let [(old, old_id, _), (new, new_id, _), (third, third_id, _)] = &pages;
            let shows = |ids: &[&NativeViewId]| {
                let pages: Vec<_> = ids.iter().map(|id| (**id, PAGE)).collect();
                window.draw(&scene_with_pages(&pages, scale));
                host.pump_for(Duration::from_millis(100));
            };
            let on_screen = || color_at(engine, xid, center);
            let wakes_the_host = || {
                engine.clear_area(true, xid, 0, 0, 1, 1).unwrap();
                engine.sync().unwrap();
            };

            shows(&[old_id]);
            assert_eq!(
                on_screen(),
                HOST_BACKGROUND,
                "a page with none below it shows its background until it draws"
            );
            assert_eq!(
                window.native_view_frame_shown(*old_id),
                Some(false),
                "the X server painting a background is not the page drawing"
            );
            let smaller = [PAGE[0], PAGE[1], PAGE[2] - 40., PAGE[3] - 40.];
            window.draw(&scene_with_pages(&[(*old_id, smaller)], scale));
            host.pump_for(Duration::from_millis(100));
            shows(&[old_id]);
            assert_eq!(
                window.native_view_frame_shown(*old_id),
                Some(false),
                "the X server painting a resized page is not the page drawing"
            );
            for radius in [px(120.), px(0.)] {
                window.set_native_view_corner_radius(*old_id, Corners::all(radius));
                host.pump_for(Duration::from_millis(100));
                assert_eq!(
                    window.native_view_frame_shown(*old_id),
                    Some(false),
                    "the X server painting a page's corners is not the page drawing"
                );
            }
            let [_, _, width, height] = device(PAGE, scale);
            shape_page(engine, *old, &[[0, 0, width - 20, height - 20]]);
            page_draws(engine, *old, OLD_PAGE);
            host.pump_for(Duration::from_millis(100));
            assert_eq!(
                on_screen(),
                OLD_PAGE,
                "a frame drawn just before its page's shape changed stays up"
            );
            shape_page(engine, *old, &[[0, 0, width, height]]);
            host.pump_for(Duration::from_millis(100));
            page_draws(engine, *old, OLD_PAGE);
            host.pump_until(
                || window.native_view_frame_shown(*old_id) == Some(true),
                "the first page's frame to be noticed",
            );
            assert_eq!(on_screen(), OLD_PAGE);

            engine.unmap_window(xid).unwrap().check().unwrap();
            host.pump_until(|| !is_viewable(engine, *old), "the window to go away");
            host.pump_for(Duration::from_millis(50));
            let root = engine.setup().roots[0].root;
            page_draws(engine, root, NEW_PAGE);
            engine.map_window(xid).unwrap().check().unwrap();
            assert_eq!(
                on_screen(),
                HOST_BACKGROUND,
                "a page comes back with its window over its background, not over what was on screen"
            );
            engine.clear_area(false, root, 0, 0, 0, 0).unwrap();
            host.pump_for(Duration::from_millis(50));
            page_draws(engine, *old, OLD_PAGE);
            assert_eq!(on_screen(), OLD_PAGE);
            assert_eq!(window.native_view_frame_shown(*new_id), Some(false));

            let container = parent_of(engine, *new);
            engine
                .change_window_attributes(
                    container,
                    &xproto::ChangeWindowAttributesAux::new()
                        .event_mask(xproto::EventMask::STRUCTURE_NOTIFY),
                )
                .unwrap();
            engine.shape_select_input(container, true).unwrap();
            engine.sync().unwrap();
            engine_events(engine);
            let whole_window = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.)));
            window.set_native_view_input(&[NativeViewInputStep::ToWindow(whole_window)]);
            shows(&[old_id, new_id]);
            let events = engine_events(engine);
            let shielded = events.iter().position(|event| {
                matches!(event, Event::ShapeNotify(changed)
                    if changed.affected_window == container && changed.shape_kind == shape::SK::INPUT)
            });
            let mapped = events.iter().position(
                |event| matches!(event, Event::MapNotify(map) if map.window == container),
            );
            assert!(
                shielded.is_some() && shielded < mapped,
                "the next page's input shape is set before its window is shown"
            );
            window.set_native_view_input(&[]);
            assert!(
                is_viewable(engine, *new),
                "the next page can draw and take input"
            );
            assert_eq!(
                window.native_view_frame_shown(*new_id),
                Some(false),
                "mapping a page over another is not the page drawing"
            );
            assert_eq!(on_screen(), OLD_PAGE, "the old page stays up meanwhile");

            let moved = [PAGE[0] + 10., PAGE[1], PAGE[2], PAGE[3]];
            engine
                .change_window_attributes(
                    *new,
                    &xproto::ChangeWindowAttributesAux::new()
                        .event_mask(xproto::EventMask::EXPOSURE),
                )
                .unwrap();
            for change in ["shape", "place"] {
                let both_at = |rect| {
                    window.draw(&scene_with_pages(
                        &[(*old_id, rect), (*new_id, rect)],
                        scale,
                    ));
                };
                let hole_at = |top| {
                    shape_page(
                        engine,
                        *new,
                        &[[0, 0, width, top], [0, top + 20, width, height]],
                    )
                };
                asked_to_draw(engine, *new);
                match change {
                    "shape" => hole_at(100),
                    _ => both_at(moved),
                }
                host.pump_for(Duration::from_millis(100));
                assert!(
                    asked_to_draw(engine, *new).contains(&[width, height]),
                    "a page is asked to draw when its {change} changes"
                );
                assert_eq!(
                    window.native_view_frame_shown(*new_id),
                    Some(false),
                    "a page whose {change} changed has not drawn"
                );
                if change == "shape" {
                    hole_at(60);
                    hole_at(80);
                }
                page_draws(engine, *new, OLD_PAGE);
                if change == "place" {
                    both_at(PAGE);
                    wakes_the_host();
                }
                host.pump_for(Duration::from_millis(100));
                assert_eq!(
                    window.native_view_frame_shown(*new_id),
                    Some(true),
                    "a frame read after its page's {change} changed still counts"
                );
                unshape_page(engine, *new);
                shows(&[old_id]);
                shows(&[old_id, new_id]);
                assert_eq!(window.native_view_frame_shown(*new_id), Some(false));
            }
            let hole = [[0, 0, width, 20], [0, 60, width, height - 60]];
            shape_page(engine, *new, &hole);
            assert_eq!(
                color_at(engine, xid, (center.0, (top + 40) as i16)),
                OLD_PAGE,
                "a hole opening in the next page shows the old one"
            );
            unshape_page(engine, *new);
            host.pump_for(Duration::from_millis(100));

            page_draws(engine, *new, NEW_PAGE);
            window.draw(&scene_with_pages(&[(*new_id, PAGE)], scale));
            wakes_the_host();
            host.pump_for(Duration::from_millis(100));
            assert_eq!(
                (window.native_view_frame_shown(*new_id), on_screen()),
                (Some(true), NEW_PAGE),
                "a frame read after the old page went is not wiped"
            );
            shows(&[old_id]);
            page_draws(engine, *old, OLD_PAGE);
            host.pump_until(
                || window.native_view_frame_shown(*old_id) == Some(true),
                "the old page to draw again",
            );

            shows(&[old_id, new_id]);
            engine.unmap_window(xid).unwrap().check().unwrap();
            host.pump_until(|| !is_viewable(engine, *new), "the window to go away");
            host.pump_for(Duration::from_millis(50));
            page_draws(engine, root, NEW_PAGE);
            engine.map_window(xid).unwrap().check().unwrap();
            assert_eq!(
                on_screen(),
                HOST_BACKGROUND,
                "a switch interrupted by hiding the window comes back on a background"
            );
            engine.clear_area(false, root, 0, 0, 0, 0).unwrap();
            host.pump_for(Duration::from_millis(50));
            shows(&[old_id]);
            shows(&[old_id, new_id]);

            asked_to_draw(engine, *new);
            let card = [PAGE[0], PAGE[1], PAGE[2] / 2., PAGE[3] / 2.];
            let mut scene = Scene::default();
            let mut view = PaintNativeView::new(
                *new_id,
                HitboxId::placeholder(),
                scaled(card, scale),
                ContentMask {
                    bounds: scaled([0., 0., 800., 600.], scale),
                },
                gpui::rgb(HOST_BACKGROUND & 0xFF_FFFF).into(),
            );
            view.layout_size = scaled(PAGE, scale).size;
            view.scale = 0.5;
            scene.insert_primitive(view);
            scene.finish();
            window.draw(&scene);
            host.pump_for(Duration::from_millis(100));
            assert!(
                asked_to_draw(engine, *new).contains(&[width, height]),
                "a page in a scaled card is asked for its whole window"
            );
            shows(&[old_id]);
            page_draws(engine, *old, OLD_PAGE);
            host.pump_until(
                || window.native_view_frame_shown(*old_id) == Some(true),
                "the first page's frame to be noticed again",
            );

            shows(&[old_id, third_id]);
            assert_eq!(
                on_screen(),
                OLD_PAGE,
                "also when a third page is next instead"
            );
            shows(&[old_id, new_id]);
            assert_eq!(on_screen(), OLD_PAGE);

            page_draws(engine, *new, NEW_PAGE);
            host.pump_until(
                || window.native_view_frame_shown(*new_id) == Some(true),
                "the next page's frame to be noticed",
            );
            assert_eq!(on_screen(), NEW_PAGE);
            shows(&[new_id]);
            assert_eq!(
                on_screen(),
                NEW_PAGE,
                "letting the old page go changes nothing"
            );
            assert_eq!(window.native_view_frame_shown(*old_id), Some(false));

            let [thin, center_x, center_y] = [40, width / 2 - 20, height / 2 - 20];
            for [x, y, wide, high] in [
                [center_x, 0, thin, height],
                [0, center_y, width, thin],
                [center_x, center_y, thin, thin],
            ] {
                shows(&[new_id]);
                page_draws(engine, *new, NEW_PAGE);
                host.pump_until(
                    || window.native_view_frame_shown(*new_id) == Some(true),
                    "the page below to draw again",
                );
                shows(&[new_id, third_id]);
                assert_eq!(on_screen(), NEW_PAGE);
                window.draw(&scene_with_pages(&[(*third_id, PAGE)], scale));
                let menu = engine.generate_id().unwrap();
                engine
                    .create_window(
                        x11rb::COPY_DEPTH_FROM_PARENT,
                        menu,
                        xid,
                        (left + x) as i16,
                        (top + y) as i16,
                        wide as u16,
                        high as u16,
                        0,
                        xproto::WindowClass::INPUT_OUTPUT,
                        x11rb::COPY_FROM_PARENT,
                        &xproto::CreateWindowAux::new(),
                    )
                    .unwrap();
                engine.map_window(menu).unwrap();
                engine.sync().unwrap();
                host.pump_for(Duration::from_millis(20));
                engine.destroy_window(menu).unwrap().check().unwrap();
                wakes_the_host();
                host.pump_for(Duration::from_millis(20));
                assert_eq!(
                    window.native_view_frame_shown(*third_id),
                    Some(false),
                    "a {wide} by {high} menu closing over the next page is not the page drawing"
                );
            }
            host.pump_until(
                || on_screen() == HOST_BACKGROUND,
                "a page that never draws to stop showing the old one",
            );
            assert_eq!(window.native_view_frame_shown(*third_id), Some(false));
            page_draws(engine, *third, OLD_PAGE);
            host.pump_until(
                || window.native_view_frame_shown(*third_id) == Some(true),
                "a late frame to be noticed",
            );
            assert_eq!(on_screen(), OLD_PAGE);

            let hole = [[0, 0, width, height - 40], [0, height - 40, width / 2, 40]];
            shape_page(engine, *new, &hole);
            host.pump_for(Duration::from_millis(100));
            shows(&[]);
            shows(&[new_id]);
            assert_eq!(
                on_screen(),
                HOST_BACKGROUND,
                "a page with a hole and none below it starts on its background"
            );
            shows(&[third_id]);
            let third_draws = || {
                page_draws(engine, *third, OLD_PAGE);
                host.pump_until(
                    || window.native_view_frame_shown(*third_id) == Some(true),
                    "the page below to be up",
                );
                assert_eq!(on_screen(), OLD_PAGE);
            };
            third_draws();
            for turn in ["first", "second"] {
                shows(&[third_id, new_id]);
                assert_eq!(
                    on_screen(),
                    OLD_PAGE,
                    "the old page stays up under a page with a hole, {turn} time"
                );
                assert_eq!(window.native_view_frame_shown(*new_id), Some(false));
                page_draws(engine, *new, NEW_PAGE);
                host.pump_until(
                    || window.native_view_frame_shown(*new_id) == Some(true),
                    "the frame of a page with a hole to be noticed",
                );
                assert_eq!(on_screen(), NEW_PAGE);
                shows(&[third_id]);
                third_draws();
            }
            shows(&[third_id, new_id]);
            shows(&[new_id]);
            wakes_the_host();
            host.pump_until(
                || on_screen() == HOST_BACKGROUND,
                "a page with a hole that never draws to stop showing the old one",
            );
            let corner = [[0, 0, width / 2 + 20, height / 2 + 20]];
            shape_page(engine, *new, &corner);
            host.pump_for(Duration::from_millis(100));
            page_draws(engine, *new, NEW_PAGE);
            host.pump_until(
                || window.native_view_frame_shown(*new_id) == Some(true),
                "the frame of a page that mostly can't be seen to be noticed",
            );
            unshape_page(engine, *new);
            shows(&[third_id]);
            third_draws();

            let inset = [PAGE[0] + 20., PAGE[1] + 20., PAGE[2] - 40., PAGE[3] - 40.];
            window.draw(&scene_with_pages(
                &[(*third_id, PAGE), (*new_id, inset)],
                scale,
            ));
            host.pump_for(Duration::from_millis(100));
            assert_eq!(
                on_screen(),
                HOST_BACKGROUND,
                "a page over part of another shows its own background"
            );
            engine.destroy_window(*new).unwrap();
            engine.sync().unwrap();
            host.pump_until(
                || window.native_view_frame_shown(*new_id).is_none(),
                "a page destroyed before it drew to be forgotten",
            );

            window.draw(&Scene::default());
            let windows = [*old, *third];
            drop(pages);
            host.pump_for(Duration::from_millis(50));
            for page in windows {
                engine.map_window(page).unwrap();
                engine.sync().unwrap();
                assert_eq!(
                    color_at(engine, page, (5, 5)),
                    HOST_BACKGROUND,
                    "a page given back paints its own background"
                );
                engine.destroy_window(page).unwrap();
            }
            for colormap in colormaps {
                engine.free_colormap(colormap).unwrap();
            }
            engine.sync().unwrap();
        }
        drop(window);
        host.pump_for(Duration::from_millis(50));
    }

    fn input_waiting_after_a_late_frame_goes_before_the_hosts_work(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 42);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        engine
            .set_input_focus(xproto::InputFocus::PARENT, xid, x11rb::CURRENT_TIME)
            .unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(50));

        let heard = Rc::new(RefCell::new(Vec::new()));
        window.on_input(Box::new({
            let heard = heard.clone();
            move |input| {
                match input {
                    PlatformInput::KeyDown(_) => heard.borrow_mut().push("key"),
                    PlatformInput::MouseDown(_) => heard.borrow_mut().push("click"),
                    _ => {}
                }
                DispatchEventResult::default()
            }
        }));
        let window = Rc::new(window);
        let late_frames = Rc::new(Cell::new(0));
        let (person, _) = x11rb::connect(None).expect("an X connection for the input");
        window.on_request_frame(Box::new({
            let (window, late_frames) = (Rc::downgrade(&window), late_frames.clone());
            move |_| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                window.schedule_frame();
                if late_frames.get() == 0 {
                    click_at(&person, xid, 40, 40);
                    press_key(&person);
                    std::thread::sleep(Duration::from_millis(500));
                }
                late_frames.set(late_frames.get() + 1);
            }
        }));
        window.schedule_frame();
        host.pump_until(|| late_frames.get() > 0, "a late frame");
        assert_eq!(late_frames.get(), 1);
        assert!(
            !host.tasks.borrow().is_empty(),
            "a frame that is due again lets the host's work run first"
        );
        assert_eq!(
            *heard.borrow(),
            ["click", "key"],
            "input that waited for the frame is handled before the host's work"
        );
        host.pump_until(|| late_frames.get() > 3, "frames to go on");

        drop(window);
        host.pump_for(Duration::from_millis(50));
    }

    fn a_window_builds_no_pipelines_until_it_draws(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let start = gpui_wgpu::pipelines_built_on_this_thread();
        let built = || gpui_wgpu::pipelines_built_on_this_thread() - start;
        let (window, xid) = open_window(platform, 41);
        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        assert_eq!(built(), 0, "opening a window builds no pipelines");
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");

        let canvas = scaled([0., 0., 800., 600.], window.scale_factor());
        let shows = |color: u32| {
            let mut scene = Scene::default();
            scene.insert_primitive(Quad {
                bounds: canvas,
                content_mask: ContentMask { bounds: canvas },
                background: Hsla::from(rgba(color)).into(),
                ..Default::default()
            });
            scene.finish();
            window.draw(&scene);
            let image = engine
                .get_image(xproto::ImageFormat::Z_PIXMAP, xid, 40, 40, 1, 1, !0)
                .unwrap()
                .reply()
                .expect("the window's pixels");
            image.data[..3] == color.to_le_bytes()[1..]
        };
        host.pump_until(|| shows(0x2060C0FF), "a transparent window's first frame");
        assert!(built() <= 2, "the first frame builds only what it draws");
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        host.pump_until(
            || shows(0xC06020FF),
            "a new frame after the window turns opaque",
        );
        assert!(built() <= 4, "a new opacity rebuilds only what is drawn");

        drop(window);
        host.pump_for(Duration::from_millis(50));
    }

    fn a_page_waits_for_its_window_while_another_app_has_the_keys(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 40);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let page = create_page(engine);
        let id = NativeViewId::for_test(40);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment = unsafe { window.attach_native_view(id, view) }.expect("a page attaches");
        window.draw(&scene_with_page(id, window.scale_factor()));
        host.pump_until(|| is_viewable(engine, page), "the page to show");
        let other_app = create_page(engine);
        engine.map_window(other_app).unwrap();
        engine.sync().unwrap();
        let focus = || engine.get_input_focus().unwrap().reply().unwrap().focus;

        focus_window(host, engine, xid);
        focus_window(host, engine, other_app);
        assert!(window.keys_are_elsewhere());
        window.set_focused_native_view(Some(id));
        host.pump_for(Duration::from_millis(50));
        assert_eq!(focus(), other_app, "another app keeps the keys");
        focus_window(host, engine, xid);
        assert_eq!(focus(), page, "the page gets them when its window returns");
        assert!(
            !window.keys_are_elsewhere(),
            "a page's keys are its window's"
        );

        window.set_focused_native_view(None);
        engine
            .warp_pointer(x11rb::NONE, xid, 0, 0, 0, 0, 40, 40)
            .unwrap();
        focus_window(host, engine, xproto::InputFocus::POINTER_ROOT.into());
        assert!(!window.keys_are_elsewhere(), "no window has the keys");
        window.set_focused_native_view(Some(id));
        host.pump_for(Duration::from_millis(50));
        assert_eq!(focus(), page, "so the page takes them");

        focus_window(host, engine, engine.setup().roots[0].root);
        drop(attachment);
        drop(window);
        engine.destroy_window(page).unwrap();
        engine.destroy_window(other_app).unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(50));
    }

    fn a_late_answer_for_one_page_leaves_the_focus_on_the_next(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 45);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        focus_window(host, engine, xid);
        let scale = window.scale_factor();
        let focused = Rc::new(RefCell::new(Vec::new()));
        window.on_native_view_focused(Box::new({
            let focused = focused.clone();
            move |id| focused.borrow_mut().push(id)
        }));
        let attach = |id: u64| {
            let page = create_page(engine);
            let id = NativeViewId::for_test(id);
            let view = NonNull::new(page as usize as *mut c_void).unwrap();
            let attachment =
                unsafe { window.attach_native_view(id, view) }.expect("a page attaches");
            (id, page, attachment)
        };
        let (first, first_page, _first) = attach(45);
        let (second, second_page, _second) = attach(46);
        window.draw(&scene_with_page(first, scale));
        host.pump_until(|| is_viewable(engine, first_page), "the first page to show");
        focused.borrow_mut().clear();

        let wake_ardia = || {
            engine
                .change_property8(
                    xproto::PropMode::REPLACE,
                    xid,
                    xproto::AtomEnum::WM_CLIENT_MACHINE,
                    xproto::AtomEnum::STRING,
                    b"localhost",
                )
                .unwrap();
            engine.sync().unwrap();
        };
        window.set_focused_native_view(Some(first));
        window.set_focused_native_view(Some(second));
        assert_eq!(
            engine.get_input_focus().unwrap().reply().unwrap().focus,
            first_page,
            "the second page isn't on screen, so the first still has the keys"
        );
        wake_ardia();
        host.pump_for(Duration::from_millis(100));
        assert!(
            focused.borrow().is_empty(),
            "X answered Ardia's own request, nobody chose the first page"
        );
        window.draw(&scene_with_page(second, scale));
        host.pump_until(
            || is_viewable(engine, second_page),
            "the second page to show",
        );
        host.pump_for(Duration::from_millis(100));
        assert_eq!(
            engine.get_input_focus().unwrap().reply().unwrap().focus,
            second_page,
            "the second page gets the keys once it shows"
        );

        window.set_focused_native_view(Some(first));
        window.set_focused_native_view(None);
        host.pump_for(Duration::from_millis(100));
        focused.borrow_mut().clear();
        engine
            .set_input_focus(xproto::InputFocus::PARENT, second_page, x11rb::CURRENT_TIME)
            .unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(100));
        assert_eq!(
            *focused.borrow(),
            [second],
            "a page that takes the keys itself still gets GPUI's focus"
        );
    }

    fn keys_nobody_holds_follow_the_pointer_out_of_ardia_and_back(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        if window_manager_gives_out_keys(engine) {
            eprintln!("attached_linux: unheld keys skipped, a window manager gives out the keys");
            return;
        }
        let root = engine.setup().roots[0].root;
        let nobody = u32::from(xproto::InputFocus::POINTER_ROOT);
        let (window, xid) = open_window(platform, 44);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let scale = window.scale_factor();
        let gpui_keys = Rc::new(Cell::new(0));
        window.on_input(Box::new({
            let gpui_keys = gpui_keys.clone();
            move |input| {
                if matches!(input, PlatformInput::KeyDown(_)) {
                    gpui_keys.set(gpui_keys.get() + 1);
                }
                DispatchEventResult::default()
            }
        }));
        let focused_page = Rc::new(Cell::new(None));
        window.on_native_view_focused(Box::new({
            let focused_page = focused_page.clone();
            move |id| focused_page.set(Some(id))
        }));
        let page = create_page(engine);
        let id = NativeViewId::for_test(44);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment = unsafe { window.attach_native_view(id, view) }.expect("a page attaches");
        window.draw(&scene_with_page(id, scale));
        host.pump_until(|| is_viewable(engine, page), "the page to show");
        let other_app = create_page(engine);
        engine.map_window(other_app).unwrap();
        engine.sync().unwrap();

        let focus = || engine.get_input_focus().unwrap().reply().unwrap().focus;
        let point_at = |x: i16, y: i16| {
            fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((x, y)));
        };
        let inside = device([150., 150., 0., 0.], scale);
        let on_page = engine
            .translate_coordinates(xid, root, inside[0] as i16, inside[1] as i16)
            .unwrap()
            .reply()
            .unwrap();
        let settle = || host.pump_for(Duration::from_millis(100));
        let field_takes_focus = || {
            window.leave_keys_to_pointer(false);
            window.set_focused_native_view(None);
            settle();
        };

        engine
            .configure_window(
                other_app,
                &xproto::ConfigureWindowAux::new()
                    .x(700)
                    .y(700)
                    .width(100)
                    .height(100)
                    .stack_mode(xproto::StackMode::ABOVE),
            )
            .unwrap();
        let point_at_ardia = || {
            point_at(on_page.dst_x, on_page.dst_y);
            settle();
        };
        let point_at_other_app = || {
            point_at(750, 750);
            settle();
        };
        let type_key = || {
            settle();
            engine_events(engine);
            gpui_keys.set(0);
            press_key(engine);
            settle();
            let heard = engine_events(engine);
            let hears = |window: xproto::Window| {
                heard
                    .iter()
                    .filter(|event| matches!(event, Event::KeyPress(key) if key.event == window))
                    .count()
            };
            (gpui_keys.get(), hears(page), hears(other_app))
        };
        const ARDIA: (usize, usize, usize) = (1, 0, 0);
        const PAGE_HEARS: (usize, usize, usize) = (0, 1, 0);
        const OTHER_APP: (usize, usize, usize) = (0, 0, 1);
        let click_page = || {
            focused_page.set(None);
            click_at(engine, xid, inside[0] as i16, inside[1] as i16);
            settle();
            if let Some(id) = focused_page.get() {
                window.set_focused_native_view(Some(id));
                settle();
            }
        };

        point_at_ardia();
        focus_window(host, engine, nobody);
        click_page();
        assert_eq!(type_key(), PAGE_HEARS, "a clicked page takes the keys");
        point_at_other_app();
        assert_eq!(
            type_key(),
            OTHER_APP,
            "after a click, keys follow the pointer to another app"
        );
        point_at_ardia();
        assert_eq!(type_key(), PAGE_HEARS, "and come back with it");

        window.draw(&Scene::default());
        host.pump_until(|| !is_viewable(engine, page), "the clicked page to hide");
        settle();
        assert_ne!(focus(), nobody, "Ardia keeps the keys of a page that hides");
        point_at_other_app();
        assert_eq!(
            type_key(),
            OTHER_APP,
            "a page that hid doesn't keep keys from another app"
        );
        point_at_ardia();
        assert_eq!(focus(), nobody, "a hidden page doesn't take them again");
        window.draw(&scene_with_page(id, scale));
        host.pump_until(|| is_viewable(engine, page), "the page to show again");

        window.set_focused_native_view(None);
        focus_window(host, engine, nobody);
        point_at_other_app();
        window.set_focused_native_view(Some(id));
        settle();
        assert!(window.keys_are_elsewhere(), "the keys go to another app");
        assert_eq!(
            type_key(),
            OTHER_APP,
            "a page that opens doesn't take keys from another app"
        );
        point_at_ardia();
        assert_eq!(
            type_key(),
            PAGE_HEARS,
            "it gets them once the pointer comes"
        );

        focus_window(host, engine, nobody);
        field_takes_focus();
        assert_eq!(type_key(), ARDIA, "Ardia's field takes the keys");
        point_at_other_app();
        assert_eq!(
            type_key(),
            OTHER_APP,
            "with a field open, keys follow the pointer to another app"
        );
        point_at_ardia();
        assert_eq!(type_key(), ARDIA, "the open field takes them again");
        window.leave_keys_to_pointer(true);
        window.set_focused_native_view(None);
        settle();
        assert_eq!(focus(), nobody, "a closed field gives the keys back");

        field_takes_focus();
        assert_eq!(type_key(), ARDIA, "a field takes the keys once more");
        focus_window(host, engine, other_app);
        point_at_other_app();
        assert_eq!(
            focus(),
            other_app,
            "another app that took the keys itself keeps them"
        );
        point_at_ardia();
        field_takes_focus();
        click_page();
        assert_eq!(
            focus(),
            other_app,
            "also when the pointer and a click come back to Ardia"
        );

        point_at_other_app();
        focus_window(host, engine, nobody);
        field_takes_focus();
        assert_eq!(
            focus(),
            nobody,
            "keys going to an app under the pointer stay there"
        );

        point_at_ardia();
        focus_window(host, engine, nobody);
        let redirect_root = |mask: xproto::EventMask| {
            engine
                .change_window_attributes(
                    root,
                    &xproto::ChangeWindowAttributesAux::new().event_mask(mask),
                )
                .unwrap()
                .check()
                .unwrap();
        };
        redirect_root(xproto::EventMask::SUBSTRUCTURE_REDIRECT);
        field_takes_focus();
        click_page();
        assert_eq!(
            focus(),
            nobody,
            "a window manager gives out the keys itself"
        );
        redirect_root(xproto::EventMask::NO_EVENT);

        focus_window(host, engine, root);
        drop(attachment);
        drop(window);
        engine.destroy_window(page).unwrap();
        engine.destroy_window(other_app).unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(50));
    }

    fn a_key_grab_never_activates_the_window_under_the_pointer(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        if window_manager_gives_out_keys(engine) {
            eprintln!("attached_linux: key grab skipped, a window manager gives out the keys");
            return;
        }
        let key: u8 = 38;
        let root = engine.setup().roots[0].root;
        let (window, xid) = open_window(platform, 9210);
        host.pump_until(|| is_viewable(engine, xid), "the window to map");
        let app = create_page(engine);
        let place = xproto::ConfigureWindowAux::new().x(1000).y(700);
        engine.configure_window(app, &place).unwrap();
        engine.map_window(app).unwrap();
        focus_window(host, engine, app);
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((100, 100)));
        host.pump_for(Duration::from_millis(50));
        let turns = Rc::new(RefCell::new(Vec::new()));
        let turned = turns.clone();
        window.on_active_status_change(Box::new(move |active| turned.borrow_mut().push(active)));

        let (any, grab) = (xproto::ModMask::ANY, xproto::GrabMode::ASYNC);
        let shortcut = engine.grab_key(false, root, any, key, grab, grab).unwrap();
        shortcut.check().unwrap();
        let press_and_release = |during_the_grab: &dyn Fn()| {
            fake_pointer(engine, xproto::KEY_PRESS_EVENT, key, None);
            during_the_grab();
            host.pump_for(Duration::from_millis(50));
            fake_pointer(engine, xproto::KEY_RELEASE_EVENT, key, None);
            host.pump_for(Duration::from_millis(50));
        };
        press_and_release(&|| {});
        assert!(
            turns.borrow().is_empty(),
            "another app still has the keyboard"
        );
        press_and_release(&|| focus_window(host, engine, xid));
        assert_eq!(turns.borrow().last(), Some(&true), "focus moved for real");
        press_and_release(&|| focus_window(host, engine, app));
        assert_eq!(turns.borrow().last(), Some(&false), "and moved back");
        engine.ungrab_key(key, root, any).unwrap();
        engine.destroy_window(app).unwrap();
        engine.sync().unwrap();
    }

    fn a_popup_borrows_the_keyboard_from_another_app(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        if window_manager_gives_out_keys(engine) {
            eprintln!(
                "attached_linux: borrowed keyboard skipped, a window manager gives out the keys"
            );
            return;
        }
        let (key, wheel): (u8, u8) = (38, 5);
        let nobody = u32::from(xproto::InputFocus::POINTER_ROOT);
        let (app, third) = (create_page(engine), create_page(engine));
        for (window, x) in [(app, 1000), (third, 1100)] {
            let place = xproto::ConfigureWindowAux::new().x(x).y(700);
            engine.configure_window(window, &place).unwrap();
            engine.map_window(window).unwrap();
        }
        let focus = || engine.get_input_focus().unwrap().reply().unwrap().focus;
        let settle = || host.pump_for(Duration::from_millis(50));
        let key_time = || {
            engine_events(engine).iter().find_map(|event| match event {
                Event::KeyPress(event) => Some(event.time),
                _ => None,
            })
        };
        let type_key = || {
            engine_events(engine);
            for kind in [xproto::KEY_PRESS_EVENT, xproto::KEY_RELEASE_EVENT] {
                fake_pointer(engine, kind, key, None);
            }
            settle();
            key_time()
        };
        let (heard, turns) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
        let open = |id| {
            focus_window(host, engine, app);
            let mut params = window_params();
            params.kind = WindowKind::PopUp;
            let (popup, xid) = open_window_with(platform, id, params);
            let (hears, turned) = (heard.clone(), turns.clone());
            popup.on_input(Box::new(move |input| {
                hears.set(hears.get() || matches!(input, PlatformInput::KeyDown(_)));
                DispatchEventResult::default()
            }));
            popup.on_active_status_change(Box::new(move |_| turned.set(turned.get() + 1)));
            turns.set(0);
            host.pump_until(|| is_viewable(engine, xid), "the popup to map");
            settle();
            assert!(
                type_key().is_some(),
                "a popup nobody activated leaves the keys alone"
            );
            click_at(engine, third, 5, 5);
            popup.activate();
            host.pump_until(|| turns.get() > 0, "the popup to become active");
            settle();
            let kept = turns.get() == 1 && focus() == xid;
            assert!(
                kept,
                "a click from before the popup had the keyboard leaves it active"
            );
            (popup, xid)
        };

        let (popup, xid) = open(9201);
        assert!(
            type_key().is_none() && heard.get(),
            "only the popup hears the key"
        );
        popup.activate();
        let root = engine.setup().roots[0].root;
        let (any, grab) = (xproto::ModMask::ANY, xproto::GrabMode::ASYNC);
        let _shortcut = engine.grab_key(false, root, any, key, grab, grab);
        let lost_since = gpui_platform::x11_popup_lost_keyboard_since;
        let shortcut = type_key().expect("a global shortcut goes to its owner");
        assert!(!lost_since(shortcut), "and leaves the popup the keyboard");
        engine.ungrab_key(key, root, any).unwrap();
        click_at(engine, xid, 50, 50);
        settle();
        click_button_at(engine, app, 5, 5, wheel);
        settle();
        let unmanaged = xproto::ChangeWindowAttributesAux::new().override_redirect(1);
        engine.change_window_attributes(third, &unmanaged).unwrap();
        let kind = atom(engine, b"_NET_WM_WINDOW_TYPE");
        let (replace, value) = (xproto::PropMode::REPLACE, xproto::AtomEnum::ATOM);
        let _menu = engine.change_property32(replace, third, kind, value, &[kind]);
        click_at(engine, third, 5, 5);
        settle();
        engine.delete_property(third, kind).unwrap();
        assert!(
            turns.get() == 1 && focus() == xid,
            "a global shortcut, a click in the popup or a menu and the wheel leave it active"
        );
        click_at(engine, app, 5, 5);
        host.pump_until(|| turns.get() == 2, "a click elsewhere to end it");
        assert_eq!(focus(), app, "and give the keyboard back");
        drop(popup);

        drop(open(9202));
        assert_eq!(focus(), app, "closing the popup gives the keyboard back");

        let (popup, _) = open(9203);
        focus_window(host, engine, third);
        popup.activate();
        let (revert_to, now) = (xproto::InputFocus::PARENT, x11rb::CURRENT_TIME);
        engine.set_input_focus(revert_to, app, now).unwrap();
        engine.sync().unwrap();
        drop(popup);
        assert_eq!(focus(), app, "without the keyboard it moves nothing");

        let (popup, _) = open(9207);
        let _shortcut = engine.grab_key(false, root, any, key, grab, grab);
        fake_pointer(engine, xproto::KEY_PRESS_EVENT, key, None);
        engine.set_input_focus(revert_to, app, now).unwrap();
        fake_pointer(engine, xproto::KEY_RELEASE_EVENT, key, None);
        engine.ungrab_key(key, root, any).unwrap();
        let shortcut = key_time().expect("the shortcut's owner hears it");
        host.pump_until(|| turns.get() == 2, "the shortcut to take the keyboard");
        settle();
        let next = type_key().expect("the first app has the keys again");
        assert!(lost_since(shortcut) && !lost_since(next));
        drop(popup);

        let (manager, _) = x11rb::connect(None).expect("an X connection for the window manager");
        let manage = xproto::ChangeWindowAttributesAux::new()
            .event_mask(xproto::EventMask::SUBSTRUCTURE_REDIRECT);
        let managed = manager.change_window_attributes(root, &manage).unwrap();
        managed.check().unwrap();
        for (id, clicked, next) in [(9204, third, nobody), (9205, app, app)] {
            let (_popup, _) = open(id);
            click_at(engine, clicked, 5, 5);
            host.pump_until(|| turns.get() == 2, "a click elsewhere to end it");
            assert_eq!(focus(), next, "a window manager picks another app itself");
        }
        drop(manager);

        let (popup, _) = open(9206);
        engine.destroy_window(app).unwrap();
        engine.destroy_window(third).unwrap();
        engine.sync().unwrap();
        drop(popup);
        assert_eq!(focus(), nobody, "with that app gone nobody holds the keys");
    }

    fn openbox_refocusing_a_window_never_blurs_its_page(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
    ) {
        let (x, _) = x11rb::connect(None).unwrap();
        let manager = fake_window_manager(&x, b"Openbox");
        let (window, xid) = open_window(platform, 16723);
        host.pump_until(|| is_viewable(&x, xid), "the window to map");
        let page = create_page(&x);
        let id = NativeViewId::for_test(16723);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment = unsafe { window.attach_native_view(id, view) }.unwrap();
        window.draw(&scene_with_page(id, window.scale_factor()));
        host.pump_until(|| is_viewable(&x, page), "the page to show");
        let protocols = atom(&x, b"WM_PROTOCOLS");
        let take = atom(&x, b"WM_TAKE_FOCUS");
        let direct = x11rb::properties::WmHints::get(&x, xid)
            .unwrap()
            .reply()
            .unwrap()
            .and_then(|h| h.input)
            .unwrap_or(true);
        let notify = x
            .get_property(false, xid, protocols, xproto::AtomEnum::ATOM, 0, 32)
            .unwrap()
            .reply()
            .unwrap()
            .value32()
            .unwrap()
            .any(|a| a == take);
        let offer = || {
            if direct {
                x.set_input_focus(xproto::InputFocus::POINTER_ROOT, xid, x11rb::CURRENT_TIME)
                    .unwrap();
            }
            if notify {
                let event = xproto::ClientMessageEvent::new(
                    32,
                    xid,
                    protocols,
                    [take, x11rb::CURRENT_TIME, 0, 0, 0],
                );
                x.send_event(false, xid, xproto::EventMask::NO_EVENT, event)
                    .unwrap();
            }
            x.sync().unwrap();
        };
        let focus = || x.get_input_focus().unwrap().reply().unwrap().focus;
        let other = create_page(&x);
        x.map_window(other).unwrap();
        focus_window(host, &x, other);
        window.set_focused_native_view(Some(id));
        offer();
        host.pump_until(
            || focus() == page,
            "Openbox activating the page from another window",
        );
        while x.poll_for_event().unwrap().is_some() {}
        for _ in 0..2 {
            offer();
            host.pump_for(Duration::from_millis(50));
            x.sync().unwrap();
            while let Some(event) = x.poll_for_event().unwrap() {
                assert!(
                    !matches!(event, Event::FocusOut(e) if e.event == page),
                    "even a momentary blur dismisses a select popup"
                );
            }
            assert_eq!(focus(), page);
        }
        focus_window(host, &x, x.setup().roots[0].root);
        drop(attachment);
        drop(window);
        x.destroy_window(page).unwrap();
        x.destroy_window(other).unwrap();
        remove_fake_window_manager(&x, manager);
    }

    fn a_window_manager_can_give_a_dialog_the_keys_after_ardia_moved_them(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
    ) {
        let (manager, _) = x11rb::connect(None).expect("an X connection for the window manager");
        let (window, xid) = open_window(platform, 43);
        host.pump_until(|| is_viewable(&manager, xid), "the GPUI window to map");
        manager
            .change_window_attributes(
                xid,
                &xproto::ChangeWindowAttributesAux::new()
                    .event_mask(xproto::EventMask::PROPERTY_CHANGE),
            )
            .unwrap();
        let page = create_page(&manager);
        let id = NativeViewId::for_test(43);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment = unsafe { window.attach_native_view(id, view) }.expect("a page attaches");
        window.draw(&scene_with_page(id, window.scale_factor()));
        host.pump_until(|| is_viewable(&manager, page), "the page to show");
        let dialog = create_page(&manager);
        manager.map_window(dialog).unwrap();
        manager.sync().unwrap();
        let focus = || manager.get_input_focus().unwrap().reply().unwrap().focus;
        let atom = |name: &[u8]| {
            let cookie = manager.intern_atom(false, name).unwrap();
            cookie.reply().unwrap().atom
        };
        let (focus_moved, clock) = (atom(b"_ARDIA_FOCUS_MOVED"), atom(b"_TEST_CLOCK"));
        let ask_time = || {
            manager
                .change_property8(
                    xproto::PropMode::APPEND,
                    xid,
                    clock,
                    xproto::AtomEnum::STRING,
                    &[],
                )
                .unwrap();
        };
        ask_time();
        let last_time_seen = Cell::new(x11rb::CURRENT_TIME);
        let times_told = || {
            manager.sync().unwrap();
            let mut told = 0;
            while let Some(event) = manager.poll_for_event().unwrap() {
                if let Event::PropertyNotify(event) = event {
                    last_time_seen.set(event.time);
                    told += usize::from(event.atom == focus_moved);
                }
            }
            told
        };
        let (engine, _) = x11rb::connect(None).expect("an X connection for the engine");
        let page_from_gpui = || window.set_focused_native_view(Some(id));
        let fields_from_gpui = || window.set_focused_native_view(None);
        let page_from_the_engine = || {
            engine
                .set_input_focus(xproto::InputFocus::PARENT, page, x11rb::CURRENT_TIME)
                .unwrap();
            engine.sync().unwrap();
        };
        let moves: [(&str, &dyn Fn()); 3] = [
            ("GPUI to the page", &page_from_gpui),
            ("GPUI to its own fields", &fields_from_gpui),
            ("the engine to the page", &page_from_the_engine),
        ];

        for (from, move_focus) in moves {
            focus_window(host, &manager, xid);
            times_told();
            move_focus();
            host.pump_for(Duration::from_millis(300));
            assert_ne!(focus(), dialog);
            let told = times_told();
            assert_ne!(last_time_seen.get(), x11rb::CURRENT_TIME);
            manager
                .set_input_focus(xproto::InputFocus::PARENT, dialog, last_time_seen.get())
                .unwrap();
            manager.sync().unwrap();
            assert_eq!(focus(), dialog, "the dialog gets the keys after {from}");
            assert_eq!(told, 1, "the window manager hears of {from} once");
        }

        let time_now = || {
            ask_time();
            times_told();
            last_time_seen.get()
        };
        for (keys_go_to, page_has_them) in [("the page", true), ("its own fields", false)] {
            window.set_focused_native_view(page_has_them.then_some(id));
            focus_window(host, &manager, dialog);
            manager
                .set_input_focus(xproto::InputFocus::PARENT, xid, time_now())
                .unwrap();
            manager.sync().unwrap();
            std::thread::sleep(Duration::from_millis(20));
            let asked_for_the_dialog = time_now();
            std::thread::sleep(Duration::from_millis(20));
            host.pump_for(Duration::from_millis(100));
            assert_ne!(focus(), xid, "Ardia moved the keys to {keys_go_to}");
            assert_eq!(focus() == page, page_has_them);
            manager
                .set_input_focus(xproto::InputFocus::PARENT, dialog, asked_for_the_dialog)
                .unwrap();
            manager.sync().unwrap();
            assert_eq!(
                focus(),
                dialog,
                "a request already on its way beats Ardia's move to {keys_go_to}"
            );
        }

        focus_window(host, &manager, xid);
        page_from_gpui();
        host.pump_for(Duration::from_millis(50));
        assert_eq!(focus(), page, "the page has the keys before teardown");
        let asked_for_the_dialog = time_now();
        host.pump_until(
            || time_now() != asked_for_the_dialog,
            "the X clock to advance",
        );
        drop(attachment);
        assert_ne!(
            focus(),
            x11rb::NONE,
            "GPUI keeps the keys until the dialog gets them"
        );
        manager
            .set_input_focus(xproto::InputFocus::PARENT, dialog, asked_for_the_dialog)
            .unwrap();
        manager.sync().unwrap();
        assert_eq!(focus(), dialog, "a pending request survives page teardown");

        focus_window(host, &manager, manager.setup().roots[0].root);
        drop(window);
        manager.destroy_window(page).unwrap();
        manager.destroy_window(dialog).unwrap();
        manager.sync().unwrap();
        host.pump_for(Duration::from_millis(50));
    }

    fn transient_for(engine: &RustConnection, window: xproto::Window) -> Option<xproto::Window> {
        engine
            .get_property(
                false,
                window,
                xproto::AtomEnum::WM_TRANSIENT_FOR,
                xproto::AtomEnum::WINDOW,
                0,
                1,
            )
            .unwrap()
            .reply()
            .unwrap()
            .value32()
            .and_then(|mut values| values.next())
    }

    fn a_release_waits_for_what_the_server_sends_after_it(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        const A: u8 = 38;
        const S: u8 = 39;
        const DOWN: u8 = xproto::KEY_PRESS_EVENT;
        const UP: u8 = xproto::KEY_RELEASE_EVENT;
        let (window, xid) = open_window(platform, 9301);
        host.pump_until(|| is_viewable(engine, xid), "the window to map");
        let heard = Rc::new(RefCell::new(String::new()));
        window.on_input(Box::new({
            let heard = heard.clone();
            move |input| {
                let (sign, key) = match input {
                    PlatformInput::KeyDown(event) => ("+", event.keystroke.key),
                    PlatformInput::KeyUp(event) => ("-", event.keystroke.key),
                    _ => return DispatchEventResult::default(),
                };
                heard.borrow_mut().push_str(&format!("{sign}{key} "));
                DispatchEventResult::default()
            }
        }));
        let root = engine.setup().roots[0].root;
        type Key = (u8, u8, u32);
        let hears = |first: Key, later: &[Key], expected: &str| {
            let keys = later.to_vec();
            let server = std::thread::spawn(move || {
                let (server, _) = x11rb::connect(None).expect("a connection that sends keys");
                let send = |(response_type, detail, time)| {
                    let key = xproto::KeyPressEvent {
                        response_type,
                        detail,
                        time,
                        root,
                        event: xid,
                        same_screen: true,
                        ..Default::default()
                    };
                    server
                        .send_event(false, xid, xproto::EventMask::NO_EVENT, key)
                        .unwrap();
                    server.sync().unwrap();
                };
                server.grab_server().unwrap();
                send(first);
                std::thread::sleep(Duration::from_millis(50));
                keys.into_iter().for_each(send);
                server.ungrab_server().unwrap();
                server.sync().unwrap();
            });
            host.pump_until(|| server.is_finished(), "the keys to be sent");
            host.pump_until(|| heard.borrow().len() >= expected.len(), "every key");
            host.pump_for(Duration::from_millis(50));
            assert_eq!(heard.take(), expected, "{first:?} {later:?}");
        };
        hears((DOWN, A, 1000), &[(DOWN, S, 1100)], "+a +s ");
        hears((UP, S, 1400), &[(DOWN, S, 1400)], "+s ");
        hears((UP, A, 1420), &[(UP, S, 1420)], "-a -s ");
        hears((DOWN, A, 1500), &[(UP, A, 1540)], "+a -a ");
        hears((DOWN, A, 1600), &[(DOWN, S, 1610)], "+a +s ");
        hears(
            (UP, A, 1660),
            &[(DOWN, A, 1660), (UP, S, 1680), (DOWN, S, 1680)],
            "+a +s ",
        );
        hears((UP, A, 1700), &[(DOWN, S, 1700)], "-a +s ");
        hears((UP, S, 1800), &[(UP, S, 1900)], "-s -s ");
        hears(
            (DOWN, A, 2000),
            &[(UP, A, 2000), (DOWN, A, 2000), (UP, A, 2000)],
            "+a -a +a -a ",
        );
        drop(window);
        host.pump_for(Duration::from_millis(50));
    }

    fn focus_window(host: &PollLoop, engine: &RustConnection, xid: xproto::Window) {
        engine
            .set_input_focus(xproto::InputFocus::PARENT, xid, x11rb::CURRENT_TIME)
            .unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(100));
    }

    fn a_window_opened_without_focus_goes_below_the_one_used_last(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let root = engine.setup().roots[0].root;
        let atom = |name: &[u8]| {
            let cookie = engine.intern_atom(false, name).unwrap();
            cookie.reply().unwrap().atom
        };
        let [user_time, state, hidden] = [
            &b"_NET_WM_USER_TIME"[..],
            b"_NET_WM_STATE",
            b"_NET_WM_STATE_HIDDEN",
        ]
        .map(atom);
        let open = |id, focus, kind| {
            let params = WindowParams {
                focus,
                kind,
                ..window_params()
            };
            let opened = open_window_with(platform, id, params);
            host.pump_for(Duration::from_millis(50));
            engine.sync().unwrap();
            opened
        };
        let order = |ours: &[xproto::Window]| {
            let mut children = engine.query_tree(root).unwrap().reply().unwrap().children;
            children.retain(|window| ours.contains(window));
            children
        };
        let given_user_time = |window| {
            let cookie = engine
                .get_property(false, window, user_time, xproto::AtomEnum::CARDINAL, 0, 1)
                .unwrap();
            cookie.reply().unwrap().value32().and_then(|mut v| v.next())
        };

        let (first, a) = open(9201, true, WindowKind::Normal);
        let (_second, b) = open(9202, false, WindowKind::Normal);
        assert_eq!(order(&[a, b]), [b, a], "a restored window stays behind");
        assert_eq!(given_user_time(a), None);
        assert_eq!(given_user_time(b), Some(0));

        let (third, c) = open(9203, true, WindowKind::Normal);
        let (_fourth, d) = open(9204, false, WindowKind::Normal);
        assert_eq!(
            order(&[a, b, c, d]),
            [b, a, d, c],
            "below the newest window"
        );

        focus_window(host, engine, a);
        let (_fifth, e) = open(9205, false, WindowKind::Normal);
        assert_eq!(
            order(&[a, d, e]),
            [e, a, d],
            "below the window with the keys"
        );

        let (popup, p) = open(9206, false, WindowKind::PopUp);
        assert_eq!(order(&[a, c, p]), [a, c, p], "a popup opens on top");
        assert_eq!(given_user_time(p), None);
        focus_window(host, engine, p);
        let (_tenth, j) = open(9211, false, WindowKind::Normal);
        assert_eq!(
            order(&[a, j, p]),
            [j, a, p],
            "a popup with the keys is no browser window"
        );
        drop(popup);

        focus_window(host, engine, c);
        let set_state = |window, states: &[xproto::Atom]| {
            engine
                .change_property32(
                    xproto::PropMode::REPLACE,
                    window,
                    state,
                    xproto::AtomEnum::ATOM,
                    states,
                )
                .unwrap();
            engine.sync().unwrap();
            host.pump_for(Duration::from_millis(50));
        };
        set_state(c, &[hidden]);
        let (_sixth, f) = open(9207, false, WindowKind::Normal);
        assert_eq!(order(&[a, c, f]), [a, c, f], "never below a minimized one");

        focus_window(host, engine, a);
        drop(first);
        host.pump_for(Duration::from_millis(50));
        let (seventh, g) = open(9208, false, WindowKind::Normal);
        assert_eq!(order(&[c, g]), [c, g], "nothing to go below once it closed");

        focus_window(host, engine, g);
        let redirect = |mask| {
            let attributes = xproto::ChangeWindowAttributesAux::new().event_mask(mask);
            let cookie = engine.change_window_attributes(root, &attributes).unwrap();
            cookie.check().unwrap();
        };
        redirect(xproto::EventMask::SUBSTRUCTURE_REDIRECT);
        engine_events(engine);
        let (_eighth, h) = open(9209, false, WindowKind::Normal);
        let heard = |window| {
            host.pump_for(Duration::from_millis(50));
            let mut heard = engine_events(engine);
            heard.retain(|event| match event {
                Event::MapRequest(event) => event.window == window,
                Event::ConfigureRequest(event) => event.window == window,
                _ => false,
            });
            heard
        };
        let asks_to_open_below = |window| {
            assert!(
                matches!(
                    heard(window)[..],
                    [Event::ConfigureRequest(_), Event::MapRequest(_)]
                ),
                "a window manager hears nothing more until it shows the window"
            );
        };
        asks_to_open_below(h);
        engine.map_window(h).unwrap();
        engine.sync().unwrap();
        let [Event::ConfigureRequest(asked)] = heard(h)[..] else {
            panic!("a window manager hears once where the shown window belongs");
        };
        assert_eq!(
            (asked.sibling, asked.stack_mode, asked.value_mask),
            (
                g,
                xproto::StackMode::BELOW,
                xproto::ConfigWindow::SIBLING | xproto::ConfigWindow::STACK_MODE
            )
        );

        let (eleventh, k) = open(9212, false, WindowKind::Normal);
        asks_to_open_below(k);
        eleventh.activate();
        engine.map_window(k).unwrap();
        engine.sync().unwrap();
        assert!(heard(k).is_empty(), "activating a window ends its wait");

        let (_thirteenth, m) = open(9214, false, WindowKind::Normal);
        asks_to_open_below(m);
        set_state(g, &[hidden]);
        engine.map_window(m).unwrap();
        engine.sync().unwrap();
        assert!(
            heard(m).is_empty(),
            "the window to go below was minimized before this one showed"
        );
        set_state(g, &[]);

        let (_twelfth, l) = open(9213, false, WindowKind::Normal);
        asks_to_open_below(l);
        engine
            .warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, i16::MAX, i16::MAX)
            .unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(50));
        drop(seventh);
        host.pump_for(Duration::from_millis(50));
        engine.map_window(l).unwrap();
        engine.sync().unwrap();
        assert!(
            heard(l).is_empty(),
            "the window to go below closed before this one showed"
        );
        host.pump_for(Duration::from_millis(50));
        let (_ninth, i) = open(9210, false, WindowKind::Normal);
        engine.map_window(i).unwrap();
        engine.sync().unwrap();
        assert!(
            matches!(heard(i)[..], [Event::MapRequest(_)]),
            "a window manager never hears of a closed window"
        );
        redirect(xproto::EventMask::NO_EVENT);
        focus_window(host, engine, root);
        drop(third);
        host.pump_for(Duration::from_millis(50));
    }

    fn a_window_opened_by_a_press_tells_the_window_manager_when_it_was(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let root = engine.setup().roots[0].root;
        let user_time = atom(engine, b"_NET_WM_USER_TIME");
        let opened_at = |id, focus, kind| {
            let params = WindowParams {
                focus,
                kind,
                ..window_params()
            };
            let (_window, xid) = open_window_with(platform, id, params);
            engine.sync().unwrap();
            let cookie = engine
                .get_property(false, xid, user_time, xproto::AtomEnum::CARDINAL, 0, 1)
                .unwrap();
            cookie.reply().unwrap().value32().and_then(|mut v| v.next())
        };
        let (_settings, settings) = open_window(platform, 9301);
        host.pump_for(Duration::from_millis(50));
        focus_window(host, engine, settings);
        assert_eq!(opened_at(9302, true, WindowKind::Normal), None);

        let presses =
            xproto::ChangeWindowAttributesAux::new().event_mask(xproto::EventMask::KEY_PRESS);
        engine.change_window_attributes(settings, &presses).unwrap();
        engine_events(engine);
        press_key(engine);
        host.pump_for(Duration::from_millis(50));
        let pressed = engine_events(engine)
            .into_iter()
            .find_map(|event| match event {
                Event::KeyPress(press) => Some(press.time),
                _ => None,
            });
        assert!(pressed.is_some(), "the focused window heard the key");
        for (id, kind) in (9303..).zip([WindowKind::Normal, WindowKind::Floating]) {
            assert_eq!(opened_at(id, true, kind), pressed);
        }
        assert_eq!(opened_at(9305, true, WindowKind::PopUp), None);
        assert_eq!(
            opened_at(9306, false, WindowKind::Normal),
            Some(0),
            "a window opened without focus still asks to be left behind"
        );

        focus_window(host, engine, root);
        assert_eq!(opened_at(9307, true, WindowKind::Normal), None);
        focus_window(host, engine, settings);
        assert_eq!(
            opened_at(9308, true, WindowKind::Normal),
            None,
            "the keyboard left the window after the press and came back"
        );
        click_at(engine, settings, 40, 40);
        host.pump_for(Duration::from_millis(50));
        let clicked = opened_at(9309, true, WindowKind::Normal);
        assert!(
            clicked.is_some() && clicked != pressed,
            "a click counts as a press does: {clicked:?}"
        );

        let (browser, browser_xid) = open_window(platform, 9310);
        let page = create_page(engine);
        let id = NativeViewId::for_test(93);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment = unsafe { browser.attach_native_view(id, view) }.expect("a page attaches");
        browser.draw(&scene_with_page(id, browser.scale_factor()));
        host.pump_until(|| is_viewable(engine, page), "the page to show");
        focus_window(host, engine, browser_xid);
        click_at(engine, browser_xid, 40, 40);
        host.pump_for(Duration::from_millis(50));
        assert_eq!(
            opened_at(9311, true, WindowKind::Normal),
            None,
            "a window with a page does not hear the presses made in the page"
        );

        focus_window(host, engine, root);
        drop(attachment);
        drop(browser);
        engine.destroy_window(page).unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(50));
    }

    fn a_reused_floating_window_floats_over_the_window_it_was_brought_back_from(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (first, first_xid) = open_window(platform, 9101);
        let (second, second_xid) = open_window(platform, 9102);
        host.pump_for(Duration::from_millis(100));
        focus_window(host, engine, first_xid);
        let (settings, settings_xid) = open_window_with(
            platform,
            9103,
            WindowParams {
                kind: WindowKind::Floating,
                ..window_params()
            },
        );
        engine.sync().unwrap();
        assert_eq!(
            transient_for(engine, settings_xid),
            Some(first_xid),
            "Settings opened from the first window floats over it"
        );

        focus_window(host, engine, second_xid);
        settings.activate();
        host.pump_for(Duration::from_millis(50));
        engine.sync().unwrap();
        assert_eq!(
            transient_for(engine, settings_xid),
            Some(second_xid),
            "Settings brought back from the second window floats over that one"
        );

        drop(first);
        host.pump_for(Duration::from_millis(50));
        engine.sync().unwrap();
        assert_eq!(
            transient_for(engine, settings_xid),
            Some(second_xid),
            "closing the window Settings used to float over leaves it with its new parent"
        );
        drop(second);
        host.pump_for(Duration::from_millis(50));
        engine.sync().unwrap();
        assert_eq!(
            transient_for(engine, settings_xid),
            None,
            "closing its parent leaves Settings open with no parent"
        );
        drop(settings);
        host.pump_for(Duration::from_millis(50));
    }

    fn window_manager_gives_out_keys(engine: &RustConnection) -> bool {
        let root = engine.setup().roots[0].root;
        let root = engine.get_window_attributes(root).unwrap().reply().unwrap();
        let redirect = xproto::EventMask::SUBSTRUCTURE_REDIRECT;
        root.all_event_masks.contains(redirect)
    }

    fn window_manager_runs(engine: &RustConnection) -> bool {
        let root = engine.setup().roots[0].root;
        let check = engine
            .intern_atom(true, b"_NET_SUPPORTING_WM_CHECK")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let supporting = |window: xproto::Window| -> Option<xproto::Window> {
            engine
                .get_property(false, window, check, xproto::AtomEnum::WINDOW, 0, 1)
                .ok()?
                .reply()
                .ok()?
                .value32()?
                .next()
        };
        check != x11rb::NONE
            && supporting(root).is_some_and(|manager| supporting(manager) == Some(manager))
    }

    fn device_bounds(window: &dyn PlatformWindow) -> [i32; 4] {
        let bounds = window.bounds();
        device(
            [
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            ],
            window.scale_factor(),
        )
    }

    fn place(engine: &RustConnection, window: xproto::Window, [x, y, width, height]: [i32; 4]) {
        engine
            .configure_window(
                window,
                &xproto::ConfigureWindowAux::new()
                    .x(x)
                    .y(y)
                    .width(width as u32)
                    .height(height as u32),
            )
            .unwrap();
        engine.sync().unwrap();
    }

    fn a_window_opens_at_the_origin_it_asked_for(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let requested = [120., 90., 400., 300.];
        let (window, xid) = open_window_with(
            platform,
            41,
            WindowParams {
                bounds: Bounds::new(
                    point(px(requested[0]), px(requested[1])),
                    size(px(requested[2]), px(requested[3])),
                ),
                ..window_params()
            },
        );
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let expected = device(requested, window.scale_factor());
        let screen_root = engine.setup().roots[0].root;
        assert_eq!(
            rect_in(engine, xid, screen_root),
            expected,
            "the X server holds the window where it was asked to open"
        );
        assert_eq!(
            device_bounds(window.as_ref()),
            expected,
            "the window reports the place it was asked to open at"
        );
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn a_window_moved_and_resized_at_once_reports_where_it_is(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 3);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let tiled = [240, 160, 640, 480];
        assert_ne!(
            device_bounds(window.as_ref())[2..],
            tiled[2..],
            "the window opens at another size, so its new size shows the placement arrived"
        );
        place(engine, xid, tiled);
        host.pump_until(
            || device_bounds(window.as_ref())[2..] == tiled[2..],
            "the tiled size to reach the window",
        );
        assert_eq!(
            device_bounds(window.as_ref()),
            tiled,
            "a window moved and resized in one step, as a tiling window manager places it, reports its new place"
        );
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn initial_window_hints_match_the_requested_placement(
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let placements = [
            (WindowKind::Normal, false),
            (WindowKind::Floating, false),
            (WindowKind::Normal, true),
        ];
        for (index, (kind, restore_position)) in placements.into_iter().enumerate() {
            let params = WindowParams {
                kind,
                restore_position,
                bounds: Bounds::new(point(px(120.), px(90.)), size(px(800.), px(600.))),
                ..window_params()
            };
            let (window, xid) = unmapped_window(platform, 114 + index as u64, params);
            let hints = WmSizeHints::get_normal_hints(engine, xid)
                .unwrap()
                .reply()
                .unwrap()
                .unwrap();
            if !restore_position {
                assert!(hints.position.is_none());
                assert_eq!(hints.win_gravity, None);
                continue;
            }
            let [x, y, _, _] = device_bounds(window.as_ref());
            assert!(
                matches!(hints.position, Some((WmSizeHintsSpecification::ProgramSpecified, left, top)) if (left, top) == (x, y))
            );
            assert_eq!(hints.win_gravity, Some(xproto::Gravity::STATIC));
            window.zoom();
            assert!(!is_viewable(engine, xid));
            assert_eq!(
                window.window_bounds(),
                WindowBounds::Maximized(window.bounds())
            );
            let reply = engine
                .get_property(
                    false,
                    xid,
                    atom(engine, b"_NET_WM_STATE"),
                    xproto::AtomEnum::ATOM,
                    0,
                    u32::MAX,
                )
                .unwrap()
                .reply()
                .unwrap();
            let states: Vec<_> = reply.value32().unwrap().collect();
            for name in [
                b"_NET_WM_STATE_MAXIMIZED_VERT",
                b"_NET_WM_STATE_MAXIMIZED_HORZ",
            ] {
                assert!(states.contains(&atom(engine, name)));
            }
        }
    }

    fn maximized_and_fullscreen_windows_keep_their_normal_bounds(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let maximized = [
            atom(engine, b"_NET_WM_STATE_MAXIMIZED_VERT"),
            atom(engine, b"_NET_WM_STATE_MAXIMIZED_HORZ"),
        ];
        let fullscreen = [atom(engine, b"_NET_WM_STATE_FULLSCREEN")];
        let tiled = [1 << 6];
        queued_maximize_after_resize(host, platform, engine, &maximized);
        paired_placement_properties(host, platform, engine, &maximized, &fullscreen, &tiled);
        single_placement_property(host, platform, engine, &maximized, &fullscreen, &tiled);
    }

    fn queued_maximize_after_resize(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        maximized: &[u32],
    ) {
        for focus_queued in [false, true] {
            let (window, xid) = open_window(platform, 119 + u64::from(focus_queued));
            host.pump_until(|| is_viewable(engine, xid), "the window to map");
            place(engine, xid, [40, 60, 820, 620]);
            host.pump_until(
                || device_bounds(window.as_ref()) == [40, 60, 820, 620],
                "the initial placement",
            );
            window.confirm_window_bounds();
            let confirmed = window.bounds();
            if focus_queued {
                engine
                    .change_property32(
                        xproto::PropMode::REPLACE,
                        xid,
                        atom(engine, b"_NET_WM_STATE"),
                        xproto::AtomEnum::ATOM,
                        &[atom(engine, b"_NET_WM_STATE_FOCUSED")],
                    )
                    .unwrap();
            }
            place(engine, xid, [40, 60, 960, 630]);
            engine
                .change_property32(
                    xproto::PropMode::REPLACE,
                    xid,
                    atom(engine, b"_NET_WM_STATE"),
                    xproto::AtomEnum::ATOM,
                    maximized,
                )
                .unwrap();
            place(engine, xid, [0, 0, 1050, 800]);
            host.pump_until(
                || window.is_maximized() && device_bounds(window.as_ref()) == [0, 0, 1050, 800],
                "a resize, maximize and configure queued together",
            );
            let scale = window.scale_factor();
            let expected =
                Bounds::new(point(px(40.), px(60.)), size(px(960.), px(630.))).map(|v| v / scale);
            assert_eq!(
                window.window_bounds(),
                WindowBounds::Maximized(if focus_queued { confirmed } else { expected })
            );
        }
    }

    fn paired_placement_properties(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        maximized: &[u32],
        fullscreen: &[u32],
        tiled: &[u32],
    ) {
        let edges = atom(engine, b"_GTK_EDGE_CONSTRAINTS");
        let wm_state = atom(engine, b"_NET_WM_STATE");
        for order in 0..12 {
            let (window, xid) = open_window(platform, 180 + order);
            host.pump_until(
                || is_viewable(engine, xid),
                "the split-property window to map",
            );
            let resize = |bounds| {
                place(engine, xid, bounds);
                host.pump_until(
                    || device_bounds(window.as_ref()) == bounds,
                    "the split-property resize",
                );
            };
            resize([40, 60, 820, 620]);
            window.confirm_window_bounds();
            resize([40, 60, 960, 630]);
            let normal = window.bounds();
            let resized = Rc::new(Cell::new(false));
            let seen = resized.clone();
            window.on_resize(Box::new(move |_, _| seen.set(true)));
            let change = |edge: bool, entering: bool| {
                let property = if edge { edges } else { wm_state };
                resized.set(false);
                if entering {
                    let (kind, values) = if edge {
                        (xproto::AtomEnum::CARDINAL, tiled)
                    } else {
                        (xproto::AtomEnum::ATOM, maximized)
                    };
                    engine
                        .change_property32(xproto::PropMode::REPLACE, xid, property, kind, values)
                        .unwrap();
                } else {
                    engine.delete_property(xid, property).unwrap();
                }
                engine.sync().unwrap();
                host.pump_until(
                    || {
                        if edge {
                            resized.get()
                        } else {
                            window.is_maximized() == entering
                        }
                    },
                    "the individual placement property",
                );
            };
            let enter_edges_first = order & 1 == 0;
            let exit_edges_first = order & 2 == 0;
            let resize_step = order / 4;
            change(enter_edges_first, true);
            change(!enter_edges_first, true);
            resize([0, 0, 1050, 800]);
            assert_eq!(
                window.window_bounds(),
                WindowBounds::Maximized(normal),
                "property order {order}, resize step {resize_step}"
            );
            window.confirm_window_bounds();
            let restored = [65, 85, 880, 640];
            if resize_step == 0 {
                resize(restored);
            }
            change(exit_edges_first, false);
            if resize_step == 1 {
                resize(restored);
            }
            change(!exit_edges_first, false);
            if resize_step == 2 {
                if enter_edges_first {
                    window.zoom();
                } else {
                    window.toggle_fullscreen();
                }
                assert_eq!(
                    window.window_bounds(),
                    WindowBounds::Windowed(normal),
                    "property order {order}, resize step {resize_step}"
                );
                resize(restored);
            }
            let restored = window.bounds();
            assert_eq!(
                window.window_bounds(),
                WindowBounds::Windowed(restored),
                "property order {order}, resize step {resize_step}"
            );
            resize([0, 0, 1050, 800]);
            change(false, true);
            assert_eq!(
                window.window_bounds(),
                WindowBounds::Maximized(restored),
                "property order {order}, resize step {resize_step}"
            );
            if order == 0 {
                engine
                    .change_property32(
                        xproto::PropMode::APPEND,
                        xid,
                        wm_state,
                        xproto::AtomEnum::ATOM,
                        fullscreen,
                    )
                    .unwrap();
                engine.sync().unwrap();
                host.pump_until(|| window.is_fullscreen(), "fullscreen while maximized");
                resize([0, 0, 1200, 900]);
                window.confirm_window_bounds();
                resize([85, 90, 910, 660]);
                let next = window.bounds();
                change(false, true);
                host.pump_until(
                    || !window.is_fullscreen(),
                    "fullscreen to clear before maximization",
                );
                change(false, false);
                assert_eq!(window.window_bounds(), WindowBounds::Windowed(next));
                resize([0, 0, 1050, 800]);
                change(false, true);
                assert_eq!(window.window_bounds(), WindowBounds::Maximized(next));
            }
        }
    }

    fn single_placement_property(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        maximized: &[u32],
        fullscreen: &[u32],
        tiled: &[u32],
    ) {
        let mut id = 120;
        for (atoms, wrap) in [
            (maximized, WindowBounds::Maximized as fn(_) -> _),
            (fullscreen, WindowBounds::Fullscreen),
            (&maximized[..1], WindowBounds::Windowed),
            (&maximized[1..], WindowBounds::Windowed),
            (tiled, WindowBounds::Windowed),
        ] {
            for (move_only, configure_first, dispatch_between) in
                [false, true].into_iter().flat_map(|move_only| {
                    [(false, false), (true, false), (false, true), (true, true)]
                        .map(|(first, dispatch)| (move_only, first, dispatch))
                })
            {
                id += 1;
                let (window, xid) = open_window(platform, id);
                host.pump_until(|| is_viewable(engine, xid), "the window to map");
                let settled = [40, 60, 820, 620];
                place(engine, xid, settled);
                host.pump_until(
                    || device_bounds(window.as_ref()) == settled,
                    "a normal resize",
                );
                window.confirm_window_bounds();
                if !configure_first {
                    let resized = [40, 60, 960, 630];
                    place(engine, xid, resized);
                    host.pump_until(
                        || device_bounds(window.as_ref()) == resized,
                        "a normal resize immediately before an external mode change",
                    );
                }
                let normal = window.bounds();
                let state_seen = Rc::new(Cell::new(false));
                let seen = state_seen.clone();
                let (property, kind) = if atoms == tiled {
                    window.on_resize(Box::new(move |_, _| seen.set(true)));
                    (
                        atom(engine, b"_GTK_EDGE_CONSTRAINTS"),
                        xproto::AtomEnum::CARDINAL,
                    )
                } else {
                    window.on_moved(Box::new(move || seen.set(true)));
                    (atom(engine, b"_NET_WM_STATE"), xproto::AtomEnum::ATOM)
                };
                let changed =
                    || window.is_maximized() || window.is_fullscreen() || state_seen.get();
                let initial = device_bounds(window.as_ref());
                let target = if move_only {
                    [initial[0] + 120, initial[1] + 90, initial[2], initial[3]]
                } else {
                    [0, 0, 1050, 800]
                };
                if configure_first {
                    let intermediate = [target[0], initial[1], initial[2], initial[3]];
                    place(engine, xid, intermediate);
                    host.pump_until(
                        || device_bounds(window.as_ref()) == intermediate,
                        "the first step of a move and resize",
                    );
                    place(engine, xid, target);
                    if dispatch_between {
                        host.pump_until(
                            || device_bounds(window.as_ref()) == target,
                            "geometry before the window manager publishes the new state",
                        );
                    }
                }
                state_seen.set(false);
                engine
                    .change_property32(xproto::PropMode::REPLACE, xid, property, kind, atoms)
                    .unwrap();
                engine.sync().unwrap();
                if !configure_first {
                    if dispatch_between {
                        host.pump_until(
                            changed,
                            "window state before the window manager changes geometry",
                        );
                    }
                    place(engine, xid, target);
                }
                host.pump_until(
                    || device_bounds(window.as_ref()) == target && changed(),
                    "the window manager's state and geometry",
                );
                assert_eq!(
                    window.window_bounds(),
                    wrap(normal),
                    "move only {move_only}, configure first {configure_first}, dispatch between {dispatch_between}"
                );

                let settled_before_restore = move_only;
                if settled_before_restore {
                    window.confirm_window_bounds();
                }
                let maximized_before_restore = window.is_maximized();
                let window: Rc<dyn PlatformWindow> = Rc::from(window);
                let weak = Rc::downgrade(&window);
                let observed = Rc::new(RefCell::new(Vec::new()));
                let moves = observed.clone();
                let seen = state_seen.clone();
                window.on_moved(Box::new(move || {
                    seen.set(true);
                    moves
                        .borrow_mut()
                        .push(weak.upgrade().unwrap().window_bounds());
                }));
                let restored = [65, 85, 880, 640];
                if configure_first {
                    place(engine, xid, restored);
                }
                if configure_first && dispatch_between {
                    host.pump_until(
                        || device_bounds(window.as_ref()) == restored,
                        "the restore before unmaximizing",
                    );
                }
                state_seen.set(false);
                engine.delete_property(xid, property).unwrap();
                engine.sync().unwrap();
                if !configure_first {
                    if dispatch_between {
                        host.pump_until(
                            || state_seen.get() || (atoms == fullscreen && !window.is_fullscreen()),
                            "the state to clear before the restore configure",
                        );
                        if settled_before_restore {
                            assert_eq!(window.window_bounds(), WindowBounds::Windowed(normal));
                        }
                    }
                    place(engine, xid, restored);
                }
                host.pump_until(
                    || {
                        device_bounds(window.as_ref()) == restored
                            && (state_seen.get()
                                || (atoms == fullscreen && !window.is_fullscreen()))
                    },
                    "the window to return to its normal size",
                );
                let restored = window.bounds();
                assert_eq!(
                    window.window_bounds(),
                    WindowBounds::Windowed(restored),
                    "restoring {atoms:?}, move only {move_only}, configure first {configure_first}, dispatch between {dispatch_between}"
                );
                if configure_first && maximized_before_restore {
                    assert_eq!(*observed.borrow(), [WindowBounds::Windowed(restored)]);
                }
                if configure_first && settled_before_restore {
                    place(engine, xid, target);
                    host.pump_until(
                        || device_bounds(window.as_ref()) == target,
                        "the second maximize geometry before its state",
                    );
                }
                engine
                    .change_property32(
                        xproto::PropMode::REPLACE,
                        xid,
                        atom(engine, b"_NET_WM_STATE"),
                        xproto::AtomEnum::ATOM,
                        maximized,
                    )
                    .unwrap();
                engine.sync().unwrap();
                host.pump_until(|| window.is_maximized(), "maximize again after restoring");
                assert_eq!(window.window_bounds(), WindowBounds::Maximized(restored));
                if configure_first && settled_before_restore {
                    let property = atom(engine, b"_NET_WM_STATE");
                    if dispatch_between {
                        window.confirm_window_bounds();
                        engine.delete_property(xid, property).unwrap();
                        engine.sync().unwrap();
                        host.pump_until(
                            || !window.is_maximized(),
                            "maximize to clear before fullscreen",
                        );
                    }
                    engine
                        .change_property32(
                            xproto::PropMode::REPLACE,
                            xid,
                            property,
                            xproto::AtomEnum::ATOM,
                            fullscreen,
                        )
                        .unwrap();
                    engine.sync().unwrap();
                    host.pump_until(|| window.is_fullscreen(), "fullscreen after maximize");
                    place(engine, xid, [0, 0, 1200, 900]);
                    host.pump_until(
                        || device_bounds(window.as_ref()) == [0, 0, 1200, 900],
                        "the fullscreen configure",
                    );
                    assert_eq!(window.window_bounds(), WindowBounds::Fullscreen(restored));
                }
            }
        }
    }

    fn a_page_that_moves_every_frame_leaves_the_host_its_turns(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        const MOVES: usize = 12;
        let (window, xid) = open_window(platform, 62);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let scale = window.scale_factor();
        let page = create_page(engine);
        let id = NativeViewId::for_test(62);
        let view = NonNull::new(page as usize as *mut c_void).unwrap();
        let attachment = unsafe { window.attach_native_view(id, view) }.expect("a page attaches");
        window.draw(&scene_with_page(id, scale));
        host.pump_until(|| is_viewable(engine, page), "the page to show");
        let container = parent_of(engine, page);
        host.pump_for(Duration::from_millis(50));

        let window = Rc::new(window);
        let frames = Rc::new(Cell::new(0));
        let presents = Rc::new(Cell::new(0));
        let (watching, _) = x11rb::connect(None).expect("an X connection that watches the page");
        window.on_request_frame(Box::new({
            let (window, frames) = (Rc::downgrade(&window), frames.clone());
            let presents = presents.clone();
            move |options| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                presents.set(presents.get() + usize::from(options.require_presentation));
                if frames.get() == MOVES {
                    return;
                }
                frames.set(frames.get() + 1);
                let moved = [
                    PAGE[0] + 8. * frames.get() as f32,
                    PAGE[1],
                    PAGE[2],
                    PAGE[3],
                ];
                let mut scene = Scene::default();
                scene.insert_primitive(PaintNativeView::new(
                    id,
                    HitboxId::placeholder(),
                    scaled(moved, scale),
                    ContentMask {
                        bounds: scaled([0., 0., 800., 600.], scale),
                    },
                    Hsla::default(),
                ));
                scene.finish();
                window.draw(&scene);
                let deadline = Instant::now() + Duration::from_secs(5);
                while rect_in(&watching, container, xid) != device(moved, scale) {
                    assert!(Instant::now() < deadline, "the page never moved");
                }
                window.schedule_frame();
            }
        }));
        window.schedule_frame();
        let deadline = Instant::now() + Duration::from_secs(10);
        while frames.get() < MOVES {
            assert!(Instant::now() < deadline, "the page stopped moving");
            let before = frames.get();
            host.turn(Duration::from_millis(10));
            assert!(
                frames.get() - before <= 1,
                "{} frames ran in one turn, and the host waited for all of them",
                frames.get() - before
            );
        }
        host.pump_until(
            || presents.get() > 0,
            "what the page uncovered to be presented",
        );

        host.pump_for(Duration::from_millis(50));
        let before = presents.get();
        engine
            .clear_area(true, xid, 0, 0, 20, 20)
            .unwrap()
            .check()
            .unwrap();
        host.pump_until(
            || presents.get() > before,
            "a window that nothing animates to present what was uncovered",
        );
        drop(attachment);
        drop(window);
        host.pump_for(Duration::from_millis(20));
        engine.destroy_window(page).unwrap();
        engine.sync().unwrap();
    }

    fn a_frame_the_surface_refuses_is_asked_for_again(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 61);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        host.pump_until(|| window.draw(&Scene::default()), "a first frame");
        assert!(!window.awaits_presentation());

        place(engine, xid, [120, 90, 700, 500]);
        let deadline = Instant::now() + Duration::from_secs(5);
        while window.draw(&Scene::default()) {
            assert!(
                Instant::now() < deadline,
                "the surface refuses a frame once its window has another size"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            window.awaits_presentation(),
            "a refused frame is presented again without waiting for input"
        );

        host.pump_until(
            || window.draw(&Scene::default()),
            "a frame at the window's new size",
        );
        assert!(!window.awaits_presentation());
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn a_pointer_move_between_two_window_moves_lands_where_the_pointer_was(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 5);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let start = [100, 100, 400, 300];
        place(engine, xid, start);
        host.pump_until(
            || device_bounds(window.as_ref()) == start,
            "the window to settle where it was placed",
        );
        let window: Rc<dyn PlatformWindow> = Rc::from(window);
        let pointer_on_screen = Rc::new(RefCell::new(Vec::new()));
        let pressed_on_screen = Rc::new(RefCell::new(Vec::new()));
        let released_on_screen = Rc::new(RefCell::new(Vec::new()));
        window.on_input(Box::new({
            let window = Rc::downgrade(&window);
            let pointer_on_screen = pointer_on_screen.clone();
            let pressed_on_screen = pressed_on_screen.clone();
            let released_on_screen = released_on_screen.clone();
            move |input| {
                let (seen, position) = match &input {
                    PlatformInput::MouseMove(event) => (&pointer_on_screen, event.position),
                    PlatformInput::MouseDown(event) => (&pressed_on_screen, event.position),
                    PlatformInput::MouseUp(event) => (&released_on_screen, event.position),
                    _ => return DispatchEventResult::default(),
                };
                if let Some(window) = window.upgrade() {
                    let origin = window.bounds().origin;
                    let scale = window.scale_factor();
                    seen.borrow_mut().push([
                        ((f32::from(origin.x) + f32::from(position.x)) * scale).round() as i32,
                        ((f32::from(origin.y) + f32::from(position.y)) * scale).round() as i32,
                    ]);
                }
                DispatchEventResult::default()
            }
        }));
        let screen_root = engine.setup().roots[0].root;
        engine
            .xtest_fake_input(
                xproto::MOTION_NOTIFY_EVENT,
                0,
                x11rb::CURRENT_TIME,
                screen_root,
                5,
                5,
                0,
            )
            .unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(20));
        pointer_on_screen.borrow_mut().clear();
        engine
            .configure_window(xid, &xproto::ConfigureWindowAux::new().x(200))
            .unwrap();
        engine.sync().unwrap();
        engine
            .xtest_fake_input(
                xproto::MOTION_NOTIFY_EVENT,
                0,
                x11rb::CURRENT_TIME,
                screen_root,
                317,
                213,
                0,
            )
            .unwrap();
        engine.sync().unwrap();
        engine
            .configure_window(xid, &xproto::ConfigureWindowAux::new().x(420))
            .unwrap();
        engine.sync().unwrap();
        host.pump_until(
            || !pointer_on_screen.borrow().is_empty(),
            "the queued pointer move to reach the window",
        );
        assert_eq!(
            pointer_on_screen.borrow()[0],
            [317, 213],
            "a pointer move queued between two window moves lands where the pointer was on the screen"
        );
        host.pump_until(
            || device_bounds(window.as_ref()) == [420, 100, 400, 300],
            "the second move to reach the window",
        );
        engine
            .configure_window(xid, &xproto::ConfigureWindowAux::new().x(150))
            .unwrap();
        engine.sync().unwrap();
        engine
            .xtest_fake_input(
                xproto::BUTTON_PRESS_EVENT,
                1,
                x11rb::CURRENT_TIME,
                x11rb::NONE,
                0,
                0,
                0,
            )
            .unwrap();
        engine.sync().unwrap();
        engine
            .configure_window(xid, &xproto::ConfigureWindowAux::new().x(380))
            .unwrap();
        engine.sync().unwrap();
        host.pump_until(
            || !pressed_on_screen.borrow().is_empty(),
            "the queued press to reach the window",
        );
        assert_eq!(
            pressed_on_screen.borrow()[0],
            [317, 213],
            "a press queued between two window moves lands where the pointer was on the screen"
        );
        engine
            .configure_window(xid, &xproto::ConfigureWindowAux::new().x(120))
            .unwrap();
        engine.sync().unwrap();
        engine
            .xtest_fake_input(
                xproto::BUTTON_RELEASE_EVENT,
                1,
                x11rb::CURRENT_TIME,
                x11rb::NONE,
                0,
                0,
                0,
            )
            .unwrap();
        engine.sync().unwrap();
        engine
            .configure_window(xid, &xproto::ConfigureWindowAux::new().x(400))
            .unwrap();
        engine.sync().unwrap();
        host.pump_until(
            || !released_on_screen.borrow().is_empty(),
            "the queued release to reach the window",
        );
        assert_eq!(
            released_on_screen.borrow()[0],
            [317, 213],
            "a release queued between two window moves lands where the pointer was on the screen"
        );
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn fake_pointer(engine: &RustConnection, kind: u8, detail: u8, at: Option<(i16, i16)>) {
        let root = engine.setup().roots[0].root;
        let (x, y) = at.unwrap_or_default();
        engine
            .xtest_fake_input(
                kind,
                detail,
                x11rb::CURRENT_TIME,
                if at.is_some() { root } else { x11rb::NONE },
                x,
                y,
                0,
            )
            .unwrap();
        engine.sync().unwrap();
    }

    fn a_file_drag_lands_where_its_source_reported_it(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        for display in platform.displays() {
            a_file_drag_on_a_screen_lands_where_its_source_reported_it(
                host,
                platform,
                engine,
                display.id(),
            );
        }
    }

    fn a_file_drag_on_a_screen_lands_where_its_source_reported_it(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        display: gpui::DisplayId,
    ) {
        let (window, xid) = open_window_with(
            platform,
            47,
            WindowParams {
                display_id: Some(display),
                ..window_params()
            },
        );
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let start = [100, 100, 400, 300];
        place(engine, xid, start);
        host.pump_until(
            || device_bounds(window.as_ref()) == start,
            "the window to settle where it was placed",
        );
        let positions = Rc::new(RefCell::new(Vec::new()));
        window.on_input(Box::new({
            let positions = positions.clone();
            move |input| {
                if let PlatformInput::FileDrop(FileDropEvent::Pending { position }) = input {
                    positions.borrow_mut().push(position);
                }
                DispatchEventResult::default()
            }
        }));

        let source = create_page(engine);
        let send = |kind: &[u8], data: [u32; 5]| {
            let event = xproto::ClientMessageEvent::new(32, xid, atom(engine, kind), data);
            engine
                .send_event(false, xid, xproto::EventMask::NO_EVENT, event)
                .unwrap();
            engine.sync().unwrap();
        };
        engine
            .set_selection_owner(source, atom(engine, b"XdndSelection"), x11rb::CURRENT_TIME)
            .unwrap();
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((120, 120)));
        send(
            b"XdndEnter",
            [source, 5 << 24, atom(engine, b"text/uri-list"), 0, 0],
        );
        send(
            b"XdndPosition",
            [
                source,
                0,
                (340 << 16) | 240,
                0,
                atom(engine, b"XdndActionCopy"),
            ],
        );
        host.pump_until(
            || !positions.borrow().is_empty(),
            "the drag to reach the window",
        );
        let scale = window.scale_factor();
        assert_eq!(
            positions.borrow()[0],
            point(px(240. / scale), px(140. / scale)),
            "the drag is where its source said, not where the pointer is now"
        );
        send(b"XdndLeave", [source, 0, 0, 0, 0]);
        host.pump_for(Duration::from_millis(20));
        engine.destroy_window(source).unwrap();
        engine.sync().unwrap();
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn a_file_drag_is_reported_as_the_view_answered(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        taken: bool,
    ) {
        let (window, xid) = open_window(platform, 48);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let place_at = [100, 100, 400, 300];
        place(engine, xid, place_at);
        host.pump_until(
            || device_bounds(window.as_ref()) == place_at,
            "the window to settle where it was placed",
        );
        let files: Vec<PathBuf> = (0..200)
            .map(|file| format!("/tmp/photos/holiday/IMG_{file:04}.jpg").into())
            .collect();
        let list: String = files
            .iter()
            .map(|file| format!("file://{}\r\n", file.display()))
            .collect();
        assert!(list.len() > 4096);
        let dragged = Rc::new(RefCell::new(Vec::new()));
        let asked = Rc::new(RefCell::new(Vec::new()));
        window.on_input(Box::new({
            let asked = asked.clone();
            let dragged = dragged.clone();
            move |input| {
                if let PlatformInput::FileDrop(event) = input {
                    asked.borrow_mut().push(match event {
                        FileDropEvent::Entered { paths, .. } => {
                            *dragged.borrow_mut() = paths.paths().to_vec();
                            "entered"
                        }
                        FileDropEvent::Submit { .. } => "dropped",
                        _ => "moved",
                    });
                }
                DispatchEventResult {
                    propagate: !taken,
                    ..Default::default()
                }
            }
        }));

        let source = create_page(engine);
        let send = |kind: &[u8], data: [u32; 5]| {
            let event = xproto::ClientMessageEvent::new(32, xid, atom(engine, kind), data);
            engine
                .send_event(false, xid, xproto::EventMask::NO_EVENT, event)
                .unwrap();
            engine.sync().unwrap();
        };
        engine
            .set_selection_owner(source, atom(engine, b"XdndSelection"), x11rb::CURRENT_TIME)
            .unwrap();
        let copy = atom(engine, b"XdndActionCopy");
        let kinds = [atom(engine, b"XdndStatus"), atom(engine, b"XdndFinished")];
        let told = RefCell::new(Vec::new());
        let listen = || {
            while let Some(event) = engine.poll_for_event().unwrap() {
                match event {
                    Event::ClientMessage(event) if event.window == source => {
                        if let Some(kind) = kinds.iter().position(|kind| *kind == event.type_) {
                            told.borrow_mut().push((kind, event.data.as_data32()));
                        }
                    }
                    Event::SelectionRequest(request) if request.owner == source => {
                        engine
                            .change_property8(
                                xproto::PropMode::REPLACE,
                                request.requestor,
                                request.property,
                                request.target,
                                list.as_bytes(),
                            )
                            .unwrap();
                        let ready = xproto::SelectionNotifyEvent {
                            response_type: xproto::SELECTION_NOTIFY_EVENT,
                            sequence: 0,
                            time: request.time,
                            requestor: request.requestor,
                            selection: request.selection,
                            target: request.target,
                            property: request.property,
                        };
                        engine
                            .send_event(
                                false,
                                request.requestor,
                                xproto::EventMask::NO_EVENT,
                                ready,
                            )
                            .unwrap();
                        engine.sync().unwrap();
                    }
                    _ => {}
                }
            }
            told.borrow().len()
        };
        let uri_list = atom(engine, b"text/uri-list");
        send(b"XdndEnter", [source, 5 << 24, uri_list, 0, 0]);
        let position = [source, 0, (240 << 16) | 240, 0, copy];
        send(b"XdndPosition", position);
        host.pump_until(
            || listen() == 2 && asked.borrow().contains(&"entered"),
            "the answer once the dragged files have arrived",
        );
        assert_eq!(*dragged.borrow(), files, "no file is lost from a long list");
        send(b"XdndPosition", position);
        host.pump_until(|| listen() == 3, "the answer to the second move");
        send(b"XdndDrop", [source, 0, 0, 0, 0]);
        host.pump_until(|| listen() == 4, "the answer to the drop");

        let [status, finished] = [0, 1];
        let action = if taken { copy } else { x11rb::NONE };
        assert_eq!(
            *told.borrow(),
            [
                (status, [xid, 1, 0, 0, copy]),
                (status, [xid, u32::from(taken), 0, 0, action]),
                (status, [xid, u32::from(taken), 0, 0, action]),
                (finished, [xid, u32::from(taken), action, 0, 0]),
            ],
            "the source hears what the view answered"
        );
        assert_eq!(asked.borrow().last(), Some(&"dropped"));

        engine.destroy_window(source).unwrap();
        engine.sync().unwrap();
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn window_that_moves_on_press(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        id: u64,
    ) -> (Rc<dyn PlatformWindow>, xproto::Window, Rc<Cell<usize>>) {
        let (window, xid) = open_window(platform, id);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let start = [100, 100, 400, 300];
        place(engine, xid, start);
        host.pump_until(
            || device_bounds(window.as_ref()) == start,
            "the window to settle where it was placed",
        );
        let window: Rc<dyn PlatformWindow> = Rc::from(window);
        let presses = Rc::new(Cell::new(0));
        window.on_input(Box::new({
            let window = Rc::downgrade(&window);
            let presses = presses.clone();
            move |input| {
                if let PlatformInput::MouseDown(_) = input
                    && let Some(window) = window.upgrade()
                {
                    presses.set(presses.get() + 1);
                    window.start_window_move();
                }
                DispatchEventResult::default()
            }
        }));
        (window, xid, presses)
    }

    fn pointer_is_free(engine: &RustConnection) -> bool {
        let root = engine.setup().roots[0].root;
        let grab = engine
            .grab_pointer(
                false,
                root,
                xproto::EventMask::NO_EVENT,
                xproto::GrabMode::ASYNC,
                xproto::GrabMode::ASYNC,
                x11rb::NONE,
                x11rb::NONE,
                x11rb::CURRENT_TIME,
            )
            .unwrap()
            .reply()
            .unwrap();
        engine.ungrab_pointer(x11rb::CURRENT_TIME).unwrap();
        engine.sync().unwrap();
        grab.status == xproto::GrabStatus::SUCCESS
    }

    fn press_at(host: &PollLoop, engine: &RustConnection, presses: &Cell<usize>, at: (i16, i16)) {
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some(at));
        host.pump_for(Duration::from_millis(20));
        fake_pointer(engine, xproto::BUTTON_PRESS_EVENT, 1, None);
        host.pump_until(|| presses.get() == 1, "the press to reach the window");
    }

    fn move_to(
        host: &PollLoop,
        engine: &RustConnection,
        window: &dyn PlatformWindow,
        at: (i16, i16),
        expected: [i32; 4],
        what: &str,
    ) {
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some(at));
        host.pump_until(|| device_bounds(window) == expected, what);
    }

    fn atom(engine: &RustConnection, name: &[u8]) -> xproto::Atom {
        engine
            .intern_atom(false, name)
            .unwrap()
            .reply()
            .unwrap()
            .atom
    }

    fn fake_window_manager(engine: &RustConnection, name: &[u8]) -> xproto::Window {
        let root = engine.setup().roots[0].root;
        let manager = engine.generate_id().unwrap();
        engine
            .create_window(
                0,
                manager,
                root,
                -10,
                -10,
                1,
                1,
                0,
                xproto::WindowClass::INPUT_ONLY,
                0,
                &xproto::CreateWindowAux::new(),
            )
            .unwrap();
        let check = atom(engine, b"_NET_SUPPORTING_WM_CHECK");
        for window in [root, manager] {
            engine
                .change_property32(
                    xproto::PropMode::REPLACE,
                    window,
                    check,
                    xproto::AtomEnum::WINDOW,
                    &[manager],
                )
                .unwrap();
        }
        engine
            .change_property8(
                xproto::PropMode::REPLACE,
                manager,
                atom(engine, b"_NET_WM_NAME"),
                atom(engine, b"UTF8_STRING"),
                name,
            )
            .unwrap();
        engine.sync().unwrap();
        manager
    }

    fn remove_fake_window_manager(engine: &RustConnection, manager: xproto::Window) {
        let root = engine.setup().roots[0].root;
        engine
            .delete_property(root, atom(engine, b"_NET_SUPPORTING_WM_CHECK"))
            .unwrap();
        engine.destroy_window(manager).unwrap();
        engine.sync().unwrap();
    }

    fn a_move_follows_the_pointer_and_ends_at_the_release(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
        id: u64,
    ) {
        let (window, _, presses) = window_that_moves_on_press(host, platform, engine, id);
        press_at(host, engine, &presses, (150, 120));
        move_to(
            host,
            engine,
            window.as_ref(),
            (600, 500),
            [550, 480, 400, 300],
            "the window to follow a first motion outside it",
        );
        move_to(
            host,
            engine,
            window.as_ref(),
            (250, 200),
            [200, 180, 400, 300],
            "the window to follow the pointer back",
        );
        move_to(
            host,
            engine,
            window.as_ref(),
            (700, 650),
            [650, 630, 400, 300],
            "the window to follow the pointer past where it started",
        );
        fake_pointer(engine, xproto::BUTTON_RELEASE_EVENT, 1, None);
        host.pump_for(Duration::from_millis(20));
        assert!(pointer_is_free(engine), "the release lets the pointer go");
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((300, 300)));
        host.pump_for(Duration::from_millis(60));
        assert_eq!(
            device_bounds(window.as_ref()),
            [650, 630, 400, 300],
            "a release where the window first was not ends the move, and the pointer moves on alone"
        );
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn a_window_move_no_window_manager_takes_follows_the_pointer(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        a_move_follows_the_pointer_and_ends_at_the_release(host, platform, engine, 6);
    }

    fn an_extra_press_neither_ends_the_move_nor_keeps_the_pointer(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, _, presses) = window_that_moves_on_press(host, platform, engine, 7);
        press_at(host, engine, &presses, (150, 120));
        move_to(
            host,
            engine,
            window.as_ref(),
            (200, 160),
            [150, 140, 400, 300],
            "the move to start",
        );
        fake_pointer(engine, xproto::BUTTON_PRESS_EVENT, 3, None);
        host.pump_for(Duration::from_millis(20));
        move_to(
            host,
            engine,
            window.as_ref(),
            (250, 200),
            [200, 180, 400, 300],
            "the move to go on with another button held",
        );
        fake_pointer(engine, xproto::BUTTON_RELEASE_EVENT, 3, None);
        host.pump_for(Duration::from_millis(20));
        move_to(
            host,
            engine,
            window.as_ref(),
            (260, 210),
            [210, 190, 400, 300],
            "the move to go on after the other button is released",
        );
        fake_pointer(engine, xproto::BUTTON_RELEASE_EVENT, 1, None);
        host.pump_for(Duration::from_millis(20));
        assert!(
            pointer_is_free(engine),
            "releasing the button that started the move lets the pointer go"
        );
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((400, 400)));
        host.pump_for(Duration::from_millis(60));
        assert_eq!(
            device_bounds(window.as_ref()),
            [210, 190, 400, 300],
            "the move ends with the button that started it"
        );
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn unmapping_the_window_ends_the_move(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid, presses) = window_that_moves_on_press(host, platform, engine, 10);
        press_at(host, engine, &presses, (150, 120));
        move_to(
            host,
            engine,
            window.as_ref(),
            (200, 160),
            [150, 140, 400, 300],
            "the move to start",
        );
        engine.unmap_window(xid).unwrap();
        engine.sync().unwrap();
        host.pump_until(|| !is_viewable(engine, xid), "the window to unmap");
        engine.map_window(xid).unwrap();
        engine.sync().unwrap();
        host.pump_until(|| is_viewable(engine, xid), "the window to map again");
        host.pump_for(Duration::from_millis(20));
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((300, 300)));
        host.pump_for(Duration::from_millis(60));
        assert_eq!(
            device_bounds(window.as_ref()),
            [150, 140, 400, 300],
            "unmapping the window ends its move, even with the button still held"
        );
        fake_pointer(engine, xproto::BUTTON_RELEASE_EVENT, 1, None);
        host.pump_for(Duration::from_millis(20));
        assert!(
            pointer_is_free(engine),
            "nothing keeps the pointer after the move ended"
        );
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn hyprlands_window_manager_gets_the_client_move(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let manager = fake_window_manager(engine, b"Hyprland :D");
        a_move_follows_the_pointer_and_ends_at_the_release(host, platform, engine, 8);
        remove_fake_window_manager(engine, manager);
    }

    fn any_other_window_manager_gets_only_the_move_request(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let manager = fake_window_manager(engine, b"Openbox");
        let root = engine.setup().roots[0].root;
        engine
            .change_window_attributes(
                root,
                &xproto::ChangeWindowAttributesAux::new()
                    .event_mask(xproto::EventMask::SUBSTRUCTURE_NOTIFY),
            )
            .unwrap();
        engine.sync().unwrap();
        engine_events(engine);
        let (window, xid, presses) = window_that_moves_on_press(host, platform, engine, 9);
        engine_events(engine);
        press_at(host, engine, &presses, (150, 120));
        for at in [(200, 160), (600, 500), (250, 200)] {
            fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some(at));
            host.pump_for(Duration::from_millis(30));
        }
        fake_pointer(engine, xproto::BUTTON_RELEASE_EVENT, 1, None);
        host.pump_for(Duration::from_millis(60));
        let moveresize = atom(engine, b"_NET_WM_MOVERESIZE");
        let events = engine_events(engine);
        let asked = events.iter().any(|event| {
            matches!(event, Event::ClientMessage(message) if message.window == xid && message.type_ == moveresize)
        });
        let configured = events.iter().any(
            |event| matches!(event, Event::ConfigureNotify(configure) if configure.window == xid),
        );
        engine
            .change_window_attributes(
                root,
                &xproto::ChangeWindowAttributesAux::new().event_mask(xproto::EventMask::NO_EVENT),
            )
            .unwrap();
        remove_fake_window_manager(engine, manager);
        assert!(
            asked,
            "a window manager that isn't Hyprland's is asked to move the window"
        );
        assert!(!configured, "and the window never moves itself");
        assert_eq!(device_bounds(window.as_ref()), [100, 100, 400, 300]);
        drop(window);
        host.pump_for(Duration::from_millis(20));
    }

    fn a_framed_window_reports_its_place_on_the_screen(
        host: &PollLoop,
        platform: &Rc<dyn Platform>,
        engine: &RustConnection,
    ) {
        let (window, xid) = open_window(platform, 4);
        host.pump_until(|| is_viewable(engine, xid), "the GPUI window to map");
        let screen = &engine.setup().roots[0];
        let frame = engine.generate_id().unwrap();
        engine
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                frame,
                screen.root,
                300,
                200,
                700,
                520,
                0,
                xproto::WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &xproto::CreateWindowAux::new(),
            )
            .unwrap();
        engine.map_window(frame).unwrap();
        engine.reparent_window(xid, frame, 6, 28).unwrap();
        engine.sync().unwrap();
        let framed = [6, 28, 680, 480];
        assert_ne!(
            device_bounds(window.as_ref())[2..],
            framed[2..],
            "the window opens at another size, so its new size shows the placement arrived"
        );
        place(engine, xid, framed);
        host.pump_until(
            || device_bounds(window.as_ref())[2..] == framed[2..],
            "the framed size to reach the window",
        );
        assert_eq!(
            device_bounds(window.as_ref()),
            [306, 228, 680, 480],
            "a window inside a window manager's frame reports where it is on the screen, not inside the frame"
        );
        engine
            .configure_window(frame, &xproto::ConfigureWindowAux::new().x(420).y(260))
            .unwrap();
        let regrown = [6, 28, 700, 500];
        place(engine, xid, regrown);
        host.pump_until(
            || device_bounds(window.as_ref())[2..] == regrown[2..],
            "the regrown size to reach the window",
        );
        assert_eq!(
            device_bounds(window.as_ref()),
            [426, 288, 700, 500],
            "a framed window resized after its frame moved reports the frame's new place"
        );
        engine
            .configure_window(frame, &xproto::ConfigureWindowAux::new().x(520).y(300))
            .unwrap();
        let moved_by_the_frame = xproto::ConfigureNotifyEvent {
            response_type: xproto::CONFIGURE_NOTIFY_EVENT,
            sequence: 0,
            event: xid,
            window: xid,
            above_sibling: x11rb::NONE,
            x: 526,
            y: 328,
            width: 700,
            height: 500,
            border_width: 0,
            override_redirect: false,
        };
        engine
            .send_event(
                false,
                xid,
                xproto::EventMask::STRUCTURE_NOTIFY,
                moved_by_the_frame,
            )
            .unwrap();
        engine.sync().unwrap();
        host.pump_until(
            || device_bounds(window.as_ref())[..2] == [526, 328],
            "the frame's move to reach the window",
        );
        assert_eq!(
            device_bounds(window.as_ref()),
            [526, 328, 700, 500],
            "a framed window moved with its frame reports the frame's new place"
        );
        window.confirm_window_bounds();
        engine
            .configure_window(frame, &xproto::ConfigureWindowAux::new().x(320))
            .unwrap();
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((450, 400)));
        host.pump_until(
            || device_bounds(window.as_ref())[0] == 326,
            "the pointer to report the frame's move without ConfigureNotify",
        );
        let normal = window.bounds();
        place(engine, xid, [6, 28, 1050, 800]);
        host.pump_until(
            || device_bounds(window.as_ref())[2] == 1050,
            "an early resize before a mode change",
        );
        engine
            .configure_window(frame, &xproto::ConfigureWindowAux::new().x(220))
            .unwrap();
        fake_pointer(engine, xproto::MOTION_NOTIFY_EVENT, 0, Some((460, 410)));
        host.pump_until(
            || device_bounds(window.as_ref())[0] == 226,
            "a pointer event during the resize",
        );
        engine
            .change_property32(
                xproto::PropMode::REPLACE,
                xid,
                atom(engine, b"_NET_WM_STATE"),
                xproto::AtomEnum::ATOM,
                &[
                    atom(engine, b"_NET_WM_STATE_MAXIMIZED_VERT"),
                    atom(engine, b"_NET_WM_STATE_MAXIMIZED_HORZ"),
                ],
            )
            .unwrap();
        engine.sync().unwrap();
        host.pump_until(|| window.is_maximized(), "maximize after the frame moved");
        assert_eq!(window.window_bounds(), WindowBounds::Maximized(normal));
        drop(window);
        engine.destroy_window(frame).unwrap();
        engine.sync().unwrap();
        host.pump_for(Duration::from_millis(20));
    }

    fn quit_asks_the_host(host: &PollLoop, platform: &Rc<dyn Platform>) {
        let attempts = Rc::new(Cell::new(0));
        platform.on_quit(Box::new({
            let attempts = attempts.clone();
            move || {
                attempts.set(attempts.get() + 1);
                attempts.get() > 1
            }
        }));
        platform.quit();
        host.pump_until(|| host.quit_requested.get(), "quit to reach the host");
        assert_eq!(
            attempts.get(),
            2,
            "a shutdown that couldn't run is tried again before the host quits"
        );
    }
}
