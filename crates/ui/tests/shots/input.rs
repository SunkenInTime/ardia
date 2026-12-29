use super::*;

pub(super) enum Step {
    Down(Point<Pixels>),
    Move(Point<Pixels>),
    Up(Point<Pixels>),
    Wait(usize),
}

pub(super) fn mouse(shot: &mut Shot, input: PlatformInput) {
    shot.cx
        .update_window(shot.handle, |_, window, cx| {
            window.dispatch_event(input, cx);
        })
        .expect("the window is open");
    shot.cx.run_until_parked();
}

pub(super) fn drive(shot: &mut Shot, name: &str, steps: Vec<Step>, width: u32, height: u32) {
    let mut n = 0;
    let tick = |shot: &mut Shot, n: &mut usize| {
        std::thread::sleep(FRAME);
        ui::sidebar::motion_clock::advance(FRAME);
        *n += 1;
        shot.film_frame(name, *n, width, height);
    };
    shot.film_frame(name, 0, width, height);
    for step in steps {
        match step {
            Step::Down(at) => mouse(
                shot,
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                    first_mouse: false,
                }),
            ),
            Step::Move(at) => mouse(
                shot,
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: at,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::none(),
                }),
            ),
            Step::Up(at) => mouse(
                shot,
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                }),
            ),
            Step::Wait(frames) => {
                for _ in 0..frames {
                    tick(shot, &mut n);
                }
                continue;
            }
        }
        tick(shot, &mut n);
    }
}

pub(super) fn placed(shot: &mut Shot, key: &str) -> (f32, f32, f32) {
    shot.settle();
    ui::sidebar::list_motion::row_frames(shot.window.as_str())
        .into_iter()
        .find(|(id, ..)| id.as_str() == key)
        .map(|(_, top, left, width)| (top, left, width))
        .unwrap_or_else(|| panic!("row {key} is placed"))
}

pub(super) fn row_centre(shot: &mut Shot, key: &str) -> Point<Pixels> {
    let (top, left, width) = placed(shot, key);
    let height = theme::layout::sidebar::row_height();
    gpui::point(gpui::px(left + width / 2.0), gpui::px(top + height / 2.0))
}

pub(super) fn chip_centre(
    shot: &mut Shot,
    split_key: &str,
    index: usize,
    panes: usize,
) -> Point<Pixels> {
    let (top, left, width) = placed(shot, split_key);
    let inset = 4.0;
    let gap = 4.0;
    let chip = (width - inset * 2.0 - gap * (panes as f32 - 1.0)) / panes as f32;
    let height = theme::layout::sidebar::row_height();
    gpui::point(
        gpui::px(left + inset + index as f32 * (chip + gap) + chip / 2.0),
        gpui::px(top + height / 2.0),
    )
}

pub(super) fn nudge(at: Point<Pixels>, x: f32, y: f32) -> Point<Pixels> {
    gpui::point(at.x + gpui::px(x), at.y + gpui::px(y))
}

pub(super) fn path(from: Point<Pixels>, to: Point<Pixels>, steps: usize) -> Vec<Step> {
    (1..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            Step::Move(gpui::point(
                from.x + (to.x - from.x) * t,
                from.y + (to.y - from.y) * t,
            ))
        })
        .collect()
}

pub(super) fn key(shot: &mut Shot, keys: &'static str) {
    press_key(shot, keys);
    shot.settle();
}

pub(super) fn press_key(shot: &mut Shot, keys: &'static str) {
    shot.cx
        .update_window(shot.handle, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse(keys).expect("a keystroke"),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
        })
        .expect("the window is open");
    shot.cx.run_until_parked();
}

pub(super) fn bounds_of(shot: &mut Shot, selector: &str) -> gpui::Bounds<Pixels> {
    shot.settle();
    shot.cx
        .update_window(shot.handle, |_, window, _| window.debug_bounds(selector))
        .expect("the window is open")
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

pub(super) fn click(shot: &mut Shot, at: Point<Pixels>, click_count: usize) {
    mouse(
        shot,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count,
            first_mouse: false,
        }),
    );
    mouse(
        shot,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count,
        }),
    );
}

pub(super) fn press(shot: &mut Shot, at: Point<Pixels>) {
    for input in [
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
        }),
    ] {
        mouse(shot, input);
    }
    shot.settle();
}

pub(super) fn right_click(shot: &mut Shot, at: Point<Pixels>) {
    for input in [
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Right,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Right,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
        }),
    ] {
        mouse(shot, input);
    }
    shot.settle();
}

pub(super) fn drawn(shot: &mut Shot, selector: &str) -> Option<gpui::Bounds<Pixels>> {
    shot.settle();
    shot.cx
        .update_window(shot.handle, |_, window, _| window.debug_bounds(selector))
        .expect("the window is open")
}

pub(super) fn drawn_now(shot: &mut Shot, selector: &str) -> Option<gpui::Bounds<Pixels>> {
    shot.cx
        .update_window(shot.handle, |_, window, _| window.debug_bounds(selector))
        .expect("the window is open")
}
