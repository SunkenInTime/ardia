use super::{
    Bisect, Finish, NSError, NSString, Rc, RcBlock, RefCell, RejectedUserFilters, Retained,
    WKContentRuleListStore, app_compile_ended,
    compiling::{Compiler, Failure},
    finish_loading, save_rejected, store, user_filters, with,
};
use std::cell::Cell;

use content_rules::{
    CHECK_PREFIX, compile_guard::MOST_UNFINISHED_ATTEMPTS, packer::NetworkRule, rule_key,
};

fn reject_user(digest: String, error: String, rules: Vec<String>) {
    let rejected = RejectedUserFilters {
        digest,
        error,
        rules: Some(rules),
    };
    with(|b| {
        b.user_edited = true;
        b.rejected_user = Some(rejected.clone());
    });
    save_rejected(rejected);
}

struct Isolation {
    store: Retained<WKContentRuleListStore>,
    compiler: RefCell<Rc<Compiler>>,
    search: RefCell<Bisect>,
    checks: Cell<usize>,
    ended: Cell<u32>,
    rules: Rc<Vec<NetworkRule>>,
    wanted: String,
    finish: Finish,
    give_up: Box<dyn Fn(Failure)>,
}

impl Isolation {
    fn step(self: Rc<Self>) {
        let Some(range) = self.search.borrow().next() else {
            let done = self.search.borrow().clone();
            return (self.finish)(&done, self.checks.get());
        };
        self.checks.set(self.checks.get() + 1);
        let identifier = format!("{CHECK_PREFIX}{}", self.checks.get());
        let json = format!(
            "[{}]",
            self.rules[range.clone()]
                .iter()
                .map(|r| r.json.as_str())
                .collect::<Vec<_>>()
                .join(",")
        );
        let removed = identifier.clone();
        let compiler = self.compiler.borrow().clone();
        compiler.compile(identifier, json, move |list| {
            let done = RcBlock::new(|_: *mut NSError| {});
            unsafe {
                self.store
                    .removeContentRuleListForIdentifier_completionHandler(
                        Some(&NSString::from_str(&removed)),
                        Some(&done),
                    )
            };
            let compiled = match list {
                Ok(_) => true,
                Err(Failure::Refused(_)) => false,
                Err(Failure::Ended) => return self.step_again(),
                Err(Failure::GaveUp) => return (self.give_up)(Failure::GaveUp),
            };
            self.search.borrow_mut().record(range, compiled);
            self.step();
        });
    }

    fn step_again(self: Rc<Self>) {
        self.ended.set(self.ended.get() + 1);
        if self.ended.get() >= MOST_UNFINISHED_ATTEMPTS {
            return (self.give_up)(Failure::Ended);
        }
        self.compiler.replace(Rc::new(Compiler::new(
            self.store.clone(),
            self.wanted.clone(),
        )));
        self.step();
    }
}

pub(super) fn isolate_uncompiled(rules: Vec<NetworkRule>, error: String, wanted: String) {
    let Some(store) = store() else {
        finish_loading(wanted, None);
        return;
    };
    let rules = Rc::new(rules);
    let left_alone = wanted.clone();
    let give_up = Box::new(move |failure: Failure| {
        app_compile_ended(&left_alone);
        with(|b| b.last_error = Some(failure.to_string()));
        finish_loading(left_alone.clone(), None);
    });
    let finish_rules = rules.clone();
    let searched = wanted.clone();
    let finish: Finish = Rc::new(move |search: &Bisect, checks: usize| {
        app_compile_ended(&searched);
        let in_use = with(|b| rule_key::user_rules(&b.user, b.rejected_user.as_ref()));
        if in_use != *finish_rules {
            finish_loading(searched.clone(), None);
            return;
        }
        let found: Vec<String> = search
            .rejected()
            .into_iter()
            .filter_map(|i| finish_rules.get(i).map(|r| r.json.clone()))
            .collect();
        let dropped = if found.is_empty() {
            finish_rules.iter().map(|r| r.json.clone()).collect()
        } else {
            found
        };
        log::info!(
            "[blocker] {} of {} user filters didn't compile ({checks} checks)",
            dropped.len(),
            finish_rules.len()
        );
        let (digest, mut all) = with(|b| {
            let earlier = b
                .rejected_user
                .as_ref()
                .filter(|r| r.digest == b.user.digest)
                .and_then(|r| r.rules.clone());
            (b.user.digest.clone(), earlier.unwrap_or_default())
        });
        all.extend(dropped);
        reject_user(digest, error.clone(), all);
        with(|b| {
            b.last_error = Some(
                user_filters::rejection_message(&b.user, b.rejected_user.as_ref())
                    .unwrap_or_else(|| error.clone()),
            )
        });
        finish_loading(searched.clone(), None);
    });
    Rc::new(Isolation {
        compiler: RefCell::new(Rc::new(Compiler::new(store.clone(), wanted.clone()))),
        store,
        search: RefCell::new(Bisect::new(rules.len())),
        checks: Cell::new(0),
        ended: Cell::new(0),
        rules,
        wanted,
        finish,
        give_up,
    })
    .step();
}
