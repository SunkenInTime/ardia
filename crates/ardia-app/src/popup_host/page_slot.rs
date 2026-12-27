use ardia_engine::Rect;

pub(crate) fn slot_distance(frame: Rect, point: (i32, i32), scale: f64) -> Option<f64> {
    crate::page_overlays::distance_from_bottom(
        (f64::from(point.0), f64::from(point.1)),
        (frame.x, frame.y, frame.width, frame.height),
        true,
    )
    .map(|distance| distance / scale)
}
