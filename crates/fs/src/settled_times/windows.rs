use std::fs::Metadata;
use std::time::{Duration, SystemTime};

use super::newest_time;

pub(crate) fn newest_of(meta: &Metadata, change_time: i64) -> Option<SystemTime> {
    const TICKS_A_SECOND: u64 = 10_000_000;
    const SECONDS_FROM_1601_TO_1970: u64 = 11_644_473_600;
    let ticks = u64::try_from(change_time).ok()?;
    let since = Duration::new(
        (ticks / TICKS_A_SECOND).checked_sub(SECONDS_FROM_1601_TO_1970)?,
        (ticks % TICKS_A_SECOND) as u32 * 100,
    );
    let changed = SystemTime::UNIX_EPOCH.checked_add(since)?;
    Some(newest_time(meta)?.max(changed))
}
