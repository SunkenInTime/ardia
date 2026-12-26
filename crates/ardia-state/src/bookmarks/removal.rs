use super::*;
use std::collections::{HashMap, HashSet};

impl BookmarkTree {
    pub(super) fn removable_tops(&self, ids: &[BookmarkId]) -> Vec<BookmarkId> {
        let removable: HashSet<&BookmarkId> = ids
            .iter()
            .filter(|id| self.nodes.get(*id).and_then(BookmarkNode::parent).is_some())
            .collect();
        let mut tops: Vec<BookmarkId> = Vec::new();
        let mut taken: HashSet<&BookmarkId> = HashSet::new();
        for id in ids {
            if removable.contains(id)
                && !self
                    .ancestor_ids(id.as_str())
                    .any(|a| removable.contains(a))
                && taken.insert(id)
            {
                tops.push(id.clone());
            }
        }
        tops
    }

    pub fn can_remove_any(&self, ids: &[BookmarkId]) -> bool {
        !self.removable_tops(ids).is_empty()
    }

    pub fn removal_of(&self, ids: &[BookmarkId]) -> RemovedBookmarks {
        let mut removed = RemovedBookmarks::default();
        let mut places: HashMap<BookmarkId, HashMap<&BookmarkId, usize>> = HashMap::new();
        for id in self.removable_tops(ids) {
            let Some(parent) = self.nodes.get(&id).and_then(BookmarkNode::parent).cloned() else {
                continue;
            };
            let siblings = places.entry(parent.clone()).or_insert_with(|| {
                let mut at = HashMap::new();
                for (index, child) in self.children(parent.as_str()).iter().enumerate() {
                    at.entry(child).or_insert(index);
                }
                at
            });
            let index = siblings.get(&id).copied().unwrap_or(0);
            removed.places.push(BookmarkPlace {
                id: id.clone(),
                parent,
                index,
            });
            let mut stack = vec![id];
            while let Some(at) = stack.pop() {
                if let Some(node) = self.nodes.get(&at) {
                    if let BookmarkNode::Folder { children, .. } = node {
                        stack.extend(children.iter().cloned());
                    }
                    removed.nodes.push(node.clone());
                }
            }
        }
        removed
    }
}
