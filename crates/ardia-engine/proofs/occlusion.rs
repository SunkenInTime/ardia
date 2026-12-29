const CAPTURES: usize = 3;
const STEPS: usize = 8;

const CAPTURE: u8 = 0;
const CLEAR: u8 = 1;
const RETURN: u8 = 2;
const DESTROY: u8 = 3;
const FAIL: u8 = 4;
const DETACHED: u8 = 5;
const SUCCEED: u8 = 6;
const ACTIONS: u8 = 7;

#[derive(Clone, Copy, Default)]
struct Frame {
    requested: usize,
    settled: usize,
    destroyed: bool,
    layer: Option<usize>,
    references: [u8; CAPTURES],
}

impl Frame {
    fn remove_layer(&mut self) {
        if let Some(image) = self.layer.take() {
            self.references[image] -= 1;
        }
    }

    fn capture(&mut self) -> usize {
        let image = self.requested;
        self.requested += 1;
        self.references[image] += 1;
        image
    }

    fn cancel(&mut self) {
        self.settled = self.requested;
    }

    fn clear(&mut self) {
        self.cancel();
        self.remove_layer();
    }

    fn destroy(&mut self) {
        self.destroyed = true;
        self.remove_layer();
    }

    fn complete(&mut self, image: usize, success: bool, attached: bool) {
        if success && attached && !self.destroyed && image >= self.settled {
            self.remove_layer();
            self.settled = image + 1;
            self.layer = Some(image);
            self.references[image] += 1;
        }
        self.references[image] -= 1;
    }
}

#[derive(Clone, Copy, Default)]
struct Walk {
    frame: Frame,
    current: [bool; CAPTURES],
    pending: [bool; CAPTURES],
}

impl Walk {
    fn step(&mut self, action: u8, image: usize) -> bool {
        let enabled = match action {
            CAPTURE => image == self.frame.requested && !self.frame.destroyed,
            CLEAR | RETURN | DESTROY => image == 0 && !self.frame.destroyed,
            _ => self.pending[image],
        };
        if !enabled {
            return false;
        }
        let before = self.frame.layer;
        let mut expected = before;
        match action {
            CAPTURE => {
                assert_eq!(self.frame.capture(), image);
                self.current[image] = true;
                self.pending[image] = true;
            }
            CLEAR | DESTROY => {
                if action == CLEAR {
                    self.frame.clear();
                } else {
                    self.frame.destroy();
                }
                self.current = [false; CAPTURES];
                expected = None;
            }
            RETURN => {
                self.frame.cancel();
                self.current = [false; CAPTURES];
            }
            _ => {
                self.frame
                    .complete(image, action != FAIL, action != DETACHED);
                self.pending[image] = false;
                let newest = before.is_none_or(|shown| shown < image);
                if action == SUCCEED && self.current[image] && newest {
                    expected = Some(image);
                }
            }
        }
        assert_eq!(self.frame.layer, expected);
        for held in 0..CAPTURES {
            let shown = self.frame.layer == Some(held);
            assert_eq!(
                self.frame.references[held],
                u8::from(self.pending[held]) + u8::from(shown)
            );
        }
        true
    }
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(9)]
fn occlusion_preview_lifecycle() {
    let mut walk = Walk::default();
    for _ in 0..STEPS {
        let (action, image) = (kani::any(), kani::any());
        kani::assume(action < ACTIONS && image < CAPTURES);
        walk.step(action, image);
    }
}

#[cfg(test)]
fn explore(walk: Walk, steps: usize) {
    if steps == 0 {
        return;
    }
    for action in 0..ACTIONS {
        for image in 0..CAPTURES {
            let mut next = walk;
            if next.step(action, image) {
                explore(next, steps - 1);
            }
        }
    }
}

#[test]
fn every_order_keeps_the_newest_current_picture_and_releases_the_rest() {
    explore(Walk::default(), STEPS);
}
