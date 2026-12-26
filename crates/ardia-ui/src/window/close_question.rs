use std::cell::RefCell;
use std::collections::HashSet;

use ardia_state::WindowId;

thread_local! {
    static OPEN: RefCell<HashSet<Option<WindowId>>> = RefCell::new(HashSet::new());
}

pub struct CloseQuestion(Option<WindowId>);

impl CloseQuestion {
    pub fn begin(window: Option<WindowId>) -> Option<Self> {
        OPEN.with_borrow_mut(|windows| windows.insert(window.clone()))
            .then(|| Self(window))
    }

    pub fn is_open(window: &WindowId) -> bool {
        OPEN.with_borrow(|windows| windows.contains(&Some(window.clone())))
    }
}

impl Drop for CloseQuestion {
    fn drop(&mut self) {
        let _ = OPEN.try_with(|windows| windows.borrow_mut().remove(&self.0));
    }
}
