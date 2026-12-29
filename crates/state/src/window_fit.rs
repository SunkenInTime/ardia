const STEP: f64 = 28.0;
const MOST_STEPS: u8 = 64;
const ROUNDING: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn overlap(self, other: Rect) -> f64 {
        let w = (self.x + self.w).min(other.x + other.w) - self.x.max(other.x);
        let h = (self.y + self.h).min(other.y + other.h) - self.y.max(other.y);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }

    pub fn holds(self, inner: Rect) -> bool {
        inner.x >= self.x
            && inner.y >= self.y
            && inner.x + inner.w <= self.x + self.w
            && inner.y + inner.h <= self.y + self.h
    }

    pub fn usable(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.w.is_finite()
            && self.h.is_finite()
            && self.w > 0.0
            && self.h > 0.0
    }

    fn covers_exactly(self, other: Rect) -> bool {
        (self.x - other.x).abs() <= ROUNDING
            && (self.y - other.y).abs() <= ROUNDING
            && (self.w - other.w).abs() <= ROUNDING
            && (self.h - other.h).abs() <= ROUNDING
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub bounds: Rect,
    pub visible: Rect,
}

fn centred(start: f64, extent: f64, side: f64) -> f64 {
    (start + (extent - side) / 2.0)
        .round()
        .clamp(start, (start + extent - side).max(start))
}

fn kept(origin: f64, start: f64, extent: f64, side: f64) -> f64 {
    origin.clamp(start, (start + extent - side).max(start))
}

pub fn on_screen(frame: Rect, screens: &[Rect], target: usize, visible: Rect) -> Rect {
    placed(
        frame,
        holds_most(frame, screens.iter().copied(), target),
        visible,
    )
}

fn holds_most(frame: Rect, screens: impl Iterator<Item = Rect> + Clone, target: usize) -> bool {
    let mine = screens
        .clone()
        .nth(target)
        .map_or(0.0, |screen| frame.overlap(screen));
    mine > 0.0
        && screens
            .enumerate()
            .all(|(index, screen)| index == target || frame.overlap(screen) <= mine)
}

fn placed(frame: Rect, keep: bool, visible: Rect) -> Rect {
    let w = frame.w.min(visible.w);
    let h = frame.h.min(visible.h);
    if keep {
        Rect {
            x: kept(frame.x, visible.x, visible.w, w),
            y: kept(frame.y, visible.y, visible.h, h),
            w,
            h,
        }
    } else {
        Rect {
            x: centred(visible.x, visible.w, w),
            y: centred(visible.y, visible.h, h),
            w,
            h,
        }
    }
}

pub fn display_for(frame: Rect, displays: &[Display], primary: Option<usize>) -> Option<usize> {
    let usable = |index: &usize| displays[*index].visible.usable();
    let mut best: Option<(usize, f64)> = None;
    for index in (0..displays.len()).filter(usable) {
        let overlap = frame.overlap(displays[index].bounds);
        if overlap > 0.0 && best.is_none_or(|(_, most)| overlap > most) {
            best = Some((index, overlap));
        }
    }
    best.map(|(index, _)| index)
        .or_else(|| {
            primary
                .filter(|index| *index < displays.len())
                .filter(usable)
        })
        .or_else(|| (0..displays.len()).find(usable))
}

pub fn fit_on_displays(
    frame: Rect,
    displays: &[Display],
    primary: Option<usize>,
) -> Option<(usize, Rect)> {
    if !frame.usable() {
        return None;
    }
    let target = display_for(frame, displays, primary)?;
    let screens = displays.iter().map(|display| display.bounds);
    let keep = holds_most(frame, screens, target);
    Some((target, placed(frame, keep, displays[target].visible)))
}

pub fn shifted_from(source: Rect, shift: [f64; 2], visible: Rect) -> Rect {
    let along = |by: f64, end: f64, last: f64| by.min(last - end).max(0.0);
    let right = along(shift[0], source.x + source.w, visible.x + visible.w);
    let down = along(shift[1], source.y + source.h, visible.y + visible.h);
    Rect {
        x: source.x + right,
        y: source.y + down,
        ..source
    }
}

