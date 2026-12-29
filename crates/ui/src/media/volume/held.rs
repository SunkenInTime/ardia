#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Held {
    x: f32,
    pointer: f64,
    asked: Option<f64>,
}

impl Held {
    pub(super) fn at(x: f32, pointer: f64) -> Self {
        Self {
            x,
            pointer,
            asked: None,
        }
    }

    pub(super) fn level(self) -> f64 {
        self.asked.unwrap_or(self.pointer)
    }

    pub(super) fn moved(&mut self, x: f32, level_at: impl Fn(f32) -> f64) -> Option<f64> {
        let pointer = level_at(x);
        let from = match self.asked {
            Some(_) => level_at(self.x),
            None => self.pointer,
        };
        self.x = x;
        if from == pointer {
            return None;
        }
        *self = Self::at(x, pointer);
        Some(pointer)
    }

    pub(super) fn asked(&mut self, level: f64) {
        self.asked = Some(level);
    }

    pub(super) fn keyed(&mut self) {
        self.asked = None;
    }

    pub(super) fn released(
        mut self,
        x: Option<f32>,
        level_at: impl Fn(f32) -> f64,
        silent: bool,
    ) -> Option<f64> {
        let moved = x.is_some_and(|x| self.moved(x, level_at).is_some());
        let stands = silent || self.asked.is_none();
        (moved || (stands && self.level() <= 0.0)).then_some(self.level())
    }
}

#[cfg(test)]
mod tests {
    use super::Held;

    const LEVELS: [f64; 3] = [0.0, 0.3, 0.7];
    const TRACKS: [[f64; 3]; 2] = [LEVELS, [0.3, 0.7, 1.0]];
    const DEPTH: usize = 5;

    #[derive(Clone, Copy, Debug)]
    enum Event {
        Point(usize),
        Ask(f64),
        Key(f64),
        Resize,
        Unmute,
    }

    #[derive(Clone, Copy, Debug)]
    struct Drag {
        held: Held,
        track: usize,
        x: usize,
        seen: f64,
        request: Option<f64>,
        muted: bool,
    }

    impl Drag {
        fn level_at(&self) -> impl Fn(f32) -> f64 + use<> {
            let track = TRACKS[self.track];
            move |x| track[x as usize]
        }

        fn takes_over(&self, x: usize) -> bool {
            let track = TRACKS[self.track];
            match self.request {
                Some(_) => track[x] != track[self.x],
                None => track[x] != self.seen,
            }
        }

        fn after(mut self, event: Event) -> Self {
            match event {
                Event::Point(x) => {
                    let level = TRACKS[self.track][x];
                    let takes_over = self.takes_over(x);
                    let sent = self.held.moved(x as f32, self.level_at());
                    assert_eq!(sent, takes_over.then_some(level), "{self:?} {event:?}");
                    self.x = x;
                    if takes_over {
                        (self.seen, self.request) = (level, None);
                        self.muted = level <= 0.0;
                    }
                }
                Event::Ask(level) => {
                    self.held.asked(level);
                    self.request = Some(level);
                    self.muted = level <= 0.0;
                }
                Event::Key(level) => {
                    self.held.keyed();
                    self.request = None;
                    self.muted = level <= 0.0;
                }
                Event::Resize => self.track = 1 - self.track,
                Event::Unmute => self.muted = false,
            }
            self
        }

        fn check(&self) {
            let shown = self.request.unwrap_or(self.seen);
            assert_eq!(self.held.level(), shown, "the slider shows {self:?}");
            let settles = (shown <= 0.0 && (self.muted || self.request.is_none())).then_some(shown);
            for (x, level) in TRACKS[self.track].into_iter().enumerate() {
                let sent = self
                    .held
                    .released(Some(x as f32), self.level_at(), self.muted);
                if self.takes_over(x) {
                    assert_eq!(sent, Some(level), "the pointer moved to {x}: {self:?}");
                } else {
                    assert_eq!(sent, settles, "only silence settles: {self:?}");
                }
                if self.request.is_some() && x == self.x {
                    let muted = sent.map_or(self.muted, |level| level <= 0.0);
                    assert_eq!(muted, self.muted, "a request is kept: {self:?}");
                }
            }
            assert_eq!(
                self.held.released(None, self.level_at(), self.muted),
                settles,
                "a lost release moves nothing: {self:?}"
            );
        }
    }

    fn explore(drag: Drag, depth: usize, seen: &mut usize) {
        *seen += 1;
        drag.check();
        if depth == 0 {
            return;
        }
        let points = (0..LEVELS.len()).map(Event::Point);
        let rest = [
            Event::Key(0.0),
            Event::Key(0.7),
            Event::Resize,
            Event::Unmute,
        ];
        for event in points.chain(LEVELS.map(Event::Ask)).chain(rest) {
            explore(drag.after(event), depth - 1, seen);
        }
    }

    #[test]
    fn every_order_of_moves_requests_keys_and_resizes_ends_on_the_last_change() {
        let mut seen = 0;
        for (x, level) in LEVELS.into_iter().enumerate() {
            let drag = Drag {
                held: Held::at(x as f32, level),
                track: 0,
                x,
                seen: level,
                request: None,
                muted: level <= 0.0,
            };
            explore(drag, DEPTH, &mut seen);
        }
        assert_eq!(seen, 3 * (10_usize.pow(DEPTH as u32 + 1) - 1) / 9);
    }
}
