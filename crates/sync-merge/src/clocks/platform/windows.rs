use crate::Millis;

pub(super) fn through_sleep_ms() -> Millis {
    super::steady_ms() as Millis
}
