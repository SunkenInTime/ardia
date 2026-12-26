use std::time::{Duration, Instant};

pub const SETTLE: Duration = Duration::from_secs(2);
pub const LANDING_DEBOUNCE: Duration = Duration::from_secs(1);
pub const TURN_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowSight {
    #[default]
    Shown,
    Hidden,
    Unsure,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sighting {
    pub sight: WindowSight,
    pub space_switches: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Glance {
    pub sight: WindowSight,
    pub space_switches: u64,
    pub full: bool,
    pub focused: bool,
    pub for_page: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    Leave,
    Enter,
    Done,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Quiet,
    Settling(Instant),
    Leaving {
        since: Instant,
        back: bool,
    },
    Landing(Instant),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Home<Display> {
    display: Display,
    space_switches: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LostScreen<Display> {
    home: Option<Home<Display>>,
    lost: Option<Display>,
    phase: Phase,
}

impl<Display> Default for LostScreen<Display> {
    fn default() -> Self {
        Self {
            home: None,
            lost: None,
            phase: Phase::Quiet,
        }
    }
}

impl<Display: Copy + PartialEq> LostScreen<Display> {
    pub fn busy(&self) -> bool {
        self.phase != Phase::Quiet
    }

    pub fn settled(&self, display: Option<Display>, space_switches: u64) -> bool {
        self.busy()
            || self.home.is_some_and(|home| {
                display == Some(home.display) && space_switches == home.space_switches
            })
    }

    pub fn note(
        &mut self,
        display: Option<Display>,
        glance: Glance,
        connected: impl Fn(Display) -> bool,
    ) {
        if self.busy() {
            return;
        }
        if !glance.full {
            self.home = None;
            return;
        }
        if glance.sight != WindowSight::Shown {
            return;
        }
        if let Some(display) = display.filter(|display| connected(*display)) {
            self.home = Some(Home {
                display,
                space_switches: glance.space_switches,
            });
        }
    }

    pub fn removed(&mut self, display: Display, space_switches: u64, now: Instant) -> bool {
        let Some(home) = self.home.take_if(|home| home.display == display) else {
            return false;
        };
        if self.busy() || home.space_switches != space_switches {
            return false;
        }
        self.lost = Some(display);
        self.phase = Phase::Settling(now);
        true
    }

    pub fn added(&mut self, display: Display) {
        if self.lost == Some(display) {
            self.finish();
        }
    }

    fn finish(&mut self) -> Step {
        self.phase = Phase::Quiet;
        self.lost = None;
        Step::Done
    }

    pub fn step(&mut self, glance: Glance, now: Instant) -> Step {
        let waited = |since: Instant| now.saturating_duration_since(since);
        if glance.sight == WindowSight::Unsure {
            match &mut self.phase {
                Phase::Quiet => return Step::Done,
                Phase::Settling(since) | Phase::Landing(since) | Phase::Leaving { since, .. } => {
                    *since = now;
                }
            }
            return Step::Wait;
        }
        match self.phase {
            Phase::Quiet => Step::Done,
            Phase::Settling(_) if !glance.full || glance.sight == WindowSight::Shown => {
                self.finish()
            }
            Phase::Settling(since) if waited(since) < SETTLE => Step::Wait,
            Phase::Settling(_) => {
                self.phase = Phase::Leaving {
                    since: now,
                    back: glance.focused && !glance.for_page,
                };
                Step::Leave
            }
            Phase::Leaving { back, .. } if !glance.full => {
                if !back {
                    return self.finish();
                }
                self.phase = Phase::Landing(now);
                Step::Wait
            }
            Phase::Leaving { since, .. } if waited(since) < TURN_TIMEOUT => Step::Wait,
            Phase::Leaving { .. } => self.finish(),
            Phase::Landing(_) if glance.full => self.finish(),
            Phase::Landing(since) if waited(since) < LANDING_DEBOUNCE => Step::Wait,
            Phase::Landing(_) if glance.focused && glance.sight == WindowSight::Shown => {
                self.finish();
                Step::Enter
            }
            Phase::Landing(since) if waited(since) < TURN_TIMEOUT => Step::Wait,
            Phase::Landing(_) => self.finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESK: u8 = 2;
    const LAPTOP: u8 = 1;

    fn glance(sight: WindowSight, full: bool, focused: bool) -> Glance {
        Glance {
            sight,
            space_switches: 0,
            full,
            focused,
            for_page: false,
        }
    }

    fn full_screen_on(display: u8, sight: WindowSight) -> LostScreen<u8> {
        let mut screen = LostScreen::default();
        screen.note(Some(display), glance(sight, true, true), |_| true);
        screen
    }

    #[test]
    fn a_window_the_person_switched_away_from_is_left_alone() {
        let mut screen = full_screen_on(DESK, WindowSight::Shown);
        screen.note(
            Some(DESK),
            Glance {
                space_switches: 1,
                ..glance(WindowSight::Hidden, true, true)
            },
            |_| true,
        );
        assert!(!screen.removed(DESK, 1, Instant::now()));
        assert!(!screen.busy());
    }

    #[test]
    fn macos_hides_and_renames_the_window_before_it_reports_the_lost_screen() {
        for both_listed in [true, false] {
            let mut screen = full_screen_on(DESK, WindowSight::Shown);
            for display in [Some(DESK), Some(LAPTOP), None] {
                screen.note(display, glance(WindowSight::Hidden, true, true), |id| {
                    both_listed || id == LAPTOP
                });
            }
            assert!(screen.removed(DESK, 0, Instant::now()));
        }
    }

    #[test]
    fn a_sleeping_or_quitting_app_never_moves_its_window() {
        let began = Instant::now();
        let mut screen = full_screen_on(DESK, WindowSight::Shown);
        screen.removed(DESK, 0, began);
        for seconds in 0..600 {
            let now = began + Duration::from_secs(seconds);
            assert_eq!(
                screen.step(glance(WindowSight::Unsure, true, true), now),
                Step::Wait
            );
        }
        let awake = began + Duration::from_secs(600);
        assert_eq!(
            screen.step(glance(WindowSight::Hidden, true, true), awake),
            Step::Wait
        );
        assert_eq!(
            screen.step(glance(WindowSight::Hidden, true, true), awake + SETTLE),
            Step::Leave
        );
    }

    #[test]
    fn a_note_while_settled_never_changes_anything() {
        const SIGHTS: [WindowSight; 3] =
            [WindowSight::Shown, WindowSight::Hidden, WindowSight::Unsure];
        type Act = Box<dyn Fn(&mut LostScreen<u8>, Instant)>;
        let mut acts: Vec<Act> = Vec::new();
        let mut looks = Vec::new();
        for display in [None, Some(DESK), Some(LAPTOP)] {
            for space_switches in [0, 1] {
                for sight in SIGHTS {
                    for listed in [false, true] {
                        let look = Glance {
                            space_switches,
                            ..glance(sight, true, true)
                        };
                        looks.push((display, look, listed));
                        acts.push(Box::new(move |screen, _| {
                            screen.note(display, look, |_| listed)
                        }));
                    }
                }
                if let Some(display) = display {
                    acts.push(Box::new(move |screen, now| {
                        screen.removed(display, space_switches, now);
                    }));
                }
            }
            if let Some(display) = display {
                acts.push(Box::new(move |screen, _| screen.added(display)));
            }
        }
        for sight in SIGHTS {
            for full in [false, true] {
                acts.push(Box::new(move |screen, now| {
                    screen.step(glance(sight, full, true), now);
                }));
            }
        }
        acts.push(Box::new(|screen, _| {
            screen.note(Some(DESK), glance(WindowSight::Shown, false, true), |_| {
                true
            })
        }));
        const LONG: u32 = 3;
        let began = Instant::now();
        let (mut settled, mut open) = (0, 0);
        for run in 0..acts.len().pow(LONG) {
            let (mut screen, mut now, mut rest) = (LostScreen::default(), began, run);
            for _ in 0..LONG {
                now += Duration::from_millis(2_500);
                acts[rest % acts.len()](&mut screen, now);
                rest /= acts.len();
            }
            for (display, look, listed) in &looks {
                if !screen.settled(*display, look.space_switches) {
                    open += 1;
                    continue;
                }
                settled += 1;
                let mut noted = screen.clone();
                noted.note(*display, *look, |_| *listed);
                assert_eq!(noted, screen, "run {run}, {display:?}, {look:?}");
            }
        }
        assert!(settled > 0 && open > 0);
    }

    #[derive(Clone, Copy, Debug)]
    enum Turn {
        Look(WindowSight, bool, bool),
        Back(u8),
    }

    #[test]
    fn every_short_run_after_a_lost_screen_leaves_once_and_ends() {
        let mut turns = vec![Turn::Back(DESK), Turn::Back(LAPTOP)];
        for sight in [WindowSight::Shown, WindowSight::Hidden, WindowSight::Unsure] {
            for full in [false, true] {
                for focused in [false, true] {
                    turns.push(Turn::Look(sight, full, focused));
                }
            }
        }
        const LONG: u32 = 5;
        let began = Instant::now();
        let pace = Duration::from_millis(2_500);
        for run in 0..turns.len().pow(LONG) {
            let mut screen = full_screen_on(DESK, WindowSight::Shown);
            assert!(screen.removed(DESK, 0, began));
            let (mut now, mut rest) = (began, run);
            let (mut left, mut entered, mut returned) = (0, 0, false);
            for _ in 0..LONG {
                now += pace;
                let turn = turns[rest % turns.len()];
                rest /= turns.len();
                match turn {
                    Turn::Back(display) => {
                        screen.added(display);
                        returned |= display == DESK;
                    }
                    Turn::Look(sight, full, focused) => {
                        let step = screen.step(glance(sight, full, focused), now);
                        if matches!(step, Step::Leave | Step::Enter) {
                            assert!(!returned && sight != WindowSight::Unsure, "run {run}");
                        }
                        if step == Step::Leave {
                            assert!(full && sight == WindowSight::Hidden, "run {run}");
                            left += 1;
                        }
                        if step == Step::Enter {
                            let seen = sight == WindowSight::Shown;
                            assert!(left == 1 && !full && focused && seen, "run {run}");
                            entered += 1;
                        }
                    }
                }
            }
            assert!(left <= 1 && entered <= left, "run {run}");
            for _ in 0..12 {
                now += pace;
                screen.step(glance(WindowSight::Hidden, true, false), now);
            }
            assert!(!screen.busy(), "run {run} never ends");
        }
    }
}