fn stops(at: f64, start: f64, last: f64) -> Vec<f64> {
    let steps = |from: f64| (0..MOST_STEPS).map(move |n| from + f64::from(n) * STEP);
    let onward = steps(at).take_while(|stop| *stop <= last);
    let wrapped = steps(start).take_while(|stop| *stop + STEP <= at);
    onward.chain(wrapped).collect()
}

pub fn beside(frame: Rect, open: &[Rect], visible: Rect) -> Rect {
    let free = |spot: Rect| !open.iter().any(|other| other.covers_exactly(spot));
    if free(frame) {
        return frame;
    }
    let xs = stops(frame.x, visible.x, visible.x + visible.w - frame.w);
    let ys = stops(frame.y, visible.y, visible.y + visible.h - frame.h);
    (0..xs.len())
        .flat_map(|across| (0..ys.len()).map(move |down| (across + down, down)))
        .map(|(across, down)| Rect {
            x: xs[across % xs.len()],
            y: ys[down],
            ..frame
        })
        .find(|spot| visible.holds(*spot) && free(*spot))
        .unwrap_or(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    fn display(bounds: Rect, menu: f64) -> Display {
        Display {
            bounds,
            visible: rect(bounds.x, bounds.y + menu, bounds.w, bounds.h - menu),
        }
    }

    #[test]
    fn a_window_saved_on_a_monitor_that_is_gone_opens_centred_on_the_primary() {
        let laptop = display(rect(0.0, 0.0, 1512.0, 982.0), 33.0);
        let saved = rect(2000.0, 200.0, 1200.0, 800.0);
        assert_eq!(
            fit_on_displays(saved, &[laptop], Some(0)),
            Some((0, rect(156.0, 108.0, 1200.0, 800.0)))
        );
    }

    #[test]
    fn a_window_mostly_on_the_second_monitor_stays_there_inside_its_visible_area() {
        let left = display(rect(0.0, 0.0, 1512.0, 982.0), 33.0);
        let right = display(rect(1512.0, 0.0, 2560.0, 1440.0), 25.0);
        let saved = rect(1400.0, 900.0, 1200.0, 800.0);
        assert_eq!(
            fit_on_displays(saved, &[left, right], Some(0)),
            Some((1, rect(1512.0, 640.0, 1200.0, 800.0)))
        );
    }

    #[test]
    fn a_window_larger_than_every_monitor_shrinks_to_the_visible_area() {
        let only = display(rect(0.0, 0.0, 800.0, 600.0), 40.0);
        let saved = rect(-50.0, -50.0, 4000.0, 3000.0);
        assert_eq!(
            fit_on_displays(saved, &[only], None),
            Some((0, rect(0.0, 40.0, 800.0, 560.0)))
        );
    }

    #[test]
    fn displays_with_no_usable_area_are_never_chosen() {
        let broken = Display {
            bounds: rect(0.0, 0.0, 800.0, 600.0),
            visible: rect(0.0, 0.0, f64::NAN, 600.0),
        };
        let good = display(rect(800.0, 0.0, 800.0, 600.0), 0.0);
        assert_eq!(
            fit_on_displays(rect(10.0, 10.0, 300.0, 200.0), &[broken, good], Some(0)).map(|f| f.0),
            Some(1)
        );
        assert_eq!(
            fit_on_displays(rect(10.0, 10.0, 300.0, 200.0), &[broken], Some(0)),
            None
        );
        assert_eq!(
            fit_on_displays(rect(f64::NAN, 10.0, 300.0, 200.0), &[good], Some(0)),
            None
        );
        assert_eq!(
            fit_on_displays(rect(0.0, 0.0, 1.0, 1.0), &[], Some(0)),
            None
        );
    }

    #[test]
    fn a_fractional_screen_never_lets_a_centred_window_spill_out() {
        let visible = rect(0.1, 0.1, 0.7, 0.7);
        let gone = rect(50.0, 50.0, 5.0, 5.0);
        let placed = on_screen(gone, &[visible], 0, visible);
        assert!(visible.holds(placed), "{placed:?}");
    }

    #[test]
    fn every_saved_frame_on_every_monitor_layout_lands_inside_a_connected_visible_area() {
        let steps = [-3.0, -1.0, 0.0, 1.0, 2.0, 4.0, 7.0];
        let sizes = [1.0, 2.0, 3.0, 5.0, 9.0];
        let layouts: Vec<Vec<Display>> = vec![
            vec![display(rect(0.0, 0.0, 6.0, 5.0), 1.0)],
            vec![
                display(rect(0.0, 0.0, 6.0, 5.0), 1.0),
                display(rect(6.0, 0.0, 4.0, 7.0), 0.0),
            ],
            vec![
                display(rect(0.0, 0.0, 6.0, 5.0), 0.0),
                display(rect(-5.0, -2.0, 5.0, 3.0), 1.0),
            ],
        ];
        let mut checked = 0usize;
        for layout in &layouts {
            for connected in 1..=layout.len() {
                let displays = &layout[..connected];
                for primary in [None, Some(0), Some(connected)] {
                    for x in steps {
                        for y in steps {
                            for w in sizes {
                                for h in sizes {
                                    let saved = rect(x, y, w, h);
                                    let (index, placed) = fit_on_displays(saved, displays, primary)
                                        .expect("a connected display");
                                    let visible = displays[index].visible;
                                    assert!(visible.holds(placed), "{saved:?} -> {placed:?}");
                                    assert_eq!(placed.w, w.min(visible.w));
                                    assert_eq!(placed.h, h.min(visible.h));
                                    let fully_inside = visible.holds(saved);
                                    if fully_inside {
                                        assert_eq!(placed, saved);
                                    }
                                    checked += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(checked > 10_000);
    }

    const SCREEN: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1920.0,
        h: 1040.0,
    };

    fn moved(frame: Rect, x: f64, y: f64) -> Rect {
        rect(frame.x + x, frame.y + y, frame.w, frame.h)
    }

    #[test]
    fn a_window_exactly_on_another_one_opens_further_down_and_to_the_right() {
        let open = rect(320.0, 110.0, 1280.0, 820.0);
        assert_eq!(beside(open, &[open], SCREEN), moved(open, STEP, STEP));
        for rounded in [moved(open, 1.0, -1.0), rect(319.4, 110.6, 1281.3, 818.7)] {
            assert_eq!(beside(open, &[rounded], SCREEN), moved(open, STEP, STEP));
        }
        for scale in [1.25, 1.5, 1.75, 2.0, 3.0] {
            let pixels = |v: f64| (v * scale).round() / scale;
            let wanted = rect(33.3, 47.7, 1101.1, 703.9);
            let live = rect(
                pixels(wanted.x),
                pixels(wanted.y),
                pixels(wanted.w),
                pixels(wanted.h),
            );
            assert_eq!(beside(wanted, &[live], SCREEN), moved(wanted, STEP, STEP));
        }
    }

    #[test]
    fn a_new_window_keeps_the_size_and_shifts_only_as_far_as_there_is_room() {
        let monitor = rect(1920.0, 31.0, 1920.0, 1049.0);
        let shift = [29.0, 29.0];
        let from = |source: Rect| shifted_from(source, shift, monitor);
        let small = rect(1980.0, 71.0, 560.0, 460.0);
        assert_eq!(from(small), moved(small, 29.0, 29.0));
        assert_eq!(from(monitor), monitor);
        let nearly = rect(1920.0, 31.0, 1920.0, 1040.0);
        assert_eq!(from(nearly), moved(nearly, 0.0, 9.0));
        let tall = rect(2020.0, 31.0, 640.0, 1049.0);
        assert_eq!(from(tall), moved(tall, 29.0, 0.0));
        let behind_the_dock = rect(1920.0, 31.0, 1920.0, 1052.0);
        assert_eq!(from(behind_the_dock), behind_the_dock);
        let hanging_over = rect(3600.0, 900.0, 900.0, 700.0);
        assert_eq!(from(hanging_over), hanging_over);
        let wrapped = shifted_from(small, [-1000.0, 29.0], monitor);
        assert_eq!(wrapped, moved(small, 0.0, 29.0));
    }

    #[test]
    fn a_window_that_only_overlaps_another_one_stays() {
        let wanted = rect(320.0, 110.0, 1280.0, 820.0);
        assert_eq!(beside(wanted, &[], SCREEN), wanted);
        for other in [
            moved(wanted, 3.0, 0.0),
            moved(wanted, 0.0, -3.0),
            rect(320.0, 110.0, 1280.0, 700.0),
            rect(320.0, 110.0, 900.0, 820.0),
            SCREEN,
        ] {
            assert_eq!(beside(wanted, &[other], SCREEN), wanted, "{other:?}");
        }
    }

    #[test]
    fn every_window_opened_at_one_place_gets_a_free_spot_until_the_screen_is_full() {
        let screens = [
            (SCREEN, rect(320.0, 110.0, 1280.0, 820.0)),
            (
                rect(0.0, 0.0, 1440.0, 852.0),
                rect(80.0, 16.0, 1280.0, 820.0),
            ),
            (
                rect(-2560.0, -300.0, 2560.0, 1400.0),
                rect(-1900.0, 0.0, 1200.0, 800.0),
            ),
            (
                rect(0.0, 0.0, 1300.0, 820.0),
                rect(10.0, 0.0, 1280.0, 820.0),
            ),
        ];
        for (screen, wanted) in screens {
            let mut open = vec![wanted];
            loop {
                let spot = beside(wanted, &open, screen);
                if spot == wanted {
                    break;
                }
                assert!(screen.holds(spot), "{spot:?} leaves {screen:?}");
                assert_eq!((spot.w, spot.h), (wanted.w, wanted.h));
                for other in &open {
                    let apart = (spot.x - other.x).abs().max((spot.y - other.y).abs());
                    assert!(apart >= STEP, "{spot:?} lies on {other:?}");
                }
                open.push(spot);
            }
            let across = stops(wanted.x, screen.x, screen.x + screen.w - wanted.w);
            let down = stops(wanted.y, screen.y, screen.y + screen.h - wanted.h);
            assert_eq!(open.len(), across.len() * down.len(), "{screen:?}");
        }
    }

    #[test]
    fn six_windows_fill_three_places_across_and_two_down_and_a_seventh_stays() {
        let screen = rect(0.0, 0.0, 1340.0, 850.0);
        let wanted = rect(0.0, 0.0, 1280.0, 820.0);
        let mut open: Vec<Rect> = Vec::new();
        for _ in 0..6 {
            open.push(beside(wanted, &open, screen));
        }
        let places: Vec<_> = open.iter().map(|spot| (spot.x, spot.y)).collect();
        assert_eq!(
            places,
            [
                (0.0, 0.0),
                (28.0, 28.0),
                (28.0, 0.0),
                (56.0, 28.0),
                (56.0, 0.0),
                (0.0, 28.0)
            ]
        );
        assert_eq!(beside(wanted, &open, screen), wanted);
        open.remove(4);
        assert_eq!(beside(wanted, &open, screen), moved(wanted, 56.0, 0.0));
    }

    #[test]
    fn a_window_at_the_edge_wraps_around_and_one_without_room_stays() {
        let corner = rect(640.0, 220.0, 1280.0, 820.0);
        assert_eq!(
            beside(corner, &[corner], SCREEN),
            rect(0.0, 0.0, 1280.0, 820.0)
        );
        assert_eq!(beside(SCREEN, &[SCREEN], SCREEN), SCREEN);
        let larger = rect(-10.0, -10.0, 3000.0, 2000.0);
        assert_eq!(beside(larger, &[larger], SCREEN), larger);
    }

    #[test]
    fn a_window_hanging_over_the_edge_steps_back_inside_the_screen() {
        for hanging in [
            rect(-400.0, 100.0, 1000.0, 700.0),
            rect(1500.0, 100.0, 1000.0, 700.0),
            rect(300.0, 900.0, 1000.0, 700.0),
        ] {
            assert_eq!(beside(hanging, &[], SCREEN), hanging);
            let spot = beside(hanging, &[hanging], SCREEN);
            assert!(SCREEN.holds(spot), "{hanging:?} -> {spot:?}");
        }
    }

    #[test]
    fn closing_and_reopening_a_window_never_makes_it_creep() {
        let other = rect(320.0, 110.0, 1280.0, 820.0);
        let first = beside(other, &[other], SCREEN);
        let mut place = first;
        for round in 0..10 {
            let open = if round % 2 == 0 { vec![other] } else { vec![] };
            place = beside(place, &open, SCREEN);
            assert_eq!(place, first, "round {round}");
        }
    }
}
