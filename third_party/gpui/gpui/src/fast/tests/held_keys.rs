use crate::{
    AnyWindowHandle, AppContext as _, Context, FocusHandle, InputEvent as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, NativeRepeat,
    ParentElement as _, Render, TestAppContext, Window, dispatch_native_key, div, key_hold,
    note_key_is_up, note_keys_still_held, note_window_closed, watch_key_holds,
};

struct ClosesOnKey(FocusHandle);

impl Render for ClosesOnKey {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.0)
            .on_key_down(|_, window, _| window.remove_window())
            .child("window")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Press,
    PlainPress,
    Repeat,
    LetGo,
    CloseFront,
    CloseBack,
}

const STEPS: [Step; 6] = [
    Step::Press,
    Step::PlainPress,
    Step::Repeat,
    Step::LetGo,
    Step::CloseFront,
    Step::CloseBack,
];

fn can_happen(steps: &[Step], pages: &[bool]) -> bool {
    let (mut down, mut front, mut open) = (false, 0, pages.len());
    steps.iter().all(|step| {
        let possible = match step {
            Step::Press => !down,
            Step::PlainPress => !down && open > 0 && pages[front],
            Step::Repeat | Step::LetGo => down,
            Step::CloseFront => true,
            Step::CloseBack => open > 1,
        } && open > 0;
        match step {
            Step::Press | Step::PlainPress => down = true,
            Step::LetGo => down = false,
            Step::CloseFront if possible => {
                front += 1;
                open -= 1;
            }
            Step::CloseBack if possible => open -= 1,
            _ => {}
        }
        possible
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum System {
    X11 { another_key_is_down: bool },
    Windows,
}

#[derive(Clone, Copy)]
struct Hold {
    pressed_in: AnyWindowHandle,
    ardia_knows: bool,
}

struct Desk<'a> {
    cx: &'a mut TestAppContext,
    system: System,
    windows: Vec<(AnyWindowHandle, bool)>,
    hold: Option<Hold>,
    chromium_saw_press: bool,
}

impl Desk<'_> {
    fn held_names(&self) -> Vec<String> {
        let another = self.system
            == System::X11 {
                another_key_is_down: true,
            };
        let held = [(self.hold.is_some(), "w"), (another, "x")];
        held.iter()
            .filter(|(down, _)| *down)
            .map(|(_, name)| (*name).to_owned())
            .collect()
    }

    fn shortcut_runs(&mut self, repeat: bool) -> bool {
        let (front, page) = self.windows[0];
        let windows = self.system == System::Windows;
        if page && !windows {
            let marked = std::mem::replace(&mut self.chromium_saw_press, true);
            return !self.cx.update(|cx| {
                let names = ["w".to_owned()];
                let hold = key_hold(&names);
                cx.page_key_outlived_its_window(front.window_id(), &names, marked, hold)
            });
        }
        let press = KeyDownEvent {
            keystroke: Keystroke::parse("ctrl-shift-w").unwrap(),
            is_held: windows && repeat,
            prefer_character_input: false,
        };
        dispatch_native_key(!windows && repeat, Vec::new(), || {
            self.cx.update_window(front, |_, window, cx| {
                window.dispatch_event(press.to_platform_input(), cx);
                std::mem::take(&mut window.removed)
            })
        })
        .unwrap()
    }

    fn close(&mut self, at: usize) {
        let (window, _) = self.windows.remove(at);
        self.cx
            .update_window(window, |_, window, _| window.remove_window())
            .unwrap();
        if self.system != System::Windows {
            note_window_closed(self.held_names());
        }
    }

    fn note_release(&self) {
        match self.system {
            System::Windows => note_key_is_up("w".to_owned()),
            System::X11 { .. } => note_keys_still_held(&self.held_names()),
        }
    }

    fn step(&mut self, step: Step, steps: &[Step]) {
        let (front, page) = self.windows[0];
        match step {
            Step::Press => {
                self.hold = Some(Hold {
                    pressed_in: front,
                    ardia_knows: true,
                });
                assert!(self.shortcut_runs(false), "a new press: {steps:?}");
            }
            Step::PlainPress => {
                self.hold = Some(Hold {
                    pressed_in: front,
                    ardia_knows: false,
                });
                self.chromium_saw_press = true;
            }
            Step::Repeat => {
                let hold = self.hold.unwrap();
                let origin = hold.pressed_in;
                let open = self.windows.iter().any(|(open, _)| *open == origin);
                let ran = self.shortcut_runs(true);
                if hold.ardia_knows || open {
                    assert_eq!(ran, open, "{:?} {steps:?}", self.system);
                    self.hold = Some(Hold {
                        ardia_knows: true,
                        ..hold
                    });
                }
            }
            Step::LetGo => {
                self.hold = None;
                if !page {
                    let release = KeyUpEvent {
                        keystroke: Keystroke::parse("ctrl-shift-w").unwrap(),
                    };
                    self.cx
                        .update_window(front, |_, window, cx| {
                            window.dispatch_event(release.to_platform_input(), cx);
                        })
                        .unwrap();
                }
                self.note_release();
                self.chromium_saw_press &= !page;
            }
            Step::CloseFront => self.close(0),
            Step::CloseBack => self.close(self.windows.len() - 1),
        }
    }
}

fn every_order_of_steps_drops_only_what_outlived_its_window(
    system: System,
    cx: &mut TestAppContext,
) {
    const LENGTH: u32 = 7;
    let mut tried = 0;
    for pages in 0..8u32 {
        let pages = [0, 1, 2].map(|at| (pages >> at) & 1 == 1);
        for plan in 0..STEPS.len().pow(LENGTH) {
            let steps: Vec<Step> = (0..LENGTH)
                .map(|at| STEPS[plan / STEPS.len().pow(at) % STEPS.len()])
                .collect();
            let begins = matches!(steps[0], Step::Press | Step::PlainPress);
            let tells = matches!(steps.last(), Some(Step::Press | Step::Repeat));
            if !begins || !tells || !can_happen(&steps, &pages) {
                continue;
            }
            tried += 1;
            let windows = pages
                .map(|page| {
                    let window = cx.add_window(|_, cx| ClosesOnKey(cx.focus_handle()));
                    window
                        .update(cx, |view, window, cx| window.focus(&view.0, cx))
                        .unwrap();
                    (window.into(), page)
                })
                .into();
            let mut desk = Desk {
                cx: &mut *cx,
                system,
                windows,
                hold: None,
                chromium_saw_press: false,
            };
            for step in &steps {
                desk.step(*step, &steps);
            }
            while !desk.windows.is_empty() {
                desk.close(0);
            }
            desk.hold = None;
            desk.note_release();
        }
    }
    assert!(tried > 1_000, "only {tried} orders can happen");
}

#[crate::test]
fn on_x11_only_repeats_of_a_key_whose_window_closed_are_dropped(cx: &mut TestAppContext) {
    watch_key_holds();
    let system = System::X11 {
        another_key_is_down: false,
    };
    every_order_of_steps_drops_only_what_outlived_its_window(system, cx);
}

#[crate::test]
fn on_x11_another_key_that_stays_down_changes_nothing(cx: &mut TestAppContext) {
    watch_key_holds();
    let system = System::X11 {
        another_key_is_down: true,
    };
    every_order_of_steps_drops_only_what_outlived_its_window(system, cx);
}

#[crate::test]
fn on_windows_only_repeats_of_a_key_whose_window_closed_are_dropped(cx: &mut TestAppContext) {
    every_order_of_steps_drops_only_what_outlived_its_window(System::Windows, cx);
}

#[crate::test]
fn holding_a_key_that_closes_its_window_closes_only_that_one(cx: &mut TestAppContext) {
    let windows: Vec<AnyWindowHandle> = (0..4)
        .map(|_| {
            let window = cx.add_window(|_, cx| ClosesOnKey(cx.focus_handle()));
            window
                .update(cx, |view, window, cx| window.focus(&view.0, cx))
                .unwrap();
            window.into()
        })
        .collect();
    let key = |cx: &mut TestAppContext, is_held| {
        let front = *cx.windows().first().unwrap();
        cx.update_window(front, |_, window, cx| {
            window.dispatch_event(
                KeyDownEvent {
                    keystroke: Keystroke::parse("ctrl-shift-w").unwrap(),
                    is_held,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            )
        })
        .unwrap()
    };
    key(cx, false);
    assert_eq!(cx.windows().len(), windows.len() - 1);
    for _ in 0..20 {
        assert!(!key(cx, true).propagate, "Windows would act on it itself");
    }
    assert_eq!(cx.windows().len(), windows.len() - 1);
    key(cx, false);
    assert_eq!(cx.windows().len(), windows.len() - 2, "a new press runs");
}

#[crate::test]
fn a_repeat_marks_only_its_own_event(cx: &mut TestAppContext) {
    let [first, second, third] = [(); 3].map(|()| {
        let window = cx.add_window(|_, cx| ClosesOnKey(cx.focus_handle()));
        window
            .update(cx, |view, window, cx| window.focus(&view.0, cx))
            .unwrap();
        AnyWindowHandle::from(window)
    });
    let shortcut = || Keystroke::parse("ctrl-shift-w").unwrap();
    let native = |cx: &mut TestAppContext, window: AnyWindowHandle, repeat| {
        let press = KeyDownEvent {
            keystroke: shortcut(),
            is_held: false,
            prefer_character_input: false,
        };
        dispatch_native_key(repeat, Vec::new(), || {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(press.to_platform_input(), cx);
            })
        })
        .unwrap();
    };
    let sent = |cx: &mut TestAppContext, window: AnyWindowHandle| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(shortcut(), cx);
        })
        .unwrap();
    };
    native(cx, first, false);
    native(cx, second, true);
    assert_eq!(cx.windows().len(), 2, "the repeat is dropped");
    sent(cx, second);
    assert_eq!(cx.windows(), [third], "a shortcut sent after it runs");
    dispatch_native_key(true, Vec::new(), || {
        cx.update_window(third, |_, window, cx| {
            let repeat = KeyDownEvent {
                keystroke: shortcut(),
                is_held: false,
                prefer_character_input: false,
            };
            window.dispatch_event(repeat.to_platform_input(), cx);
            assert!(!window.removed);
        })
        .unwrap();
        sent(cx, third);
    });
    assert!(cx.windows().is_empty(), "one sent during it runs too");
}

