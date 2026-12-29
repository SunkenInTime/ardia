use std::collections::{HashSet, VecDeque};

use super::super::programs_tests::{programs_manifest, tool};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Owner {
    Press(usize),
    Link(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Shown {
    Linking(Owner),
    Result(bool),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Model {
    on: bool,
    shown: Option<Shown>,
    presses: Vec<Option<bool>>,
    links: usize,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Press,
    LetGo(usize),
    StartLink,
    FinishLink(usize, bool),
    Unlink,
}

fn after_removing(removed: usize, at: usize) -> usize {
    at - usize::from(at > removed)
}

impl Model {
    fn steps(&self) -> Vec<Step> {
        let mut steps = vec![Step::Unlink];
        if self.presses.len() < 2 {
            steps.push(Step::Press);
        }
        if self.links < 2 {
            steps.push(Step::StartLink);
        }
        steps.extend((0..self.presses.len()).map(Step::LetGo));
        steps.extend(
            (0..self.links).flat_map(|link| [true, false].map(|good| Step::FinishLink(link, good))),
        );
        steps
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Press => {
                let before = match self.shown {
                    _ if !self.on => return,
                    Some(Shown::Linking(_)) => return,
                    Some(Shown::Result(good)) => Some(good),
                    None => None,
                };
                self.shown = Some(Shown::Linking(Owner::Press(self.presses.len())));
                self.presses.push(before);
            }
            Step::LetGo(press) => {
                let before = self.presses.remove(press);
                match &mut self.shown {
                    Some(Shown::Linking(Owner::Press(at))) if *at == press => {
                        self.shown = before.map(Shown::Result);
                    }
                    Some(Shown::Linking(Owner::Press(at))) => *at = after_removing(press, *at),
                    _ => {}
                }
            }
            Step::StartLink => {
                self.on = true;
                self.shown = Some(Shown::Linking(Owner::Link(self.links)));
                self.links += 1;
            }
            Step::FinishLink(link, good) => {
                self.links -= 1;
                match &mut self.shown {
                    Some(Shown::Linking(Owner::Link(at))) if *at == link => {
                        self.shown = Some(Shown::Result(good));
                    }
                    Some(Shown::Linking(Owner::Link(at))) => *at = after_removing(link, *at),
                    _ => {}
                }
            }
            Step::Unlink => {
                self.on = false;
                self.shown = None;
            }
        }
    }
}

fn result(good: bool) -> LinkState {
    LinkState::Failed(if good { "good" } else { "bad" }.to_owned())
}

struct Real<'a> {
    linker: &'a Linker,
    request: Request,
    presses: Vec<Relink>,
    links: Vec<u64>,
}

impl Real<'_> {
    fn step(&mut self, step: Step) {
        let id = self.request.id.as_str();
        match step {
            Step::Press => self.presses.extend(self.linker.begin_relink(id)),
            Step::LetGo(press) => drop(self.presses.remove(press)),
            Step::StartLink => {
                self.linker
                    .book
                    .lock()
                    .requests
                    .insert(id.to_owned(), (self.request.clone(), None));
                self.links.push(self.linker.begin(id));
            }
            Step::FinishLink(link, good) => {
                let generation = self.links.remove(link);
                self.linker.finish(id, generation, result(good));
            }
            Step::Unlink => self.linker.forget(id),
        }
    }
}

#[test]
fn every_order_of_presses_links_and_unlinks_shows_the_newest_state() {
    let linker = Linker::new(Path::new("unused"), true);
    let manifest = manifest::parse(&programs_manifest("tool", "1.0.0", &tool("tool"), "")).unwrap();
    let mut seen = HashSet::from([Model::default()]);
    let mut waiting = VecDeque::from([(Model::default(), Vec::new())]);
    let mut replays = 0;
    while let Some((model, path)) = waiting.pop_front() {
        for step in model.steps() {
            let mut next = model.clone();
            next.step(step);
            let path: Vec<Step> = path.iter().copied().chain([step]).collect();
            replays += 1;
            let mut real = Real {
                linker: &linker,
                request: Request {
                    id: format!("tool-{replays}"),
                    dir: PathBuf::new(),
                    manifest: manifest.clone(),
                    official: false,
                    approved_hash: String::new(),
                },
                presses: Vec::new(),
                links: Vec::new(),
            };
            for step in &path {
                real.step(*step);
            }
            let shown = next.shown.map(|shown| match shown {
                Shown::Linking(_) => LinkState::Linking,
                Shown::Result(good) => result(good),
            });
            assert_eq!(linker.state(&real.request.id), shown, "{path:?}");
            assert_eq!(real.presses.len(), next.presses.len(), "{path:?}");
            assert!(
                shown != Some(LinkState::Linking) || !(next.presses.is_empty() && next.links == 0),
                "nothing is left that could end the linking: {path:?}"
            );
            if seen.insert(next.clone()) {
                waiting.push_back((next, path));
            }
        }
    }
    assert!(seen.len() > 50, "{} states", seen.len());
}
