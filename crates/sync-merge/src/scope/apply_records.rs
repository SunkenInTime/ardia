use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{ScopeState, SyncRecord};
use crate::Millis;
use crate::json::Fields;

pub struct ApplyRecords<'a> {
    state: &'a ScopeState,
    pub now: Millis,
    pub horizon: Millis,
    pub joined: bool,
    pub rebasing: bool,
    held: &'a dyn Fn() -> bool,
    pub(super) landed: RefCell<HashSet<String>>,
    deferred: RefCell<HashSet<String>>,
    settled_as: RefCell<HashMap<String, Option<Value>>>,
    pub(super) local_metadata: RefCell<Fields>,
}

impl<'a> ApplyRecords<'a> {
    pub fn new(
        state: &'a ScopeState,
        now: Millis,
        horizon: Millis,
        joined: bool,
        held: &'a dyn Fn() -> bool,
    ) -> Self {
        ApplyRecords {
            state,
            now,
            horizon,
            joined,
            rebasing: false,
            held,
            landed: Default::default(),
            deferred: Default::default(),
            settled_as: Default::default(),
            local_metadata: Default::default(),
        }
    }

    pub fn known(&self, key: &str) -> bool {
        self.state.records.contains_key(key)
    }

    pub fn base(&self, key: &str) -> Option<Value> {
        self.state.base_value(key)
    }

    pub fn record(&self, key: &str) -> Option<&SyncRecord> {
        self.state.records.get(key)
    }

    pub fn state(&self) -> &ScopeState {
        self.state
    }

    pub fn held(&self) -> bool {
        (self.held)()
    }

    pub fn landed(&self, key: &str) {
        self.landed.borrow_mut().insert(key.to_owned());
    }

    pub fn defer(&self, key: &str) {
        self.deferred.borrow_mut().insert(key.to_owned());
    }

    pub fn deferred_keys(&self) -> HashSet<String> {
        self.deferred.borrow().clone()
    }

    pub fn settle_as(&self, key: &str, local: Option<Value>) {
        self.settled_as.borrow_mut().insert(key.to_owned(), local);
    }

    pub fn settled_values(&self) -> HashMap<String, Option<Value>> {
        self.settled_as.borrow().clone()
    }

    pub fn set_local_metadata(&self, field: &str, value: Value) {
        self.local_metadata
            .borrow_mut()
            .insert(field.to_owned(), value);
    }
}
