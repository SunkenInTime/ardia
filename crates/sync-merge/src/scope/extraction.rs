use super::{Extraction, ScopeState};
use indexmap::IndexMap;
use serde_json::Value;
use std::collections::HashSet;

impl Extraction {
    pub fn of(values: IndexMap<String, Value>) -> Extraction {
        Extraction {
            values,
            ignore: None,
            republish: None,
            keep_local: None,
            published: None,
            json: None,
            only_remove: None,
            replaced: None,
        }
    }

    pub fn keeping_local(mut self, keep_local: impl Fn(&str) -> bool + 'static) -> Extraction {
        self.keep_local = Some(Box::new(keep_local));
        self
    }

    pub fn replacing(mut self, replaced: impl Fn(&str) -> bool + 'static) -> Extraction {
        self.replaced = Some(Box::new(replaced));
        self
    }

    pub fn ignoring(mut self, ignore: impl Fn(&str) -> bool + 'static) -> Extraction {
        self.ignore = Some(Box::new(ignore));
        self
    }

    pub fn republishing(mut self, republish: impl Fn(&str) -> bool + 'static) -> Extraction {
        self.republish = Some(Box::new(republish));
        self
    }

    pub fn on_published(
        mut self,
        published: impl FnOnce(&HashSet<String>) + Send + 'static,
    ) -> Extraction {
        self.published = Some(Box::new(published));
        self
    }

    pub fn only_removing(mut self, keys: Vec<String>) -> Extraction {
        self.only_remove = Some(keys);
        self
    }
}

impl ScopeState {
    pub fn base_writes(&self, prefix: &str) -> u64 {
        self.runtime.base_writes.get(prefix).copied().unwrap_or(0)
    }

    pub fn extracted(&self, prefix: &str) -> Option<(u64, u64, bool)> {
        self.runtime.extracted.get(prefix).copied()
    }

    pub(super) fn deletable_keys(
        &self,
        prefix: &str,
        adopting: bool,
        values: &IndexMap<String, Value>,
        only_remove: Option<Vec<String>>,
    ) -> Vec<String> {
        if adopting {
            return Vec::new();
        }
        if let Some(removed) = only_remove {
            let mut seen = HashSet::with_capacity(removed.len());
            return removed
                .into_iter()
                .filter(|key| {
                    key.starts_with(prefix)
                        && self.base.contains_key(key)
                        && !values.contains_key(key)
                        && seen.insert(key.clone())
                })
                .collect();
        }
        self.matching_base_keys(prefix, |key| !values.contains_key(key))
    }
}
