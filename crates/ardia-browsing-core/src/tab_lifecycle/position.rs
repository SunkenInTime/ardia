use super::TabEntry;

pub const POSITION_STEP: f64 = 1024.0;

#[must_use]
pub fn position_between(lower: Option<f64>, upper: Option<f64>) -> Option<f64> {
    match (lower, upper) {
        (None, None) => Some(0.0),
        (Some(lower), None) => Some(lower + POSITION_STEP),
        (None, Some(upper)) => Some(upper - POSITION_STEP),
        (Some(lower), Some(upper)) => {
            let middle = f64::midpoint(lower, upper);
            (middle > lower && middle < upper && upper - lower > 1e-6).then_some(middle)
        }
    }
}

#[must_use]
pub fn end_position(positions: impl DoubleEndedIterator<Item = f64>) -> f64 {
    positions.last().map_or(0.0, |last| last + POSITION_STEP)
}

pub(super) fn renumber(list: &mut [TabEntry]) {
    let mut position = 0.0;
    for tab in list {
        tab.position = position;
        position += POSITION_STEP;
    }
}

pub(super) fn place_after(
    list: &mut [TabEntry],
    after: Option<&str>,
    repositioned: &mut Vec<(String, f64)>,
) -> f64 {
    let end = end_position(list.iter().map(|tab| tab.position));
    let Some(index) = after.and_then(|after_id| list.iter().position(|tab| tab.id == after_id))
    else {
        return end;
    };
    let here = list.get(index).map(|tab| tab.position);
    let next = list.get(index.saturating_add(1)).map(|tab| tab.position);
    if let Some(between) = position_between(here, next) {
        return between;
    }
    renumber(list);
    for tab in list.iter() {
        repositioned.push((tab.id.clone(), tab.position));
    }
    list.get(index)
        .map_or(end, |tab| tab.position + POSITION_STEP / 2.0)
}

#[cfg(kani)]
#[kani::proof]
fn position_between_stays_strictly_ordered() {
    let lower: f64 = kani::any();
    let upper: f64 = kani::any();
    kani::assume(lower.is_finite() && upper.is_finite());
    kani::assume(lower.abs() < 1e12 && upper.abs() < 1e12);
    if let Some(mid) = position_between(Some(lower), Some(upper)) {
        assert!(mid > lower && mid < upper);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midpoint_respects_order_and_precision_floor() {
        assert_eq!(position_between(None, None), Some(0.0));
        assert_eq!(position_between(Some(0.0), None), Some(POSITION_STEP));
        assert_eq!(position_between(None, Some(0.0)), Some(-POSITION_STEP));
        assert_eq!(position_between(Some(0.0), Some(1024.0)), Some(512.0));
        assert_eq!(position_between(Some(1.0), Some(1.0 + 1e-7)), None);
        assert_eq!(position_between(Some(5.0), Some(5.0)), None);
        assert_eq!(position_between(Some(10.0), Some(5.0)), None);
    }
}
