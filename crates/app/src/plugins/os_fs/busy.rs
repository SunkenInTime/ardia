use std::io;
use std::time::Duration;

pub(crate) const RETRY_DELAYS_MS: [u64; 6] = [1, 2, 4, 8, 16, 32];

pub(crate) fn may_clear(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 6704 | 6800))
        || error.kind() == io::ErrorKind::PermissionDenied
}

pub(crate) fn once_free<T>(
    mut attempt: impl FnMut() -> io::Result<T>,
    mut pause: impl FnMut(Duration),
) -> io::Result<T> {
    for delay in RETRY_DELAYS_MS {
        match attempt() {
            Err(error) if may_clear(&error) => pause(Duration::from_millis(delay)),
            settled => return settled,
        }
    }
    attempt()
}

pub(crate) fn publish(
    rewrite: impl FnMut() -> io::Result<bool>,
    replace: impl FnOnce() -> io::Result<()>,
    pause: impl FnMut(Duration),
) -> io::Result<()> {
    match once_free(rewrite, pause) {
        Ok(true) => Ok(()),
        _ => replace(),
    }
}

#[cfg(test)]
mod orders;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swap_waits_only_for_a_file_that_may_come_free() {
        let run = |code: i32, free_after: usize| {
            let (mut tries, mut waited) = (0, 0);
            let outcome = once_free(
                || {
                    tries += 1;
                    if tries > free_after {
                        Ok(())
                    } else {
                        Err(io::Error::from_raw_os_error(code))
                    }
                },
                |_| waited += 1,
            );
            (outcome.is_ok(), waited)
        };
        for busy in [32, 6704, 6800] {
            assert_eq!(run(busy, 0), (true, 0));
            assert_eq!(run(busy, 6), (true, 6));
            assert_eq!(run(busy, 7), (false, 6), "it gives up");
        }
        assert_eq!(run(2, 1), (false, 0), "a missing file is no wait");
    }
}
