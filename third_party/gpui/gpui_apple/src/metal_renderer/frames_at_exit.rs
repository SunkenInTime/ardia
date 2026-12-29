use objc2::runtime::ProtocolObject;
use objc2_metal::MTLCommandBuffer;

#[cfg(any(test, feature = "test-support"))]
mod running {
    use std::{
        ptr::NonNull,
        sync::Once,
        time::{Duration, Instant},
    };

    use block2::RcBlock;
    use objc2::runtime::ProtocolObject;
    use objc2_metal::MTLCommandBuffer;
    use parking_lot::{Condvar, Mutex};

    const LONGEST_WAIT: Duration = Duration::from_secs(10);

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(super) struct Frames(usize);

    impl Frames {
        pub(super) const NONE: Self = Self(0);

        pub(super) fn begin(&mut self) {
            self.0 += 1;
        }

        pub(super) fn end(&mut self) -> bool {
            self.0 -= 1;
            self.0 == 0
        }

        pub(super) fn left_at_exit(self, timed_out: bool) -> Option<usize> {
            (self.0 == 0 || timed_out).then_some(self.0)
        }
    }

    pub(super) struct Running {
        frames: Mutex<Frames>,
        all_ended: Condvar,
    }

    pub(super) static RUNNING: Running = Running::new();

    impl Running {
        pub(super) const fn new() -> Self {
            Self {
                frames: Mutex::new(Frames::NONE),
                all_ended: Condvar::new(),
            }
        }

        pub(super) fn begin(&self) {
            self.frames.lock().begin();
        }

        pub(super) fn end(&self) {
            let last = self.frames.lock().end();
            if last {
                self.all_ended.notify_all();
            }
        }

        pub(super) fn wait(&self, longest: Duration) -> usize {
            let deadline = Instant::now() + longest;
            let mut timed_out = false;
            let mut frames = self.frames.lock();
            loop {
                if let Some(left) = frames.left_at_exit(timed_out) {
                    return left;
                }
                timed_out = self.all_ended.wait_until(&mut frames, deadline).timed_out();
            }
        }
    }

    extern "C" fn wait_before_exit() {
        let left = RUNNING.wait(LONGEST_WAIT);
        if left > 0 {
            eprintln!("{left} frame(s) were still on the GPU when the process ended");
        }
    }

    pub(super) fn watch(frame: &ProtocolObject<dyn MTLCommandBuffer>) {
        static REGISTERED: Once = Once::new();
        REGISTERED.call_once(|| unsafe {
            libc::atexit(wait_before_exit);
        });
        RUNNING.begin();
        let ended = RcBlock::new(|_: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| RUNNING.end());
        unsafe { frame.addCompletedHandler(RcBlock::as_ptr(&ended)) };
    }
}

pub(crate) fn submit(frame: &ProtocolObject<dyn MTLCommandBuffer>) {
    #[cfg(any(test, feature = "test-support"))]
    running::watch(frame);
    frame.commit();
}

#[cfg(test)]
mod tests {
    use std::{
        process::{Command, exit},
        sync::OnceLock,
        time::Duration,
    };

    use gpui::{DevicePixels, Scene, size};
    use objc2::rc::Retained;
    use objc2_metal::MTLCommandBufferStatus;
    use parking_lot::Mutex;

    use super::{super::MetalRenderer, *};
    use crate::metal_renderer::GpuQueueStall;

    const LEAVES_A_FRAME: &str = "ARDIA_LEAVES_A_FRAME_ON_THE_GPU";
    const CASE: &str = "metal_renderer::frames_at_exit::tests::a_process_that_leaves_a_frame";

    struct Frame(Retained<ProtocolObject<dyn MTLCommandBuffer>>);

    unsafe impl Send for Frame {}
    unsafe impl Sync for Frame {}

    static FRAME: OnceLock<Frame> = OnceLock::new();
    static STALL: Mutex<Option<GpuQueueStall>> = Mutex::new(None);

    extern "C" fn tell_how_the_frame_ended() {
        eprintln!(
            "the last frame at exit: {:?}",
            FRAME.get().map(|frame| frame.0.status())
        );
    }

    extern "C" fn let_the_frame_go_a_little_later() {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            STALL.lock().take();
        });
    }

    #[test]
    fn a_process_that_leaves_a_frame() {
        if std::env::var_os(LEAVES_A_FRAME).is_none() {
            return;
        }
        unsafe { libc::atexit(tell_how_the_frame_ended) };
        let mut renderer =
            MetalRenderer::new(Default::default(), false, false).expect("a renderer");
        renderer.update_drawable_size(size(DevicePixels(16), DevicePixels(16)));
        *STALL.lock() = Some(renderer.stall_gpu_queue().expect("a stalled queue"));
        let frame = renderer.draw(&Scene::default()).expect("a frame");
        assert_ne!(frame.status(), MTLCommandBufferStatus::Completed);
        assert!(FRAME.set(Frame(frame)).is_ok());
        unsafe { libc::atexit(let_the_frame_go_a_little_later) };
        exit(0);
    }

    #[test]
    fn a_test_process_waits_for_its_last_frame_before_it_ends() {
        let ended = Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", CASE, "--nocapture", "--test-threads=1"])
            .env(LEAVES_A_FRAME, "1")
            .output()
            .expect("the program that leaves a frame runs");
        let told = String::from_utf8_lossy(&ended.stderr);
        let done = format!(
            "the last frame at exit: {:?}",
            Some(MTLCommandBufferStatus::Completed)
        );
        assert!(ended.status.success(), "{told}");
        assert!(told.contains(&done), "{told}");
    }

    #[test]
    fn the_wait_gives_up_on_a_frame_that_never_ends() {
        let running = running::Running::new();
        assert_eq!(running.wait(Duration::ZERO), 0);
        running.begin();
        running.begin();
        assert_eq!(running.wait(Duration::ZERO), 2);
        running.end();
        assert_eq!(running.wait(Duration::from_millis(1)), 1);
        running.end();
        assert_eq!(running.wait(Duration::ZERO), 0);
    }
}

