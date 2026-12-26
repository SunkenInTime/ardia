use std::time::Duration;

const TRY_AGAIN_AFTER: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 5_000 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    Settled,
    Refused,
}

pub(crate) fn try_until_settled(
    what: &'static str,
    start: impl Fn() -> Start + Send + 'static,
) -> bool {
    let timed = crate::counted::schedule_under(what, TRY_AGAIN_AFTER, move || {
        if start() == Start::Refused {
            try_until_settled(what, start);
        }
    });
    if !timed {
        log::warn!("[watch] the {what} doesn't start until Ardia starts again");
    }
    timed
}
