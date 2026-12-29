#[cfg_attr(unix, path = "clocks/platform/unix.rs")]
#[cfg_attr(windows, path = "clocks/platform/windows.rs")]
mod platform;

use crate::Millis;

pub fn steady_ms() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
        * 1000.0
}

pub fn through_sleep_ms() -> Millis {
    platform::through_sleep_ms()
}

pub type ClockSource = std::sync::Arc<dyn Fn() -> Clocks + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub struct Clocks {
    pub wall: Millis,
    pub passed: Millis,
}

impl Clocks {
    pub fn read() -> Clocks {
        Clocks {
            wall: crate::now_ms(),
            passed: through_sleep_ms(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_that_runs_through_sleep_keeps_step_with_an_awake_computer() {
        let (before, began) = (through_sleep_ms(), std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(30));
        let least = began.elapsed().as_millis() as Millis;
        let passed = through_sleep_ms() - before;
        assert!(passed + 1 >= least, "{passed} of {least} ms");
    }
}
