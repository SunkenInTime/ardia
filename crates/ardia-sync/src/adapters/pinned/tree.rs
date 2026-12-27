use std::collections::HashMap;

use ardia_state::groups::MAX_GROUP_DEPTH;

#[derive(Clone, Copy)]
struct Node<'a> {
    parent: Option<&'a str>,
    root: &'a str,
    shown_in: &'a str,
    depth: usize,
}

#[derive(Default)]
pub(super) struct Tree<'a> {
    nodes: HashMap<&'a str, Node<'a>>,
}

impl<'a> Tree<'a> {
    pub(super) fn of<'k>(
        parents: &HashMap<&'a str, Option<&'a str>>,
        key_of: impl Fn(&'a str) -> &'k str,
    ) -> Self {
        let mut starts: Vec<&str> = parents.keys().copied().collect();
        starts.sort_by_key(|id| key_of(id));
        let mut tree = Tree::default();
        for start in starts {
            let mut path: Vec<&str> = Vec::new();
            let mut on_path: HashMap<&str, usize> = HashMap::new();
            let mut at = Some(start);
            let mut ring = None;
            while let Some(id) = at.filter(|id| !tree.nodes.contains_key(id)) {
                if let Some(from) = on_path.get(id) {
                    ring = Some(*from);
                    break;
                }
                on_path.insert(id, path.len());
                path.push(id);
                at = parents.get(id).copied().flatten();
            }
            if let Some(from) = ring {
                let top = (from..path.len()).min_by_key(|i| key_of(path[*i]));
                let top = top.expect("a ring has a folder");
                tree.add(path[top], None);
                path[from..].rotate_left(top + 1 - from);
                path.pop();
            }
            for id in path.into_iter().rev() {
                tree.add(id, parents.get(id).copied().flatten());
            }
        }
        tree
    }

    fn add(&mut self, id: &'a str, parent: Option<&'a str>) {
        let above = parent.and_then(|parent| self.nodes.get(parent)).copied();
        let node = match above {
            Some(above) if above.depth < MAX_GROUP_DEPTH => Node {
                parent,
                shown_in: id,
                depth: above.depth + 1,
                ..above
            },
            Some(above) => Node {
                parent,
                depth: above.depth + 1,
                ..above
            },
            None => Node {
                parent: None,
                root: id,
                shown_in: id,
                depth: 0,
            },
        };
        self.nodes.insert(id, node);
    }

    pub(super) fn parent(&self, id: &str) -> Option<&'a str> {
        self.nodes.get(id)?.parent
    }

    pub(super) fn root(&self, id: &str) -> Option<&'a str> {
        self.nodes.get(id).map(|node| node.root)
    }

    pub(super) fn shown_around(&self, id: &str) -> Vec<&'a str> {
        let shown_in = self.nodes.get(id).map(|node| node.shown_in);
        std::iter::successors(shown_in, |id| self.parent(id)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];

    fn above<'a>(parents: &HashMap<&'a str, Option<&'a str>>, id: &'a str) -> Vec<&'a str> {
        let mut chain = vec![id];
        while let Some(parent) = parents[chain[chain.len() - 1]] {
            if chain.contains(&parent) {
                break;
            }
            chain.push(parent);
        }
        chain
    }

    #[test]
    fn every_map_of_five_folders_becomes_a_tree_and_a_ring_is_cut_at_its_first_name() {
        for n in 0..6_usize.pow(5) {
            let parent = |i: u32| NAMES.get(n / 6_usize.pow(i) % 6).copied();
            let parents = (0..5).map(|i| (NAMES[i as usize], parent(i)));
            let mut parents: HashMap<&str, Option<&str>> = parents.collect();
            for (id, parent) in &mut parents {
                *parent = parent.filter(|parent| parent != id);
            }
            let tree = Tree::of(&parents, |id| id);
            for id in NAMES {
                let chain = above(&parents, id);
                let last = parents[chain[chain.len() - 1]];
                if let Some(from) = last.and_then(|last| chain.iter().position(|c| *c == last))
                    && chain[from..].iter().min() == Some(&id)
                    && from == 0
                {
                    assert_eq!(tree.parent(id), None, "{parents:?}: {id}");
                } else {
                    assert_eq!(tree.parent(id), parents[id], "{parents:?}: {id}");
                }
                let shown = tree.shown_around(id);
                assert_eq!(shown[0], id, "{parents:?}");
                assert_eq!(shown.last().copied(), tree.root(id), "{parents:?}: {id}");
                assert_eq!(tree.parent(shown[shown.len() - 1]), None, "{parents:?}");
            }
        }
    }
}