#[crate::test]
fn letting_go_of_shift_makes_no_new_key_of_a_held_one(cx: &mut TestAppContext) {
    let [first, second] = [(); 2].map(|()| {
        let window = cx.add_window(|_, cx| ClosesOnKey(cx.focus_handle()));
        window
            .update(cx, |view, window, cx| window.focus(&view.0, cx))
            .unwrap();
        AnyWindowHandle::from(window)
    });
    let slash = |cx: &mut TestAppContext, window: AnyWindowHandle, name: &str, repeat| {
        let press = KeyDownEvent {
            keystroke: Keystroke {
                key: name.to_owned(),
                ..Keystroke::parse("ctrl-a").unwrap()
            },
            is_held: false,
            prefer_character_input: false,
        };
        let names = vec!["/".to_owned(), "?".to_owned()];
        dispatch_native_key(repeat, names, || {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(press.to_platform_input(), cx);
            })
        })
        .unwrap();
    };
    slash(cx, first, "?", false);
    slash(cx, second, "?", true);
    slash(cx, second, "/", true);
    assert_eq!(cx.windows(), [second]);
    slash(cx, second, "/", false);
    assert!(cx.windows().is_empty(), "a new press runs");
}

#[crate::test]
fn another_key_pressed_meanwhile_frees_no_held_key(cx: &mut TestAppContext) {
    let [first, second, third] = [(); 3].map(|()| {
        let window = cx.add_window(|_, cx| ClosesOnKey(cx.focus_handle()));
        window
            .update(cx, |view, window, cx| window.focus(&view.0, cx))
            .unwrap();
        AnyWindowHandle::from(window)
    });
    let press = |cx: &mut TestAppContext, window: AnyWindowHandle, key: &'static str, is_held| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                KeyDownEvent {
                    keystroke: Keystroke::parse(key).unwrap(),
                    is_held,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            );
        })
        .unwrap();
    };
    press(cx, first, "ctrl-shift-w", false);
    press(cx, third, "ctrl-t", false);
    press(cx, second, "ctrl-shift-w", true);
    press(cx, second, "ctrl-t", true);
    assert_eq!(cx.windows(), [second]);
    note_window_closed(vec!["w".to_owned(), "t".to_owned()]);
    let page_drops = |cx: &mut TestAppContext, name: &str| {
        let names = [name.to_owned()];
        let hold = key_hold(&names);
        cx.update(|cx| cx.page_key_outlived_its_window(second.window_id(), &names, false, hold))
    };
    assert!(page_drops(cx, "w") && page_drops(cx, "t"));
    note_keys_still_held(&["t".to_owned()]);
    assert!(!page_drops(cx, "w"), "a new press");
    assert!(page_drops(cx, "t"), "says nothing about another key");
}

