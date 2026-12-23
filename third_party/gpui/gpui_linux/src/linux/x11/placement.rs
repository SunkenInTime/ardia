use gpui::{Bounds, Pixels};

type Frame = Bounds<Pixels>;

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(super) enum Mode {
    Normal,
    Constrained,
    Fullscreen,
}

impl Mode {
    pub(super) fn from_flags(fullscreen: bool, maximized: bool, tiled: bool) -> Self {
        if fullscreen {
            Self::Fullscreen
        } else if maximized || tiled {
            Self::Constrained
        } else {
            Self::Normal
        }
    }
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq, Hash))]
enum Phase {
    Normal,
    Entering(Frame),
    Managed(Frame),
    Switching(Frame),
    Unsettled,
    Restoring(Frame),
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq, Hash))]
pub(super) struct Placement {
    normal: Frame,
    phase: Phase,
}

impl Placement {
    pub(super) fn new(normal: Frame) -> Self {
        Self {
            normal,
            phase: Phase::Normal,
        }
    }

    pub(super) fn mode_change(&mut self, live: Frame, before: Mode, after: Mode) {
        if before == after {
            return;
        }
        self.phase = match (before, after, self.phase) {
            (Mode::Normal, _, Phase::Restoring(_)) => Phase::Switching(live),
            (Mode::Normal, _, _) => Phase::Entering(live),
            (
                _,
                Mode::Normal,
                Phase::Entering(frame) | Phase::Managed(frame) | Phase::Switching(frame),
            ) if frame == live => Phase::Restoring(live),
            (_, Mode::Normal, Phase::Unsettled) => {
                self.normal = live;
                Phase::Restoring(live)
            }
            (_, Mode::Normal, _) => {
                self.normal = live;
                Phase::Normal
            }
            (Mode::Fullscreen, Mode::Constrained, Phase::Managed(frame)) => Phase::Switching(frame),
            _ => Phase::Switching(live),
        }
    }

    pub(super) fn before_request(&mut self, live: Frame) {
        if matches!(self.phase, Phase::Normal) {
            self.normal = live;
        }
    }

    pub(super) fn configure(&mut self, live: Frame) {
        match self.phase {
            Phase::Entering(previous) if previous != live => {
                self.phase = if previous == self.normal {
                    Phase::Managed(live)
                } else {
                    Phase::Unsettled
                };
                self.normal = previous;
            }
            Phase::Switching(previous) if previous != live => self.phase = Phase::Managed(live),
            Phase::Restoring(previous) if previous != live => *self = Self::new(live),
            _ => {}
        }
    }

    pub(super) fn confirm(&mut self, live: Frame, managed: bool) {
        if managed {
            self.phase = Phase::Managed(live);
        } else {
            *self = Self::new(live);
        }
    }

    pub(super) fn pointer_moved(&mut self, live: Frame) {
        if matches!(self.phase, Phase::Normal) && self.normal.size == live.size {
            self.normal.origin = live.origin;
        }
    }

