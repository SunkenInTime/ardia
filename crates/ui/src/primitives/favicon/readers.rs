use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{App, Context, EntityId};
use state::ProfileId;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconKey {
    Remote(gpui::SharedString),
    Page(Arc<str>),
    Profile(ProfileId),
    Inline(u64),
    DecoderSpace,
    Backdrop(u64),
}

#[derive(Default)]
struct Readers {
    views: HashMap<IconKey, HashSet<EntityId>>,
    keys: HashMap<EntityId, Vec<IconKey>>,
    deferred: HashSet<IconKey>,
}

impl Readers {
    fn clear(&mut self, view: EntityId) {
        if let Some(keys) = self.keys.get_mut(&view) {
            for key in keys.drain(..) {
                if let Some(views) = self.views.get_mut(&key) {
                    views.remove(&view);
                    if views.is_empty() {
                        self.views.remove(&key);
                        self.deferred.remove(&key);
                    }
                }
            }
        }
    }

    fn read(&mut self, view: EntityId, key: IconKey) {
        if let Some(keys) = self.keys.get_mut(&view)
            && self.views.entry(key.clone()).or_default().insert(view)
        {
            keys.push(key);
        }
    }

    fn defer(&mut self, key: IconKey) {
        if self.views.contains_key(&key) {
            self.deferred.insert(key);
        }
    }

    fn affected(&self, changes: &[IconKey]) -> HashSet<EntityId> {
        changes
            .iter()
            .filter_map(|key| self.views.get(key))
            .flatten()
            .copied()
            .collect()
    }
}

thread_local! {
    static READERS: RefCell<Readers> = RefCell::new(Readers::default());
    static CURRENT: Cell<Option<EntityId>> = const { Cell::new(None) };
}

#[must_use]
pub struct Reading(Option<EntityId>);

impl Drop for Reading {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}

pub fn begin<T: 'static>(cx: &Context<T>) -> Reading {
    let view = cx.entity_id();
    READERS.with_borrow_mut(|readers| {
        if let std::collections::hash_map::Entry::Vacant(slot) = readers.keys.entry(view) {
            slot.insert(Vec::new());
            cx.on_release(move |_, _| {
                READERS.with_borrow_mut(|readers| {
                    readers.clear(view);
                    readers.keys.remove(&view);
                });
            })
            .detach();
        } else {
            readers.clear(view);
        }
    });
    resume(view)
}

pub(crate) fn resume(view: EntityId) -> Reading {
    Reading(CURRENT.replace(Some(view)))
}

pub fn track(key: IconKey) {
    if let Some(view) = CURRENT.get().or_else(crate::window::panes::drawing_pane) {
        READERS.with_borrow_mut(|readers| readers.read(view, key));
    }
}

pub fn defer(key: IconKey) {
    READERS.with_borrow_mut(|readers| readers.defer(key));
}

pub fn retry_deferred(matches: impl Fn(&IconKey) -> bool) -> Vec<IconKey> {
    READERS.with_borrow_mut(|readers| readers.deferred.extract_if(matches).collect())
}

pub fn notify(changes: &[IconKey], cx: &mut App) {
    if changes.is_empty() {
        return;
    }
    let views = READERS.with_borrow(|readers| readers.affected(changes));
    for view in views {
        cx.notify(view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_queue_retries_only_icons_that_still_have_readers() {
        let mut readers = Readers::default();
        let key = IconKey::Remote("https://a.test/icon".into());
        let view = EntityId::from(1);
        readers.keys.insert(view, Vec::new());
        readers.defer(key.clone());
        assert!(readers.deferred.is_empty());
        readers.read(view, key.clone());
        readers.defer(key.clone());
        readers.defer(key);
        assert_eq!(readers.deferred.len(), 1);
        readers.clear(view);
        assert!(readers.deferred.is_empty());
    }

    #[test]
    fn changing_reads_and_batched_arrivals_match_the_latest_render_of_each_view() {
        let keys = [
            IconKey::Page("profile|https://host.test/a".into()),
            IconKey::Page("other|https://host.test/a".into()),
            IconKey::Page("profile|https://host.test/b".into()),
            IconKey::Remote("https://host.test/icon.png".into()),
        ];
        let subset = |bits: usize| {
            keys.iter()
                .enumerate()
                .filter(|(i, _)| bits & (1 << i) != 0)
                .map(|(_, key)| key.clone())
                .collect::<Vec<_>>()
        };
        let views = [EntityId::from(1), EntityId::from(2)];
        for first in 0..16 {
            for second in 0..16 {
                let mut readers = Readers::default();
                for (view, mask) in views.into_iter().zip([first, second]) {
                    readers.keys.insert(view, Vec::new());
                    for key in subset(mask) {
                        readers.read(view, key.clone());
                        readers.read(view, key);
                    }
                }
                for arrivals in 0..16 {
                    let updates = subset(arrivals);
                    let expected: HashSet<_> = views
                        .into_iter()
                        .zip([first, second])
                        .filter_map(|(view, mask)| (mask & arrivals != 0).then_some(view))
                        .collect();
                    assert_eq!(readers.affected(&updates), expected);
                }
                readers.clear(views[0]);
                assert_eq!(
                    readers.affected(&keys),
                    if second == 0 {
                        HashSet::new()
                    } else {
                        HashSet::from([views[1]])
                    }
                );
                readers.clear(views[1]);
                assert!(readers.views.is_empty());
            }
        }
    }
}