#[crate::test]
fn a_key_let_go_before_its_window_closed_drops_nothing_later(cx: &mut TestAppContext) {
    watch_key_holds();
    for lets_go_first in [true, false] {
        let [first, second] = [(); 2].map(|()| {
            let window = cx.add_window(|_, cx| ClosesOnKey(cx.focus_handle()));
            window
                .update(cx, |view, window, cx| window.focus(&view.0, cx))
                .unwrap();
            AnyWindowHandle::from(window)
        });
        let keystroke = || Keystroke::parse("ctrl-shift-w").unwrap();
        let send = |cx: &mut TestAppContext, window: AnyWindowHandle, down: Option<bool>| {
            let event = match down {
                Some(is_held) => KeyDownEvent {
                    keystroke: keystroke(),
                    is_held,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                None => KeyUpEvent {
                    keystroke: keystroke(),
                }
                .to_platform_input(),
            };
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(event, cx);
                std::mem::take(&mut window.removed)
            })
            .unwrap()
        };
        assert!(send(cx, first, Some(false)));
        if lets_go_first {
            send(cx, first, None);
        }
        cx.update_window(first, |_, window, _| window.remove_window())
            .unwrap();
        if !lets_go_first {
            send(cx, second, None);
        }
        assert_eq!(send(cx, second, Some(true)), lets_go_first);
        cx.update_window(second, |_, window, _| window.remove_window())
            .unwrap();
    }
}