    pub(super) fn report(&self, live: Frame, managed_or_hidden: bool) -> Frame {
        if managed_or_hidden || matches!(self.phase, Phase::Restoring(_)) {
            self.normal
        } else {
            live
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};
    use std::fmt::Arguments;

    fn frame(n: u8) -> Frame {
        let n = f32::from(n);
        Frame::new(
            point(px(10. * n), px(20.)),
            size(px(800. + n * 120.), px(600.)),
        )
    }

    #[test]
    fn a_state_first_exit_after_switching_modes_keeps_the_normal_frame_until_confirmation() {
        for (first, second) in [
            (Mode::Constrained, Mode::Fullscreen),
            (Mode::Fullscreen, Mode::Constrained),
        ] {
            let mut placement = Placement::new(frame(0));
            placement.mode_change(frame(0), Mode::Normal, first);
            placement.configure(frame(1));
            placement.mode_change(frame(1), first, second);
            placement.configure(frame(2));
            placement.mode_change(frame(2), second, Mode::Normal);
            assert_eq!(placement.report(frame(2), false), frame(0));
            placement.confirm(frame(2), false);
            assert_eq!(placement.report(frame(2), false), frame(2));
        }
    }

    #[test]
    fn a_restore_before_fullscreen_and_maximize_clear_survives_immediate_maximize() {
        let (normal, fullscreen, restored) = (frame(0), frame(2), frame(1));
        let mut placement = Placement::new(normal);
        placement.mode_change(normal, Mode::Normal, Mode::Fullscreen);
        placement.configure(fullscreen);
        placement.configure(restored);
        placement.mode_change(restored, Mode::Fullscreen, Mode::Constrained);
        placement.mode_change(restored, Mode::Constrained, Mode::Normal);
        assert_eq!(placement.report(restored, false), restored);
        let maximized = frame(3);
        placement.configure(maximized);
        placement.mode_change(maximized, Mode::Normal, Mode::Constrained);
        assert_eq!(placement.report(maximized, true), restored);
    }

    #[test]
    fn confirming_a_late_restore_after_both_clears_replaces_the_provisional_frame() {
        let (normal, maximized, fullscreen) = (frame(0), frame(1), frame(2));
        let mut placement = Placement::new(normal);
        placement.mode_change(normal, Mode::Normal, Mode::Fullscreen);
        placement.configure(fullscreen);
        placement.configure(maximized);
        placement.mode_change(maximized, Mode::Fullscreen, Mode::Constrained);
        placement.mode_change(maximized, Mode::Constrained, Mode::Normal);
        assert_eq!(placement.report(maximized, false), maximized);
        placement.configure(normal);
        assert_eq!(placement.report(normal, false), normal);
        placement.confirm(normal, false);
        placement.configure(maximized);
        placement.mode_change(maximized, Mode::Normal, Mode::Constrained);
        assert_eq!(placement.report(maximized, true), normal);
    }

    #[test]
    fn clearing_a_mode_before_its_next_resize_keeps_the_normal_frame() {
        let (normal, maximized) = (frame(0), frame(1));
        let mut placement = Placement::new(normal);
        placement.configure(maximized);
        placement.mode_change(maximized, Mode::Normal, Mode::Constrained);
        placement.mode_change(maximized, Mode::Constrained, Mode::Normal);
        assert_eq!(placement.report(maximized, false), normal);
        placement.mode_change(maximized, Mode::Normal, Mode::Fullscreen);
        let mut fullscreen = placement;
        fullscreen.configure(frame(2));
        assert_eq!(fullscreen.report(frame(2), true), normal);
        placement.mode_change(maximized, Mode::Fullscreen, Mode::Normal);
        assert_eq!(placement.report(maximized, false), normal);
    }

    #[test]
    fn fullscreen_geometry_before_the_switch_is_not_a_restore() {
        let (normal, maximized, fullscreen) = (frame(0), frame(1), frame(2));
        let mut placement = Placement::new(normal);
        placement.mode_change(normal, Mode::Normal, Mode::Constrained);
        placement.configure(maximized);
        placement.configure(fullscreen);
        placement.mode_change(fullscreen, Mode::Constrained, Mode::Fullscreen);
        placement.mode_change(fullscreen, Mode::Fullscreen, Mode::Normal);
        assert_eq!(placement.report(fullscreen, false), normal);
    }

    #[test]
    fn restoring_before_the_first_save_reports_the_latest_geometry_provisionally() {
        let (normal, maximized, restored) = (frame(0), frame(1), frame(2));
        let mut placement = Placement::new(normal);
        placement.configure(maximized);
        placement.mode_change(maximized, Mode::Normal, Mode::Constrained);
        placement.configure(restored);
        placement.mode_change(restored, Mode::Constrained, Mode::Normal);
        assert_eq!(placement.report(restored, false), restored);
        placement.configure(normal);
        placement.configure(maximized);
        placement.mode_change(maximized, Mode::Normal, Mode::Constrained);
        assert_eq!(placement.report(maximized, true), normal);
    }

    fn check_restore_cycle(placement: Placement, live: Frame, step: Arguments<'_>) {
        for restored in [frame(0), frame(1), frame(2)] {
            if restored == live {
                continue;
            }
            let mut normal = placement;
            normal.configure(restored);
            assert_eq!(
                normal.report(restored, false),
                restored,
                "{step}, exit={placement:?}"
            );
            for mode in [Mode::Constrained, Mode::Fullscreen] {
                let mut cycle = normal;
                cycle.mode_change(restored, Mode::Normal, mode);
                cycle.configure(live);
                assert_eq!(
                    cycle.report(live, true),
                    restored,
                    "{step}, exit={placement:?}, reenter={mode:?}"
                );
            }
        }
    }

    fn check_confirmed_exit(
        mut placement: Placement,
        live: Frame,
        mode: Mode,
        step: Arguments<'_>,
    ) {
        let normal = placement.report(live, true);
        placement.confirm(live, true);
        let mut state_first = placement;
        state_first.mode_change(live, mode, Mode::Normal);
        assert_eq!(
            state_first.report(live, false),
            normal,
            "{step}, state first"
        );
        for restored in [frame(0), frame(1), frame(2)] {
            if restored == live {
                continue;
            }
            let mut geometry_first = placement;
            geometry_first.configure(restored);
            geometry_first.mode_change(restored, mode, Mode::Normal);
            assert_eq!(
                geometry_first.report(restored, false),
                restored,
                "{step}, geometry first"
            );
            geometry_first.configure(live);
            geometry_first.mode_change(live, Mode::Normal, mode);
            assert_eq!(
                geometry_first.report(live, true),
                restored,
                "{step}, geometry first re-entry"
            );
        }
    }

    #[test]
    fn check_placement_invariants_across_reachable_event_sequences() {
        fn mode(flags: u8) -> Mode {
            Mode::from_flags(flags & 4 != 0, flags & 2 != 0, flags & 1 != 0)
        }
        let mut seen = std::collections::HashSet::new();
        let mut todo = vec![(Placement::new(frame(0)), frame(0), 0u8, false)];
        while let Some((p, live, flags, hidden)) = todo.pop() {
            if !seen.insert((p, live, flags, hidden)) {
                continue;
            }
            let managed = flags != 0;
            for action in 0..10 {
                let (mut next, mut bounds, mut inputs, mut invisible) = (p, live, flags, hidden);
                let step = format_args!(
                    "{p:?}, live={live:?}, flags={flags:03b}, hidden={hidden}, action={action}"
                );
                match action {
                    0..=2 => {
                        bounds = frame(action);
                        next.configure(bounds);
                        if managed {
                            assert!(
                                next.normal == p.normal
                                    || matches!(p.phase, Phase::Entering(before) if next.normal == before),
                                "{step}"
                            );
                        } else if matches!(p.phase, Phase::Restoring(start) if start == bounds) {
                            assert_eq!(next.report(bounds, false), p.normal, "{step}");
                        } else {
                            assert_eq!(next.report(bounds, false), bounds, "{step}");
                        }
                    }
                    3..=5 => {
                        inputs ^= 1 << (action - 3);
                        next.mode_change(live, mode(flags), mode(inputs));
                        if inputs != 0 {
                            assert_eq!(next.normal, p.normal, "{step}");
                        } else {
                            let reported = next.report(live, hidden);
                            assert!(
                                reported == live || reported == p.normal,
                                "{step}, reported={reported:?}"
                            );
                            if !hidden {
                                check_confirmed_exit(p, live, mode(flags), step);
                                check_restore_cycle(next, live, step);
                                let mut confirmed = next;
                                confirmed.confirm(live, false);
                                check_restore_cycle(confirmed, live, step);
                            }
                        }
                    }
                    6 => {
                        bounds.origin.x = if live.origin.x == px(20.) {
                            px(0.)
                        } else {
                            live.origin.x + px(10.)
                        };
                        if !managed && !hidden {
                            next.pointer_moved(bounds);
                        }
                        assert_eq!(next.normal.size, p.normal.size, "{step}");
                    }
                    7 if !hidden => {
                        next.confirm(live, managed);
                        assert_eq!(next.normal, if managed { p.normal } else { live }, "{step}");
                    }
                    8 => invisible = !hidden,
                    9 if !hidden => {
                        let expected = p.report(live, managed);
                        next.before_request(live);
                        assert_eq!(next.normal, expected, "{step}");
                    }
                    _ => continue,
                }
                if inputs != 0 || invisible {
                    assert_eq!(next.report(bounds, true), next.normal, "{step}");
                }
                todo.push((next, bounds, inputs, invisible));
            }
        }
    }
}
