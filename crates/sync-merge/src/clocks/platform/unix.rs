use crate::Millis;

#[cfg(target_vendor = "apple")]
const RUNS_IN_SLEEP: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
#[cfg(not(target_vendor = "apple"))]
const RUNS_IN_SLEEP: libc::clockid_t = libc::CLOCK_BOOTTIME;

pub(super) fn through_sleep_ms() -> Millis {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let answer = unsafe { libc::clock_gettime(RUNS_IN_SLEEP, &mut time) };
    assert_eq!(answer, 0, "this system has no clock {RUNS_IN_SLEEP}");
    #[allow(clippy::useless_conversion)]
    let (seconds, nanos) = (Millis::from(time.tv_sec), Millis::from(time.tv_nsec));
    seconds * 1000 + nanos / 1_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_vendor = "apple")]
    fn since_start_with_sleep() -> Millis {
        unsafe extern "C" {
            fn mach_continuous_time() -> u64;
            fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
        }
        let mut base = [0_u32; 2];
        assert_eq!(unsafe { mach_timebase_info(&mut base) }, 0);
        let ticks = u128::from(unsafe { mach_continuous_time() });
        let nanos = ticks * u128::from(base[0]) / u128::from(base[1]);
        Millis::try_from(nanos / 1_000_000).unwrap()
    }

    #[cfg(not(target_vendor = "apple"))]
    fn since_start_with_sleep() -> Millis {
        let text = std::fs::read("/proc/uptime").unwrap();
        let text = String::from_utf8_lossy(&text);
        let seconds: f64 = text.split_whitespace().next().unwrap().parse().unwrap();
        (seconds * 1000.0) as Millis
    }

    #[test]
    fn it_reads_the_clock_that_counts_sleep() {
        let before = since_start_with_sleep();
        let now = through_sleep_ms();
        let after = since_start_with_sleep();
        assert!(
            (before - 20..=after + 20).contains(&now),
            "{before} {now} {after}"
        );
    }
}