#[crate::test]
fn a_repeat_queued_before_an_unrelated_closing_still_belongs_to_its_window(
    cx: &mut TestAppContext,
) {
    watch_key_holds();
    let [first, second] = [(); 2].map(|()| {
        let window = cx.add_window(|_, cx| ClosesOnKey(cx.focus_handle()));
        window
            .update(cx, |view, window, cx| window.focus(&view.0, cx))
            .unwrap();
        AnyWindowHandle::from(window)
    });
    let native = |cx: &mut TestAppContext, window: AnyWindowHandle, repeat: NativeRepeat| {
        let press = KeyDownEvent {
            keystroke: Keystroke::parse("ctrl-shift-w").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        dispatch_native_key(repeat, Vec::new(), || {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(press.to_platform_input(), cx);
            })
        })
        .unwrap();
    };
    native(cx, first, NativeRepeat::No);
    note_window_closed(vec!["w".to_owned()]);
    note_keys_still_held(&[]);
    note_window_closed(Vec::new());
    native(cx, second, NativeRepeat::QueuedBeforeAClosing);
    assert_eq!(cx.windows(), [second]);
    native(cx, second, NativeRepeat::Yes);
    assert!(cx.windows().is_empty(), "a later hold is its own");
}

#[crate::test]
fn a_press_that_only_seems_to_repeat_says_so_and_is_never_dropped(cx: &mut TestAppContext) {
    if cfg!(target_os = "macos") {
        return;
    }
    const LENGTH: u32 = 4;
    let kinds = [NativeRepeat::No, NativeRepeat::SeemsTo];
    for plan in 0..kinds.len().pow(LENGTH) {
        for at in 0..LENGTH {
            let repeat = kinds[plan / kinds.len().pow(at) % kinds.len()];
            let window = cx.add_window(|_, cx| ClosesOnKey(cx.focus_handle()));
            window
                .update(cx, |view, window, cx| window.focus(&view.0, cx))
                .unwrap();
            let press = KeyDownEvent {
                keystroke: Keystroke::parse("ctrl-shift-w").unwrap(),
                is_held: false,
                prefer_character_input: false,
            };
            dispatch_native_key(repeat, Vec::new(), || {
                cx.update_window(window.into(), |_, window, cx| {
                    window.dispatch_event(press.to_platform_input(), cx);
                })
            })
            .unwrap();
            assert_eq!(crate::key_repeats(), repeat == NativeRepeat::SeemsTo);
            assert!(cx.windows().is_empty(), "plan {plan}, press {at}");
        }
    }
    crate::note_key_repeats(false);
}
