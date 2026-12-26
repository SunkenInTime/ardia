pub type Stop = (f32, f32);

pub fn stop_at(stops: &[Stop], at: f32) -> f32 {
    let Some(first) = stops.first() else {
        return 0.0;
    };
    if at <= first.0 {
        return first.1;
    }
    for pair in stops.windows(2) {
        let ((a, va), (b, vb)) = (pair[0], pair[1]);
        if at <= b {
            return if b - a <= f32::EPSILON {
                vb
            } else {
                va + (vb - va) * (at - a) / (b - a)
            };
        }
    }
    stops.last().map_or(0.0, |last| last.1)
}

pub fn product(a: &[Stop], b: &[Stop]) -> Vec<Stop> {
    let mut at: Vec<f32> = a
        .iter()
        .chain(b)
        .map(|(x, _)| *x)
        .chain([0.0, 1.0])
        .filter(|x| x.is_finite())
        .map(|x| x.clamp(0.0, 1.0))
        .collect();
    at.sort_by(f32::total_cmp);
    at.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    at.into_iter()
        .map(|x| (x, stop_at(a, x) * stop_at(b, x)))
        .collect()
}