#[cfg(test)]
mod orderings {
    use std::collections::HashSet;

    use super::running::Frames;

    const FRAMES: usize = 3;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Frame {
        Unsent,
        Counted,
        OnTheGpu,
        OwesAWake,
        Done,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Exit {
        NotYet,
        Checks { timed_out: bool },
        Sleeps,
        Left,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct Moment {
        frames: [Frame; FRAMES],
        counted: Frames,
        exit: Exit,
    }

    #[derive(Clone, Copy)]
    struct Rules {
        end: fn(&mut Frames) -> bool,
        left_at_exit: fn(Frames, bool) -> Option<usize>,
        counts_after_sending: bool,
    }

    const REAL: Rules = Rules {
        end: Frames::end,
        left_at_exit: Frames::left_at_exit,
        counts_after_sending: false,
    };

    #[derive(Debug, Default)]
    struct Seen {
        moments: usize,
        left_with_none: usize,
        left_after_the_deadline: usize,
    }

    fn outstanding(moment: &Moment) -> usize {
        moment
            .frames
            .iter()
            .filter(|frame| matches!(frame, Frame::Counted | Frame::OnTheGpu))
            .count()
    }

    fn step_a_frame(moment: Moment, at: usize, rules: Rules) -> Option<Moment> {
        let mut next = moment;
        next.frames[at] = match moment.frames[at] {
            Frame::Unsent => {
                if !rules.counts_after_sending {
                    next.counted.begin();
                }
                Frame::Counted
            }
            Frame::Counted => {
                if rules.counts_after_sending {
                    next.counted.begin();
                }
                Frame::OnTheGpu
            }
            Frame::OnTheGpu => {
                if (rules.end)(&mut next.counted) {
                    Frame::OwesAWake
                } else {
                    Frame::Done
                }
            }
            Frame::OwesAWake => {
                if moment.exit == Exit::Sleeps {
                    next.exit = Exit::Checks { timed_out: false };
                }
                Frame::Done
            }
            Frame::Done => return None,
        };
        Some(next)
    }

    fn step_the_exit(moment: Moment, rules: Rules, seen: &mut Seen) -> Result<Vec<Moment>, String> {
        let to = |exit| Moment { exit, ..moment };
        Ok(match moment.exit {
            Exit::NotYet => vec![to(Exit::Checks { timed_out: false })],
            Exit::Checks { timed_out } => {
                let Some(left) = (rules.left_at_exit)(moment.counted, timed_out) else {
                    return Ok(vec![to(Exit::Sleeps)]);
                };
                if left != outstanding(&moment) {
                    return Err(format!("the exit reports {left} frame(s): {moment:?}"));
                }
                if left > 0 && !timed_out {
                    return Err(format!("the exit left before its deadline: {moment:?}"));
                }
                if left > 0 {
                    seen.left_after_the_deadline += 1;
                } else {
                    seen.left_with_none += 1;
                }
                vec![to(Exit::Left)]
            }
            Exit::Sleeps => vec![
                to(Exit::Checks { timed_out: false }),
                to(Exit::Checks { timed_out: true }),
            ],
            Exit::Left => Vec::new(),
        })
    }

    fn explore(rules: Rules) -> Result<Seen, String> {
        let start = Moment {
            frames: [Frame::Unsent; FRAMES],
            counted: Frames::NONE,
            exit: Exit::NotYet,
        };
        let mut seen = Seen::default();
        let mut met = HashSet::from([start]);
        let mut open = vec![start];
        while let Some(moment) = open.pop() {
            seen.moments += 1;
            let frames: Vec<_> = (0..FRAMES)
                .filter_map(|at| step_a_frame(moment, at, rules))
                .collect();
            let wake_is_coming = moment
                .frames
                .iter()
                .any(|frame| !matches!(frame, Frame::Unsent | Frame::Done));
            if moment.exit == Exit::Sleeps && !wake_is_coming {
                return Err(format!("nothing wakes the exit: {moment:?}"));
            }
            for next in frames
                .into_iter()
                .chain(step_the_exit(moment, rules, &mut seen)?)
            {
                if met.insert(next) {
                    open.push(next);
                }
            }
        }
        Ok(seen)
    }

    #[test]
    fn in_every_order_the_exit_leaves_no_frame_behind_before_its_deadline() {
        let seen = explore(REAL).expect("every order holds");
        assert!(seen.moments > 100, "{seen:?}");
        assert!(seen.left_with_none > 0, "{seen:?}");
        assert!(seen.left_after_the_deadline > 0, "{seen:?}");
    }

    #[test]
    fn the_search_finds_each_broken_rule() {
        let never_wakes = Rules {
            end: |frames| {
                frames.end();
                false
            },
            ..REAL
        };
        let never_waits = Rules {
            left_at_exit: |frames, _| frames.left_at_exit(true),
            ..REAL
        };
        let hides_the_rest = Rules {
            left_at_exit: |frames, timed_out| frames.left_at_exit(timed_out).map(|_| 0),
            ..REAL
        };
        let counts_too_late = Rules {
            counts_after_sending: true,
            ..REAL
        };
        for (rules, found) in [
            (never_wakes, "nothing wakes the exit"),
            (never_waits, "left before its deadline"),
            (hides_the_rest, "reports 0 frame(s)"),
            (counts_too_late, "reports 0 frame(s)"),
        ] {
            let problem = explore(rules).expect_err(found);
            assert!(problem.contains(found), "{problem}");
        }
    }
}
