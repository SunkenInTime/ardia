use crate::platform::system_state as platform;

#[cfg(any(windows, test))]
mod windows_values;

pub use platform::*;
#[cfg(any(windows, test))]
pub(crate) use windows_values::{windows_memory_pressure, windows_power_state};

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Once, OnceLock};
use std::time::Duration;

use parking_lot::Mutex;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryPressure {
    #[default]
    Normal,
    Warning,
    Critical,
}

impl MemoryPressure {
    pub fn from_level(level: i64) -> Self {
        match level {
            2 => MemoryPressure::Warning,
            4 => MemoryPressure::Critical,
            _ => MemoryPressure::Normal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            MemoryPressure::Normal => "normal",
            MemoryPressure::Warning => "warning",
            MemoryPressure::Critical => "critical",
        }
    }

    pub const fn severity(self) -> u8 {
        match self {
            MemoryPressure::Normal => 0,
            MemoryPressure::Warning => 1,
            MemoryPressure::Critical => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SystemState {
    pub on_battery: bool,
    pub battery_level: Option<f64>,
    pub low_power_mode: bool,
    pub memory_pressure: MemoryPressure,
    pub physical_memory: u64,
    pub power_unread: bool,
}

impl SystemState {
    pub(crate) fn low_battery(self) -> bool {
        self.battery_level
            .is_some_and(|level| (level * 100.0).round() <= 20.0)
    }

    pub(crate) fn on_battery_if_read(self) -> Option<bool> {
        (!self.power_unread).then_some(self.on_battery)
    }

    pub(crate) fn with_power_of(self, power: Self) -> Self {
        Self {
            memory_pressure: self.memory_pressure,
            physical_memory: self.physical_memory,
            ..power
        }
    }
}

fn trace_memory_pressure(previous: SystemState, next: SystemState) {
    if previous.memory_pressure != next.memory_pressure {
        ardia_profile::trace::flight::note(
            ardia_profile::trace::flight::EventKind::MemoryPressure,
            next.memory_pressure.severity().into(),
            0,
        );
    }
}

pub const LOW_POWER_TEST_KEY: &str = "lowPowerMode";

pub fn low_power_forced(scratch: bool, test: Option<&str>) -> bool {
    if !platform::CAN_FORCE_LOW_POWER || !scratch {
        return false;
    }
    test.filter(|_| !crate::control_peer::signed_for_distribution())
        .and_then(|text| crate::control_peer::test_value(text, LOW_POWER_TEST_KEY))
        .is_some_and(|value| crate::control_peer::truthy(&value))
}

const POWER_ASKED_AGAIN_AFTER: Duration = Duration::from_secs(5);

type Listener = Arc<dyn Fn() + Send + Sync>;
type PowerReader = Box<dyn Fn() -> SystemState + Send + Sync>;

pub(crate) struct WatchHub {
    refresh_lock: Mutex<()>,
    state: Mutex<SystemState>,
    listeners: Mutex<Vec<(u64, Listener)>>,
    next_id: AtomicU64,
    active: AtomicBool,
    started: Once,
    power_reader: OnceLock<PowerReader>,
    power_asked: AtomicBool,
    power_being_read: AtomicBool,
    repeat_waits: AtomicBool,
}

static WATCH_HUB: OnceLock<WatchHub> = OnceLock::new();

fn ask_later(ask: impl FnOnce() + Send + 'static) -> bool {
    #[cfg(test)]
    if crate::held_clock_tests::holds() {
        return crate::held_clock_tests::hold_unless_refused(POWER_ASKED_AGAIN_AFTER, ask);
    }
    crate::counted::schedule_under("ardia-power-read", POWER_ASKED_AGAIN_AFTER, ask)
}

impl WatchHub {
    pub(crate) fn existing() -> Option<&'static Self> {
        WATCH_HUB.get()
    }

    pub(crate) fn snapshot(&self) -> SystemState {
        *self.state.lock()
    }

    pub(crate) fn new(initial: SystemState) -> Self {
        WatchHub {
            refresh_lock: Mutex::new(()),
            state: Mutex::new(initial),
            listeners: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            active: AtomicBool::new(false),
            started: Once::new(),
            power_reader: OnceLock::new(),
            power_asked: AtomicBool::new(false),
            power_being_read: AtomicBool::new(false),
            repeat_waits: AtomicBool::new(false),
        }
    }

    fn global() -> &'static Self {
        let hub = WATCH_HUB.get_or_init(|| WatchHub::new(read_memory_now()));
        if cfg!(test) {
            hub.start_with(|| true, || hub.snapshot());
        } else {
            hub.start_with(platform::start_notifications, platform::read);
        }
        hub
    }

    pub(crate) fn start_with(
        &'static self,
        register: impl FnOnce() -> bool,
        reader: impl Fn() -> SystemState + Send + Sync + 'static,
    ) {
        self.started.call_once(|| {
            let _ = self.power_reader.set(Box::new(reader));
            self.repeat_waits.store(true, Ordering::SeqCst);
            let notified = register();
            self.active.store(true, Ordering::Release);
            self.repeat_waits.store(!notified, Ordering::SeqCst);
            self.ask_for_power();
            if !notified {
                self.keep_asking_for_power();
            }
        });
    }

    fn keep_asking_for_power(&'static self) {
        let waits = ask_later(move || {
            self.ask_for_power();
            self.keep_asking_for_power();
        });
        self.repeat_waits.store(waits, Ordering::SeqCst);
    }

    pub(crate) fn ask_for_power(&'static self) {
        self.power_asked.store(true, Ordering::SeqCst);
        if self.power_being_read.swap(true, Ordering::SeqCst) {
            return;
        }
        let counting = crate::counted::token();
        let start = || {
            crate::counted::thread_under("ardia-power-read", counting, move || {
                ardia_platform::scheduling::ThreadRole::Utility.apply();
                self.read_power_while_asked();
            })
        };
        #[cfg(test)]
        let start = || tests::fail_if_told_to().and_then(|()| start());
        if let Err(problem) = start() {
            self.power_being_read.store(false, Ordering::SeqCst);
            log::warn!("the battery state isn't read: {problem}");
            if !self.repeat_waits.swap(true, Ordering::SeqCst) {
                let waits = ask_later(move || {
                    self.repeat_waits.store(false, Ordering::SeqCst);
                    if self.power_asked.load(Ordering::SeqCst) {
                        self.ask_for_power();
                    }
                });
                if !waits {
                    self.repeat_waits.store(false, Ordering::SeqCst);
                }
            }
        }
    }

    fn read_power_while_asked(&self) {
        let _claim = crate::if_it_crashes::IfItCrashes(|| {
            self.power_being_read.store(false, Ordering::SeqCst);
        });
        loop {
            while self.power_asked.swap(false, Ordering::SeqCst) {
                if let Some(reader) = self.power_reader.get() {
                    self.refresh_with(reader);
                }
            }
            self.power_being_read.store(false, Ordering::SeqCst);
            if !self.power_asked.load(Ordering::SeqCst)
                || self.power_being_read.swap(true, Ordering::SeqCst)
            {
                return;
            }
        }
    }

    pub(crate) fn refresh_with(&self, reader: impl FnOnce() -> SystemState) {
        self.refresh(reader, |_, read| read);
    }

    pub(crate) fn refresh(
        &self,
        reader: impl FnOnce() -> SystemState,
        merge: impl FnOnce(SystemState, SystemState) -> SystemState,
    ) {
        let changed = {
            let _refresh = self.refresh_lock.lock();
            let read = reader();
            let mut guard = self.state.lock();
            let next = merge(*guard, read);
            let previous = std::mem::replace(&mut *guard, next);
            trace_memory_pressure(previous, next);
            previous.on_battery != next.on_battery
                || previous.low_power_mode != next.low_power_mode
                || previous.memory_pressure != next.memory_pressure
                || previous.physical_memory != next.physical_memory
                || previous.power_unread != next.power_unread
                || previous.low_battery() != next.low_battery()
        };
        if changed {
            self.notify_listeners();
        }
    }

    pub(crate) fn refresh_memory(&self, change: impl FnOnce(&mut SystemState)) {
        let changed = {
            let mut guard = self.state.lock();
            let previous = *guard;
            change(&mut guard);
            trace_memory_pressure(previous, *guard);
            previous != *guard
        };
        if changed {
            self.notify_listeners();
        }
    }

    fn notify_listeners(&self) {
        let targets: Vec<Listener> = self
            .listeners
            .lock()
            .iter()
            .map(|(_, listener)| Arc::clone(listener))
            .collect();
        for listener in targets {
            listener();
        }
    }

    pub(crate) fn subscribe(&self, listener: Listener) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.listeners.lock().push((id, listener));
        id
    }

