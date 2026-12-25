use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use gpui::Window;

pub const USABLE_GAP: Duration = Duration::from_millis(50);
pub const USABLE_GIVE_UP: Duration = Duration::from_secs(30);

struct LaunchFrames {
    content_at: AtomicI64,
    usable_at: AtomicI64,
}

static LAUNCH: LaunchFrames = LaunchFrames::new();

fn now_ms() -> i64 {
    ardia_telemetry::ids::now_ms()
}

fn noted(mark: &AtomicI64) -> Option<i64> {
    Some(mark.load(Ordering::Acquire)).filter(|at| *at > 0)
}

fn note_once(mark: &AtomicI64, at: i64) -> bool {
    mark.compare_exchange(0, at, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

pub fn content_at() -> Option<i64> {
    noted(&LAUNCH.content_at)
}

pub fn usable_at() -> Option<i64> {
    noted(&LAUNCH.usable_at)
}

pub fn answered_in_time(waited: Duration, since_content: Duration) -> bool {
    waited < USABLE_GAP || since_content > USABLE_GIVE_UP
}

pub fn watch_journey_frames(window: &Window) {
    window
        .on_frame_presented(|_, _, _| ardia_telemetry::journeys::frame_presented(now_ms()))
        .detach();
}

pub fn watch_for_the_first_frame(window: &Window, host: std::sync::Weak<dyn crate::host::UiHost>) {
    watch_first_frame(&LAUNCH, window, move || {
        if let Some(host) = host.upgrade() {
            host.note_usable_window();
        }
    });
}

impl LaunchFrames {
    const fn new() -> Self {
        Self {
            content_at: AtomicI64::new(0),
            usable_at: AtomicI64::new(0),
        }
    }
}

fn watch_first_frame(
    launch: &'static LaunchFrames,
    window: &Window,
    usable: impl Fn() + Clone + 'static,
) {
    if noted(&launch.content_at).is_some() {
        return;
    }
    window
        .on_frame_presented(move |_, _, cx| {
            if !note_once(&launch.content_at, now_ms()) {
                return;
            }
            let painted = Instant::now();
            let usable = usable.clone();
            cx.spawn(async move |cx| {
                loop {
                    let asked = Instant::now();
                    cx.background_executor().timer(Duration::ZERO).await;
                    let answered = cx.update(|_| Instant::now());
                    if answered_in_time(answered - asked, answered - painted) {
                        if note_once(&launch.usable_at, now_ms()) {
                            usable();
                        }
                        return;
                    }
                }
            })
            .detach();
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{AnyWindowHandle, IntoElement, Render, TestAppContext, div};

    use super::*;

    #[test]
    fn the_main_thread_counts_as_usable_once_it_answers_within_fifty_ms() {
        assert!(answered_in_time(Duration::from_millis(10), Duration::ZERO));
        assert!(!answered_in_time(
            Duration::from_millis(80),
            Duration::from_secs(1)
        ));
        assert!(answered_in_time(
            Duration::from_millis(80),
            Duration::from_secs(31)
        ));
    }

    #[test]
    fn only_the_first_time_is_kept() {
        let mark = AtomicI64::new(0);
        assert_eq!(noted(&mark), None);
        assert!(note_once(&mark, 1_000));
        assert!(!note_once(&mark, 2_000));
        assert_eq!(noted(&mark), Some(1_000));
    }

    struct Plain;

    impl Render for Plain {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn open(cx: &mut TestAppContext, launch: &'static LaunchFrames) -> (AnyWindowHandle, Told) {
        let told = Told::default();
        let tell = Rc::clone(&told);
        let handle = cx.add_window(|window, _| {
            watch_first_frame(launch, window, move || tell.set(tell.get() + 1));
            Plain
        });
        (handle.into(), told)
    }

    type Told = Rc<Cell<usize>>;

    fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.simulate_display_frame(window);
        for _ in 0..100 {
            cx.executor().advance_clock(Duration::from_millis(1));
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn the_first_window_that_draws_is_told_once_even_if_an_earlier_one_closed(
        cx: &mut TestAppContext,
    ) {
        let launch: &'static LaunchFrames = Box::leak(Box::new(LaunchFrames::new()));
        let (closed, never) = open(cx, launch);
        closed
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(noted(&launch.content_at), None, "it closed before a frame");

        let (second, told) = open(cx, launch);
        let (third, late) = open(cx, launch);
        assert_eq!(told.get(), 0, "nothing is on screen yet");
        draw(cx, second);
        assert_eq!((never.get(), told.get(), late.get()), (0, 1, 0));
        let times = || (noted(&launch.content_at), noted(&launch.usable_at));
        let first = times();
        assert!(first.0.is_some() && first.1.is_some());

        draw(cx, third);
        draw(cx, second);
        let (fourth, later) = open(cx, launch);
        draw(cx, fourth);
        assert_eq!(
            (told.get(), late.get(), later.get()),
            (1, 0, 0),
            "only once"
        );
        assert_eq!(times(), first, "the launch times stay those of the first");
    }
}
