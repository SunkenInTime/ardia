use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;

const MOST_KEPT: usize = 4096;

#[derive(Default)]
pub(super) struct KeyLists(Mutex<HashMap<String, Arc<Vec<String>>>>);

impl KeyLists {
    pub(super) fn under(&self, prefix: &str) -> Option<Arc<Vec<String>>> {
        self.0.lock().get(prefix).cloned()
    }

    pub(super) fn keep<'a>(&self, prefix: &str, keys: impl ExactSizeIterator<Item = &'a String>) {
        if keys.len() <= MOST_KEPT {
            let keys = Arc::new(keys.cloned().collect());
            self.0.lock().insert(prefix.to_owned(), keys);
        }
    }

    pub(super) fn forget_of(&mut self, key: &str) {
        self.0
            .get_mut()
            .retain(|prefix, _| !key.starts_with(prefix.as_str()));
    }

    pub(super) fn forget_all(&mut self) {
        self.0.get_mut().clear();
    }
}

#[cfg(test)]
#[path = "key_lists_tests.rs"]
mod tests;