    pub(crate) fn watch(&'static self, on_change: Listener) -> WatchGuard {
        WatchGuard {
            hub: self,
            id: self.subscribe(on_change),
        }
    }

    fn unsubscribe(&self, id: u64) {
        self.listeners.lock().retain(|(known, _)| *known != id);
    }
}

pub(crate) struct WatchGuard {
    hub: &'static WatchHub,
    id: u64,
}

impl WatchGuard {
    pub(crate) fn hub(&self) -> &'static WatchHub {
        self.hub
    }
}

impl std::fmt::Debug for WatchGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatchGuard").field("id", &self.id).finish()
    }
}

impl Drop for WatchGuard {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.id);
    }
}

pub(crate) fn hub() -> &'static WatchHub {
    WatchHub::global()
}

pub fn is_watching() -> bool {
    WATCH_HUB
        .get()
        .is_some_and(|hub| hub.active.load(Ordering::Acquire))
}

pub fn current_for(force_low_power: bool) -> SystemState {
    current_for_hub(WatchHub::existing(), force_low_power)
}

pub(crate) fn current_for_hub(hub: Option<&WatchHub>, force_low_power: bool) -> SystemState {
    let mut state = match hub {
        Some(hub) if hub.active.load(Ordering::Acquire) => hub.snapshot(),
        _ => read_memory_now(),
    };
    state.low_power_mode |= force_low_power;
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::held_clock_tests::HeldClock;
    use std::cell::Cell;

    #[test]
    fn pressure_levels_follow_the_kernel_numbers() {
        assert_eq!(MemoryPressure::from_level(1), MemoryPressure::Normal);
        assert_eq!(MemoryPressure::from_level(2), MemoryPressure::Warning);
        assert_eq!(MemoryPressure::from_level(4), MemoryPressure::Critical);
        assert_eq!(MemoryPressure::from_level(-3), MemoryPressure::Normal);
    }

    #[test]
    fn only_a_scratch_mac_test_instance_can_fake_low_power_mode() {
        let test_build = ardia_platform::OsKind::current().is_mac()
            && !crate::control_peer::signed_for_distribution();
        assert_eq!(low_power_forced(true, Some("lowPowerMode")), test_build);
        assert_eq!(
            low_power_forced(true, Some("appMenu, lowPowerMode=1")),
            test_build
        );
        assert!(!low_power_forced(true, Some("lowPowerMode=0")));
        assert!(!low_power_forced(true, Some("appMenu")));
        assert!(!low_power_forced(true, None));
        assert!(!low_power_forced(false, Some("lowPowerMode")));
    }

    #[test]
    fn unit_tests_never_hear_about_this_machines_power() {
        let hub = hub();
        let heard = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&heard);
        let _watch = hub.watch(Arc::new(move || seen.store(true, Ordering::SeqCst)));
        hub.refresh_with(hub.power_reader.get().expect("a started hub"));
        assert!(!heard.load(Ordering::SeqCst));
        assert!(hub.snapshot().power_unread);
    }

    #[test]
    fn watch_hub_notifies_only_on_state_change_and_unsubscribes() {
        let initial = SystemState {
            on_battery: false,
            battery_level: Some(1.0),
            low_power_mode: false,
            memory_pressure: MemoryPressure::Normal,
            physical_memory: 16 << 30,
            power_unread: false,
        };
        let hub = WatchHub::new(initial);
        hub.active.store(true, Ordering::Release);
        let hits = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&hits);
        let id = hub.subscribe(Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        }));
        hub.refresh_with(|| initial);
        assert_eq!(hits.load(Ordering::Relaxed), 0);
        let on_battery = SystemState {
            on_battery: true,
            battery_level: Some(0.8),
            memory_pressure: MemoryPressure::Warning,
            ..initial
        };
        for snapshot in [initial, on_battery] {
            hub.refresh_with(|| snapshot);
            assert_eq!(
                current_for_hub(Some(&hub), true),
                SystemState {
                    low_power_mode: true,
                    ..snapshot
                }
            );
            assert_eq!(current_for_hub(Some(&hub), false), snapshot);
        }
        assert_eq!(hits.load(Ordering::Relaxed), 1);
        for (level, expected) in [(0.79, 1), (0.20, 2), (0.19, 2), (0.21, 3)] {
            let latest = SystemState {
                battery_level: Some(level),
                ..on_battery
            };
            hub.refresh_with(|| latest);
            assert_eq!(current_for_hub(Some(&hub), false), latest);
            assert_eq!(hits.load(Ordering::Relaxed), expected);
        }
        hub.unsubscribe(id);
        let real_low_power = SystemState {
            low_power_mode: true,
            ..on_battery
        };
        hub.refresh_with(|| real_low_power);
        assert_eq!(current_for_hub(Some(&hub), false), real_low_power);
        assert_eq!(hits.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn concurrent_refresh_never_overwrites_newer_state_with_stale_snapshot() {
        use std::sync::Barrier;

        let base = SystemState {
            on_battery: false,
            battery_level: Some(1.0),
            low_power_mode: false,
            memory_pressure: MemoryPressure::Normal,
            physical_memory: 16 << 30,
            power_unread: false,
        };
        let hub = Arc::new(WatchHub::new(base));
        hub.active.store(true, Ordering::Release);
        let os_low_power = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Barrier::new(2));

        let hub1 = Arc::clone(&hub);
        let os1 = Arc::clone(&os_low_power);
        let entered1 = Arc::clone(&entered);
        let t1 = std::thread::spawn(move || {
            hub1.refresh_with(|| {
                let low = os1.load(Ordering::Acquire);
                entered1.wait();
                std::thread::sleep(Duration::from_millis(50));
                SystemState {
                    on_battery: true,
                    low_power_mode: low,
                    ..base
                }
            });
        });

        entered.wait();
        os_low_power.store(true, Ordering::Release);
        let hub2 = Arc::clone(&hub);
        let os2 = Arc::clone(&os_low_power);
        let t2 = std::thread::spawn(move || {
            hub2.refresh_with(|| SystemState {
                on_battery: true,
                low_power_mode: os2.load(Ordering::Acquire),
                ..base
            });
        });

        t1.join().expect("first refresh finishes");
        t2.join().expect("second refresh finishes");
        assert!(
            hub.state.lock().low_power_mode,
            "stale snapshot from earlier refresh must not overwrite newer low_power_mode=true"
        );
    }

    #[test]
    fn startup_refresh_captures_transitions_during_observer_registration() {
        let initial = SystemState {
            on_battery: false,
            battery_level: Some(1.0),
            low_power_mode: false,
            memory_pressure: MemoryPressure::Normal,
            physical_memory: 16 << 30,
            power_unread: false,
        };
        let transitioned = SystemState {
            on_battery: true,
            low_power_mode: true,
            ..initial
        };
        let hub = leaked(initial);
        let (tell, notices) = std::sync::mpsc::channel();
        hub.subscribe(Arc::new(move || {
            let _ = tell.send(hub.snapshot());
        }));
        let os_state = Arc::new(Mutex::new(initial));
        let read_later = Arc::clone(&os_state);
        hub.start_with(
            || {
                *os_state.lock() = transitioned;
                true
            },
            move || *read_later.lock(),
        );
        assert_eq!(notices.recv_timeout(GIVE_UP), Ok(transitioned));
    }

    const GIVE_UP: Duration = Duration::from_secs(60);

    fn leaked(initial: SystemState) -> &'static WatchHub {
        Box::leak(Box::new(WatchHub::new(initial)))
    }

    #[test]
    fn a_power_read_that_never_answers_never_holds_the_caller() {
        let first = SystemState {
            physical_memory: 16 << 30,
            power_unread: true,
            ..SystemState::default()
        };
        let answered = SystemState {
            on_battery: true,
            battery_level: Some(0.6),
            power_unread: false,
            ..first
        };
        for notified in [true, false] {
            let hub = leaked(first);
            let (tell, notices) = std::sync::mpsc::channel();
            hub.subscribe(Arc::new(move || {
                let _ = tell.send(hub.snapshot());
            }));
            let (asked, waiting) = std::sync::mpsc::channel();
            let (answer, held) = std::sync::mpsc::channel::<SystemState>();
            let held = Mutex::new(held);
            let (started, returned) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                hub.start_with(
                    || notified,
                    move || {
                        let _ = asked.send(());
                        held.lock().recv().unwrap_or(answered)
                    },
                );
                let _ = started.send(current_for_hub(Some(hub), false));
            });
            assert_eq!(
                returned.recv_timeout(GIVE_UP),
                Ok(first),
                "the caller waits for the power read"
            );
            assert_eq!(waiting.recv_timeout(GIVE_UP), Ok(()));
            assert!(notices.try_recv().is_err());
            answer.send(answered).unwrap();
            assert_eq!(notices.recv_timeout(GIVE_UP), Ok(answered));
            assert!(notices.try_recv().is_err());
        }
    }

    #[test]
    fn asking_for_power_never_reads_on_the_callers_thread_and_ends_in_one_more_reading() {
        let first = SystemState {
            physical_memory: 16 << 30,
            power_unread: true,
            ..SystemState::default()
        };
        let plugged_in = SystemState {
            power_unread: false,
            ..first
        };
        let unplugged = SystemState {
            on_battery: true,
            ..plugged_in
        };
        let hub = leaked(first);
        let (tell, notices) = std::sync::mpsc::channel();
        hub.subscribe(Arc::new(move || {
            let _ = tell.send(hub.snapshot());
        }));
        let (begun, readings) = std::sync::mpsc::channel();
        let (answer, held) = std::sync::mpsc::channel::<SystemState>();
        let held = Mutex::new(held);
        let ask_three_times = move || (0..3).for_each(|_| hub.ask_for_power());
        let (started, returned) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            hub.start_with(
                || {
                    ask_three_times();
                    true
                },
                move || {
                    let _ = begun.send(());
                    held.lock().recv().unwrap_or(plugged_in)
                },
            );
            let _ = started.send(());
        });
        assert_eq!(
            returned.recv_timeout(GIVE_UP),
            Ok(()),
            "the caller waits for the reading it asked for"
        );
        assert_eq!(readings.recv_timeout(GIVE_UP), Ok(()));
        ask_three_times();
        assert!(readings.try_recv().is_err(), "two readings at once");
        answer.send(plugged_in).unwrap();
        assert_eq!(notices.recv_timeout(GIVE_UP), Ok(plugged_in));
        assert_eq!(
            readings.recv_timeout(GIVE_UP),
            Ok(()),
            "what was asked during a reading is lost"
        );
        answer.send(unplugged).unwrap();
        assert_eq!(notices.recv_timeout(GIVE_UP), Ok(unplugged));
        let ended = std::time::Instant::now() + GIVE_UP;
        while hub.power_being_read.load(Ordering::SeqCst) {
            assert!(std::time::Instant::now() < ended, "the reading never ends");
            std::thread::yield_now();
        }
        assert!(readings.try_recv().is_err(), "more than one more reading");
    }

    #[test]
    fn a_power_read_that_crashed_lets_the_next_one_answer() {
        let first = SystemState {
            power_unread: true,
            ..SystemState::default()
        };
        let answered = SystemState {
            power_unread: false,
            ..first
        };
        let hub = leaked(first);
        let (tell, notices) = std::sync::mpsc::channel();
        hub.subscribe(Arc::new(move || {
            let _ = tell.send(hub.snapshot());
        }));
        let crashed = AtomicBool::new(false);
        hub.start_with(
            || true,
            move || {
                if !crashed.swap(true, Ordering::SeqCst) {
                    std::panic::resume_unwind(Box::new("told to crash"));
                }
                answered
            },
        );
        let ended = std::time::Instant::now() + GIVE_UP;
        while hub.power_being_read.load(Ordering::SeqCst) {
            assert!(std::time::Instant::now() < ended, "the reading never ends");
            std::thread::yield_now();
        }
        hub.ask_for_power();
        assert_eq!(notices.recv_timeout(GIVE_UP), Ok(answered));
    }

    thread_local! {
        static STARTS_THAT_FAIL: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn fail_if_told_to() -> std::io::Result<()> {
        let left = STARTS_THAT_FAIL.get();
        STARTS_THAT_FAIL.set(left.saturating_sub(1));
        match left {
            0 => Ok(()),
            _ => Err(std::io::Error::other("no more threads")),
        }
    }

    const READ_LATE: SystemState = SystemState {
        on_battery: false,
        battery_level: Some(1.0),
        low_power_mode: false,
        memory_pressure: MemoryPressure::Normal,
        physical_memory: 16 << 30,
        power_unread: false,
    };

    fn hub_whose_workers_fail(
        times: usize,
        notified: bool,
    ) -> (&'static WatchHub, std::sync::mpsc::Receiver<SystemState>) {
        let hub = leaked(SystemState {
            battery_level: None,
            power_unread: true,
            ..READ_LATE
        });
        let (tell, notices) = std::sync::mpsc::channel();
        hub.subscribe(Arc::new(move || {
            let _ = tell.send(hub.snapshot());
        }));
        STARTS_THAT_FAIL.set(1 + times);
        let register = || {
            hub.ask_for_power();
            notified
        };
        hub.start_with(register, || READ_LATE);
        (hub, notices)
    }

    #[test]
    fn a_worker_that_cannot_start_is_tried_again_by_one_timer_until_it_can() {
        for notified in [true, false] {
            let clock = HeldClock::start();
            let (hub, notices) = hub_whose_workers_fail(3, notified);
            assert_eq!(clock.waiting(), 1, "nobody asks again, or two repeats wait");
            hub.ask_for_power();
            assert_eq!(clock.waiting(), 1, "a second repeat waits");
            clock.advance(POWER_ASKED_AGAIN_AFTER - Duration::from_millis(1));
            assert_eq!(STARTS_THAT_FAIL.get(), 1, "asked again too early");
            clock.advance(Duration::from_millis(1));
            assert_eq!(STARTS_THAT_FAIL.get(), 0);
            assert_eq!(clock.waiting(), 1, "it gave up, or two repeats wait");
            assert!(hub.snapshot().power_unread && notices.try_recv().is_err());
            clock.advance(POWER_ASKED_AGAIN_AFTER);
            assert_eq!(notices.recv_timeout(GIVE_UP), Ok(READ_LATE));
            assert_eq!(clock.waiting(), usize::from(!notified));
        }
    }

    #[test]
    fn a_timer_that_cannot_start_leaves_the_next_request_its_repeat() {
        for notified in [true, false] {
            let clock = HeldClock::start();
            clock.refuse_next();
            let (hub, notices) = hub_whose_workers_fail(2, notified);
            assert_eq!(clock.waiting(), 0);
            let marked = hub.repeat_waits.load(Ordering::SeqCst);
            assert!(!marked, "nothing waits, notified: {notified}");
            hub.ask_for_power();
            assert_eq!(clock.waiting(), 1, "notified: {notified}");
            clock.advance(POWER_ASKED_AGAIN_AFTER);
            assert_eq!(notices.recv_timeout(GIVE_UP), Ok(READ_LATE));
            assert_eq!(clock.waiting(), 0, "notified: {notified}");
        }
    }

    #[test]
    fn a_waiting_repeat_asks_nothing_once_a_worker_took_the_request() {
        let clock = HeldClock::start();
        let (hub, notices) = hub_whose_workers_fail(1, true);
        hub.ask_for_power();
        assert_eq!(notices.recv_timeout(GIVE_UP), Ok(READ_LATE));
        assert_eq!(clock.waiting(), 1);
        STARTS_THAT_FAIL.set(1);
        clock.advance(POWER_ASKED_AGAIN_AFTER);
        assert_eq!(STARTS_THAT_FAIL.get(), 1, "it asked once more");
        assert_eq!(clock.waiting(), 0);
    }

    #[test]
    fn windows_pressure_thresholds_and_low_memory_signal_classify_correctly() {
        let ram = 20u64 << 30;
        assert_eq!(
            windows_memory_pressure(ram, ram / 5, false),
            MemoryPressure::Normal
        );
        assert_eq!(
            windows_memory_pressure(ram, ram / 5, true),
            MemoryPressure::Warning
        );
        assert_eq!(
            windows_memory_pressure(ram, ram / 10, false),
            MemoryPressure::Normal
        );
        assert_eq!(
            windows_memory_pressure(ram, ram / 10 - 1, false),
            MemoryPressure::Warning
        );
        assert_eq!(
            windows_memory_pressure(ram, ram / 20, false),
            MemoryPressure::Warning
        );
        assert_eq!(
            windows_memory_pressure(ram, ram / 20 - 1, false),
            MemoryPressure::Critical
        );
        let ram_16g = 16u64 << 30;
        assert_eq!(
            windows_memory_pressure(ram_16g, ram_16g.div_ceil(10), false),
            MemoryPressure::Normal
        );
        assert_eq!(
            windows_memory_pressure(ram_16g, ram_16g / 10, false),
            MemoryPressure::Warning
        );
        assert_eq!(
            windows_memory_pressure(ram_16g, ram_16g.div_ceil(20), false),
            MemoryPressure::Warning
        );
        assert_eq!(
            windows_memory_pressure(ram_16g, ram_16g / 20, false),
            MemoryPressure::Critical
        );
        assert_eq!(windows_memory_pressure(0, 0, false), MemoryPressure::Normal);
        assert_eq!(windows_memory_pressure(0, 0, true), MemoryPressure::Warning);
    }

    #[test]
    fn windows_power_state_decodes_battery_and_energy_saver() {
        assert_eq!(windows_power_state(1, 128, 255, 0), (false, None, false));
        assert_eq!(windows_power_state(0, 1, 75, 0), (true, Some(0.75), false));
        assert_eq!(windows_power_state(0, 2, 18, 1), (true, Some(0.18), true));
        assert_eq!(windows_power_state(1, 255, 100, 1), (false, None, true));
        assert_eq!(windows_power_state(0, 1, 101, 0), (true, None, false));
    }

    #[test]
    fn memory_pressure_refresh_updates_pressure_without_touching_power_state() {
        let initial = SystemState {
            on_battery: true,
            battery_level: Some(0.65),
            low_power_mode: true,
            memory_pressure: MemoryPressure::Normal,
            physical_memory: 24 << 30,
            power_unread: false,
        };
        let hub = WatchHub::new(initial);
        hub.active.store(true, Ordering::Release);
        let hits = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&hits);
        let _id = hub.subscribe(Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        }));
        hub.refresh_memory(|state| state.memory_pressure = MemoryPressure::Normal);
        assert_eq!(hits.load(Ordering::Relaxed), 0);
        hub.refresh_memory(|state| state.memory_pressure = MemoryPressure::Warning);
        assert_eq!(hits.load(Ordering::Relaxed), 1);
        assert_eq!(
            hub.snapshot(),
            SystemState {
                memory_pressure: MemoryPressure::Warning,
                ..initial
            }
        );
        hub.refresh_memory(|state| state.memory_pressure = MemoryPressure::Critical);
        assert_eq!(hits.load(Ordering::Relaxed), 2);
        assert_eq!(hub.snapshot().memory_pressure, MemoryPressure::Critical);
        assert_eq!(hub.snapshot().battery_level, Some(0.65));
    }
}
