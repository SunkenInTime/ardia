use indexmap::IndexMap;

pub(super) fn restore_order<K: Clone + Eq + std::hash::Hash, V>(
    saved: Vec<K>,
    items: &IndexMap<K, V>,
    discarded: &mut usize,
) -> Vec<K> {
    if saved.is_empty() {
        return items.keys().cloned().collect();
    }
    if saved.len() == items.len() && saved.iter().eq(items.keys()) {
        return saved;
    }
    let mut order = Vec::with_capacity(items.len());
    let mut seen = vec![false; items.len()];
    for id in saved {
        if let Some(index) = items.get_index_of(&id)
            && !seen[index]
        {
            seen[index] = true;
            order.push(id);
        } else {
            *discarded += 1;
        }
    }
    if order.len() < items.len() {
        for (id, listed) in items.keys().zip(seen) {
            if !listed {
                order.push(id.clone());
            }
        }
    }
    order
}
