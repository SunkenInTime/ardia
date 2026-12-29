use std::{
    cell::{Cell, RefCell},
    io,
    os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
    rc::Rc,
    time::Duration,
};

#[derive(Clone)]
pub(crate) struct FrameTimer {
    fd: Rc<OwnedFd>,
    interval: Duration,
    armed: Rc<Cell<bool>>,
}

impl FrameTimer {
    pub(crate) fn new(interval: Duration) -> io::Result<Self> {
        let raw = unsafe {
            libc::timerfd_create(
                libc::CLOCK_MONOTONIC,
                libc::TFD_NONBLOCK | libc::TFD_CLOEXEC,
            )
        };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let timer = Self {
            fd: Rc::new(unsafe { OwnedFd::from_raw_fd(raw) }),
            interval: interval.max(Duration::from_millis(1)),
            armed: Rc::new(Cell::new(false)),
        };
        timer.arm()?;
        Ok(timer)
    }

    #[cfg(test)]
    pub(crate) fn is_armed(&self) -> bool {
        self.armed.get()
    }

    pub(crate) fn arm(&self) -> io::Result<()> {
        if self.armed.get() {
            return Ok(());
        }
        self.arm_after(Duration::from_nanos(1))
    }

    pub(crate) fn arm_after(&self, delay: Duration) -> io::Result<()> {
        self.set(libc::itimerspec {
            it_interval: timespec(self.interval),
            it_value: timespec(delay.max(Duration::from_nanos(1))),
        })?;
        self.armed.set(true);
        Ok(())
    }

    pub(crate) fn disarm(&self) -> io::Result<()> {
        if !self.armed.get() {
            return Ok(());
        }
        self.set(libc::itimerspec {
            it_interval: timespec(Duration::ZERO),
            it_value: timespec(Duration::ZERO),
        })?;
        self.armed.set(false);
        self.acknowledge();
        Ok(())
    }

    fn set(&self, spec: libc::itimerspec) -> io::Result<()> {
        if unsafe { libc::timerfd_settime(self.fd.as_raw_fd(), 0, &spec, std::ptr::null_mut()) } < 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(crate) fn acknowledge(&self) {
        let mut expirations = 0u64;
        unsafe {
            libc::read(
                self.fd.as_raw_fd(),
                (&mut expirations as *mut u64).cast(),
                std::mem::size_of::<u64>(),
            );
        }
    }
}

fn timespec(duration: Duration) -> libc::timespec {
    libc::timespec {
        tv_sec: duration.as_secs() as libc::time_t,
        tv_nsec: duration.subsec_nanos() as libc::c_long,
    }
}

impl AsFd for FrameTimer {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

const REFUSED_FRAME_RETRIES: u8 = 3;

#[derive(Default)]
pub(crate) struct FrameDemand {
    requested: Cell<bool>,
    refused_in_a_row: Cell<u8>,
    timer: RefCell<Option<FrameTimer>>,
}

impl FrameDemand {
    pub(crate) fn request(&self) {
        self.requested.set(true);
        if let Some(timer) = self.timer.borrow().as_ref()
            && let Err(error) = timer.arm()
        {
            log::error!("arming the X11 frame timer: {error}");
        }
    }

    pub(crate) fn request_after(&self, delay: Duration) {
        self.requested.set(true);
        if let Some(timer) = self.timer.borrow().as_ref()
            && let Err(error) = timer.arm_after(delay)
        {
            log::error!("delaying the X11 frame timer: {error}");
        }
    }

    pub(crate) fn attach(&self, timer: FrameTimer) {
        self.requested.set(true);
        *self.timer.borrow_mut() = Some(timer);
    }

    pub(crate) fn detach(&self) {
        self.timer.borrow_mut().take();
    }

    pub(crate) fn record_draw(&self, drew: bool) {
        self.refused_in_a_row.set(if drew {
            0
        } else {
            self.refused_in_a_row.get().saturating_add(1)
        });
    }

    pub(crate) fn retries_refused_frame(&self) -> bool {
        (1..=REFUSED_FRAME_RETRIES).contains(&self.refused_in_a_row.get())
    }

    pub(crate) fn begin_frame(&self) {
        self.requested.set(false);
    }

    pub(crate) fn settle(&self) {
        if self.requested.get() {
            return;
        }
        if let Some(timer) = self.timer.borrow().as_ref()
            && let Err(error) = timer.disarm()
        {
            log::error!("disarming the X11 frame timer: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(timer: &FrameTimer) -> bool {
        let mut poll = libc::pollfd {
            fd: timer.as_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        unsafe { libc::poll(&mut poll, 1, 50) > 0 }
    }

    #[test]
    fn a_delayed_request_isnt_hurried_by_later_ones() {
        let timer = FrameTimer::new(Duration::from_millis(1)).unwrap();
        let demand = FrameDemand::default();
        demand.attach(timer.clone());
        assert!(pending(&timer));
        timer.acknowledge();

        demand.begin_frame();
        demand.request_after(Duration::from_secs(60));
        demand.request();
        demand.settle();
        assert!(timer.is_armed());
        assert!(!pending(&timer), "another update doesn't draw early");

        demand.request_after(Duration::from_millis(5));
        assert!(pending(&timer), "the delayed frame comes");
    }

    #[test]
    fn a_refused_frame_is_retried_three_times_until_one_is_drawn() {
        for draws in 0..1u32 << 10 {
            let demand = FrameDemand::default();
            assert!(!demand.retries_refused_frame());
            let mut refused = 0;
            for step in 0..10 {
                let drew = draws & (1 << step) != 0;
                demand.record_draw(drew);
                refused = if drew { 0 } else { refused + 1 };
                assert_eq!(
                    demand.retries_refused_frame(),
                    refused > 0 && refused <= 3,
                    "{draws:010b} step {step}"
                );
            }
        }
        let demand = FrameDemand::default();
        for _ in 0..1_000 {
            demand.record_draw(false);
        }
        assert!(
            !demand.retries_refused_frame(),
            "a surface that never recovers stops costing frames"
        );
        demand.record_draw(true);
        demand.record_draw(false);
        assert!(demand.retries_refused_frame());
    }

    #[test]
    fn an_idle_frame_disarms_the_timer_until_demand_returns() {
        let timer = FrameTimer::new(Duration::from_millis(1)).unwrap();
        let demand = FrameDemand::default();
        demand.attach(timer.clone());
        assert!(pending(&timer));
        timer.acknowledge();

        demand.begin_frame();
        demand.request();
        demand.settle();
        assert!(timer.is_armed());

        demand.begin_frame();
        demand.settle();
        assert!(!timer.is_armed());
        assert!(!pending(&timer));

        demand.request();
        assert!(timer.is_armed());
        assert!(pending(&timer));

        demand.detach();
        demand.begin_frame();
        demand.settle();
        assert!(timer.is_armed());
    }
}
