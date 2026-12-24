use collections::HashMap;
use gpui::{Pixels, PlatformInput, Point, TouchEvent, TouchId, TouchPhase};

#[derive(Clone)]
pub(crate) struct HeldTouch<S, W> {
    touch: TouchId,
    position: Point<Pixels>,
    pub(crate) surface: S,
    pub(crate) window: W,
}

impl<S, W> HeldTouch<S, W> {
    pub(crate) fn input(&self, phase: TouchPhase) -> PlatformInput {
        PlatformInput::Touch(TouchEvent {
            id: self.touch,
            phase,
            position: self.position,
            ..Default::default()
        })
    }
}

pub(crate) struct Touches<S, W> {
    held: HashMap<i32, HeldTouch<S, W>>,
    begun: u64,
}

pub(crate) struct Landed<S, W> {
    pub(crate) lost: Option<HeldTouch<S, W>>,
    pub(crate) begun: Option<HeldTouch<S, W>>,
}

impl<S: Clone, W: Clone> Touches<S, W> {
    pub(crate) fn new() -> Self {
        Self {
            held: HashMap::default(),
            begun: 0,
        }
    }

    pub(crate) fn down(
        &mut self,
        slot: i32,
        target: Option<(S, W, Point<Pixels>)>,
    ) -> Landed<S, W> {
        let lost = self.held.remove(&slot);
        let begun = target.map(|(surface, window, position)| {
            self.begun += 1;
            HeldTouch {
                touch: TouchId(self.begun),
                position,
                surface,
                window,
            }
        });
        if let Some(touch) = &begun {
            self.held.insert(slot, touch.clone());
        }
        Landed { lost, begun }
    }

    pub(crate) fn surface(&self, slot: i32) -> Option<S> {
        self.held.get(&slot).map(|touch| touch.surface.clone())
    }

    pub(crate) fn moved(&mut self, slot: i32, position: Point<Pixels>) -> Option<HeldTouch<S, W>> {
        let touch = self.held.get_mut(&slot)?;
        touch.position = position;
        Some(touch.clone())
    }

    pub(crate) fn up(&mut self, slot: i32) -> Option<HeldTouch<S, W>> {
        self.held.remove(&slot)
    }

    pub(crate) fn take_all(&mut self) -> Vec<HeldTouch<S, W>> {
        self.held.drain().map(|(_, touch)| touch).collect()
    }

    pub(crate) fn forget_window(&mut self, closed: impl Fn(&W) -> bool) {
        self.held.retain(|_, touch| !closed(&touch.window));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use gpui::{point, px};

    use super::*;

    #[derive(Clone, Copy, Debug)]
    enum Step {
        DownOnGpui(i32),
        DownOnPage(i32),
        Move(i32),
        Up(i32),
        Cancel,
        CloseWindow,
    }

    fn event(touch: &HeldTouch<u32, i32>, phase: TouchPhase) -> TouchEvent {
        match touch.input(phase) {
            PlatformInput::Touch(event) => event,
            other => panic!("a touch became {other:?}"),
        }
    }

    #[test]
    fn every_order_of_touches_gives_each_one_id_and_at_most_one_end() {
        let steps = [
            Step::DownOnGpui(0),
            Step::DownOnGpui(1),
            Step::DownOnPage(0),
            Step::Move(0),
            Step::Move(1),
            Step::Up(0),
            Step::Up(1),
            Step::Cancel,
            Step::CloseWindow,
        ];
        const DEPTH: u32 = 5;
        for code in 0..steps.len().pow(DEPTH) {
            let mut rest = code;
            let mut touches = Touches::new();
            let mut live: HashMap<i32, (TouchId, Point<Pixels>)> = HashMap::new();
            let mut used = HashSet::new();
            let mut trail = Vec::new();
            for turn in 0..DEPTH {
                let step = steps[rest % steps.len()];
                rest /= steps.len();
                trail.push(step);
                let at = point(px(turn as f32), px(turn as f32));
                match step {
                    Step::DownOnGpui(slot) | Step::DownOnPage(slot) => {
                        let target = matches!(step, Step::DownOnGpui(_)).then_some((7, slot, at));
                        let on_gpui = target.is_some();
                        let landed = touches.down(slot, target);
                        let lost = landed
                            .lost
                            .map(|touch| event(&touch, TouchPhase::Cancelled).id);
                        assert_eq!(lost, live.remove(&slot).map(|(id, _)| id), "{trail:?}");
                        assert_eq!(landed.begun.is_some(), on_gpui, "{trail:?}");
                        if let Some(touch) = landed.begun {
                            let started = event(&touch, TouchPhase::Started);
                            assert!(used.insert(started.id), "reused an id: {trail:?}");
                            assert_eq!(started.position, at);
                            live.insert(slot, (started.id, at));
                        }
                    }
                    Step::Move(slot) => {
                        assert_eq!(touches.surface(slot).is_some(), live.contains_key(&slot));
                        let moved = touches.moved(slot, at).map(|touch| {
                            let moved = event(&touch, TouchPhase::Moved);
                            (moved.id, moved.position)
                        });
                        if let Some(held) = live.get_mut(&slot) {
                            held.1 = at;
                        }
                        assert_eq!(moved, live.get(&slot).copied(), "{trail:?}");
                    }
                    Step::Up(slot) => {
                        let ended = touches.up(slot).map(|touch| {
                            let ended = event(&touch, TouchPhase::Ended);
                            (ended.id, ended.position)
                        });
                        assert_eq!(ended, live.remove(&slot), "{trail:?}");
                    }
                    Step::Cancel => {
                        let cancelled: HashSet<_> = touches
                            .take_all()
                            .iter()
                            .map(|touch| event(touch, TouchPhase::Cancelled).id)
                            .collect();
                        let held: HashSet<_> = live.drain().map(|(_, (id, _))| id).collect();
                        assert_eq!(cancelled, held, "{trail:?}");
                    }
                    Step::CloseWindow => {
                        touches.forget_window(|window| *window == 0);
                        live.remove(&0);
                    }
                }
            }
        }
    }
}
