use std::time::{Duration, Instant};

use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::*;
use crate::control_doorbell::tests::shown_count;

fn question(ask: u64) -> Question {
    Question {
        ask,
        name: "ardia".into(),
        signed_by: "Not signed".into(),
        path: "/usr/bin/ardia".into(),
        identifier: "ardia".into(),
        remember: true,
        deadline: 0.0,
        asked_under: crate::counted::carried(),
    }
}

#[test]
fn control_doorbell_sheet_exhausts_every_count_transition() {
    use SheetState::*;

    for initial in [Queued, Attached, Dismissed] {
        for next in [Queued, Attached, Dismissed] {
            let mut pending = Some(PendingCount {
                question: question(1),
                observer: None,
            });
            let first = take_shown(&mut pending, initial);
            assert_eq!(first.is_some(), initial == Attached);
            assert_eq!(pending.is_some(), initial == Queued);
            let second = take_shown(&mut pending, next);
            assert_eq!(second.is_some(), initial == Queued && next == Attached);
            assert_eq!(pending.is_some(), initial == Queued && next == Queued);
        }
    }
}

fn window(panel: bool) -> Retained<AnyObject> {
    unsafe {
        let class = if panel {
            class!(NSPanel)
        } else {
            class!(NSWindow)
        };
        let alloc: *mut AnyObject = msg_send![class, alloc];
        let rect = NSRect::new(NSPoint::new(-10000.0, -10000.0), NSSize::new(300.0, 200.0));
        let raw: *mut AnyObject = msg_send![
            alloc,
            initWithContentRect: rect,
            styleMask: usize::from(panel),
            backing: 2usize,
            defer: false
        ];
        let window = Retained::from_raw(raw).expect("test window");
        let _: () = msg_send![&*window, setReleasedWhenClosed: false];
        let _: () = msg_send![&*window, setAlphaValue: 0.0f64];
        if !panel {
            let _: () = msg_send![&*window, orderBack: std::ptr::null_mut::<AnyObject>()];
            assert!(visible(&window));
        }
        window
    }
}

fn attached(parent: &AnyObject) -> *const AnyObject {
    unsafe { msg_send![parent, attachedSheet] }
}

fn until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        unsafe {
            let run_loop: *mut AnyObject = msg_send![class!(NSRunLoop), currentRunLoop];
            let date: *mut AnyObject =
                msg_send![class!(NSDate), dateWithTimeIntervalSinceNow: 0.01f64];
            let _: () = msg_send![run_loop, runUntilDate: date];
        }
    }
}

fn drain_main_queue() {
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let flag = done.clone();
    assert!(crate::counted::main_queue::soon_on_main(
        crate::counted::token(),
        move || flag.set(true)
    ));
    until("main queue", || done.get());
}

fn set_sharing(started: &ardia_telemetry::test_client::Started, on: bool) {
    started
        .client
        .set_sharing(on, ardia_telemetry::SharingSource::Settings, None);
    until("sharing change", || {
        ardia_telemetry::consent_now().is_some() == on
    });
}

fn verify_real_sheets_on_main_thread() {
    assert!(objc2::MainThreadMarker::new().is_some());
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app, setActivationPolicy: 2isize];
    }
    let started = crate::telemetry::test_client::start_isolated(true);
    let parent = window(false);
    let mut ask = 0;
    for hidden in [false, true] {
        for (depth, cancel, sharing) in [
            (0, false, None),
            (1, false, None),
            (2, false, None),
            (1, true, None),
            (1, false, Some(false)),
            (1, false, Some(true)),
        ] {
            ask += 1;
            let blockers: Vec<_> = (0..depth).map(|_| window(true)).collect();
            let finished = RcBlock::new(|_: isize| {});
            for panel in &blockers {
                unsafe {
                    let _: () =
                        msg_send![&*parent, beginSheet: &**panel, completionHandler: &*finished];
                }
            }
            if let Some(on) = sharing {
                set_sharing(&started, on);
            }
            let done = RcBlock::new(move |_: isize| {
                SHOWN.with(|shown| shown.borrow_mut().remove(&ask));
            });
            attach_sheet(question(ask), parent.clone(), hidden, &done);
            let sheet = SHOWN.with(|shown| sheet_of(&shown.borrow()[&ask].alert));
            let ended = || SHOWN.with(|shown| !shown.borrow().contains_key(&ask));
            if sharing.is_some() {
                set_sharing(&started, false);
                set_sharing(&started, true);
            }
            for panel in &blockers {
                until("blocker attaches", || {
                    std::ptr::eq(attached(&parent), &**panel)
                });
                drain_main_queue();
                assert_eq!(
                    shown_count(),
                    0,
                    "queued doorbell counted (hidden={hidden})"
                );
                if cancel {
                    dismiss_ask(ask);
                    until("queued doorbell ends", ended);
                }
                unsafe {
                    let _: () = msg_send![&*parent, endSheet: &**panel, returnCode: 0isize];
                }
            }
            if !cancel {
                until("doorbell attaches", || {
                    std::ptr::eq(attached(&parent), sheet)
                });
                drain_main_queue();
                assert_eq!(
                    shown_count(),
                    u64::from(sharing.is_none()),
                    "hidden={hidden}, depth={depth}, sharing={sharing:?}"
                );
                dismiss_ask(ask);
            }
            until("all sheets end", || ended() && attached(&parent).is_null());
            drain_main_queue();
            assert_eq!(shown_count(), 0, "late or duplicate count");
        }
    }
    unsafe {
        let _: () = msg_send![&*parent, close];
    }
}

const CHILD: &str = "ARDIA_TEST_MACOS_DOORBELL_SHEET_SHOWN";
const DONE: &str = "MACOS_DOORBELL_SHEET_SHOWN_OK";

#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static RUN_ON_MAIN: extern "C" fn() = run_child_on_main_thread;

extern "C" fn run_child_on_main_thread() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let result = std::panic::catch_unwind(|| {
        objc2::rc::autoreleasepool(|_| verify_real_sheets_on_main_thread());
    });
    if result.is_ok() {
        println!("{DONE}");
    }
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let _ = std::io::Write::flush(&mut std::io::stderr());
    std::process::exit(if result.is_ok() { 0 } else { 1 });
}

#[test]
fn control_doorbell_sheet_counts_shown_only_once_on_screen() {
    let ran = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .env(CHILD, "1")
        .output()
        .expect("child test process");
    let out = String::from_utf8_lossy(&ran.stdout);
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{}: {out}{err}", ran.status);
    assert!(out.contains(DONE), "{out}{err}");
}
