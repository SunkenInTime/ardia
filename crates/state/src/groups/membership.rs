use super::*;

pub(super) fn include_children(next: &mut Groups, nested: &[(GroupId, usize)]) {
    let mut held = HashMap::<GroupId, HashSet<TabId>>::new();
    for (id, _) in nested {
        let child = Arc::clone(&next[id]);
        let Some(parent) = child.parent_id.as_ref().and_then(|p| next.get_mut(p)) else {
            continue;
        };
        let members = held
            .entry(parent.id.clone())
            .or_insert_with(|| parent.tab_ids.iter().cloned().collect());
        let missing: Vec<TabId> = child
            .tab_ids
            .iter()
            .filter(|t| !members.contains(*t))
            .cloned()
            .collect();
        if !missing.is_empty() {
            members.extend(missing.iter().cloned());
            Arc::make_mut(parent).tab_ids.extend(missing);
        }
    }
}
