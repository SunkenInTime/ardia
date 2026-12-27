use std::time::SystemTime;

use super::saved_lists::SavedList;
use super::*;
use crate::page::private_base;

const MOST_PRIVATE_BYTES: usize = 64 * 1024 * 1024;

struct PrivateList {
    order: u64,
    saved: SystemTime,
    profile: String,
    list: SavedList,
}

#[derive(Default)]
struct PrivateLists {
    lists: HashMap<TabId, PrivateList>,
    next: u64,
}

impl PrivateLists {
    fn keep(&mut self, tab: TabId, profile: String, saved: SystemTime, list: SavedList) {
        self.next += 1;
        let order = self.next;
        let kept = PrivateList {
            order,
            saved,
            profile,
            list,
        };
        self.lists.insert(tab, kept);
        while self.bytes() > MOST_PRIVATE_BYTES {
            let oldest = self.lists.iter().min_by_key(|(_, kept)| kept.order);
            let Some(oldest) = oldest.map(|(tab, _)| tab.clone()) else {
                return;
            };
            self.lists.remove(&oldest);
        }
    }

    fn bytes(&self) -> usize {
        self.lists.values().map(|kept| kept.list.1.len()).sum()
    }

    fn take(&mut self, tab: &TabId, profile: &str) -> Option<SavedList> {
        let kept = self.lists.remove(tab)?;
        (kept.profile == profile).then_some(kept.list)
    }

    fn retain_open(&mut self, open: impl Fn(&TabId) -> bool) {
        self.lists.retain(|tab, _| open(tab));
    }

    fn clear(&mut self, base: &str, since: Option<SystemTime>) {
        self.lists.retain(|_, kept| {
            private_base(&kept.profile) != base || since.is_some_and(|since| kept.saved < since)
        });
    }
}

thread_local! {
    static PRIVATE_LISTS: RefCell<PrivateLists> = RefCell::default();
}

fn with_lists<T>(ask: impl FnOnce(&mut PrivateLists) -> T) -> T {
    PRIVATE_LISTS.with(|lists| ask(&mut lists.borrow_mut()))
}

pub(super) fn session(profile: &str) -> String {
    format!("private@{}", private_base(profile))
}

pub(super) fn keep_as_it_closes(delegate: &PageDelegate) {
    let profile = delegate.ivars().profile.borrow().clone();
    let current = known_safety(delegate, |s| {
        s.private && s.history_generation == open_history(&profile)
    });
    if !current.unwrap_or(false) {
        return;
    }
    let tab = delegate.ivars().tab.borrow().clone();
    let list = delegate.web().and_then(|web| live_history(&web));
    if let (Some(tab), Some(list)) = (tab, list) {
        with_lists(|lists| lists.keep(tab, profile, SystemTime::now(), list));
    }
}

pub(super) fn take(spec: &PageSpec) -> Option<SavedList> {
    with_lists(|lists| lists.take(&spec.tab, &spec.profile)).filter(|_| spec.private)
}

pub(super) fn retain_open(open: impl Fn(&TabId) -> bool) {
    with_lists(|lists| lists.retain_open(open));
}

pub(super) fn clear(profile: &str, since_ms: Option<f64>) {
    let since = since_ms
        .and_then(|ms| std::time::Duration::try_from_secs_f64(ms / 1000.0).ok())
        .and_then(|since| SystemTime::UNIX_EPOCH.checked_add(since));
    forget_open_history(&session(profile));
    with_lists(|lists| lists.clear(private_base(profile), since));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_list_is_there_for_its_own_waking_tab_and_for_nobody_else_in_every_order() {
        const STEPS: [&str; 7] = [
            "a sleeps",
            "a wakes",
            "a closes",
            "b sleeps",
            "window ends",
            "clear",
            "clear recent",
        ];
        const LENGTH: u32 = 6;
        let (a, b) = (TabId::new("a"), TabId::new("b"));
        let (first, second) = ("one@Default", "two@Work");
        let moment = |at: u8| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(at.into());
        for order in 0..STEPS.len().pow(LENGTH) {
            let mut lists = PrivateLists::default();
            let (mut of_a, mut of_b): (Option<u8>, Option<u8>) = (None, None);
            let mut left = order;
            for at in 0..LENGTH as u8 {
                let step = STEPS[left % STEPS.len()];
                left /= STEPS.len();
                match step {
                    "a sleeps" => {
                        lists.keep(
                            a.clone(),
                            first.into(),
                            moment(at),
                            (String::new(), [at].into()),
                        );
                        of_a = Some(at);
                    }
                    "a wakes" => {
                        let woken = lists.take(&a, first).map(|(_, state)| state[0]);
                        assert_eq!(woken, of_a.take(), "order {order}");
                    }
                    "a closes" => {
                        lists.retain_open(|tab| *tab != a);
                        of_a = None;
                    }
                    "b sleeps" => {
                        lists.keep(
                            b.clone(),
                            second.into(),
                            moment(at),
                            (String::new(), [at].into()),
                        );
                        of_b = Some(at);
                    }
                    "window ends" => {
                        lists.clear("Default", None);
                        of_a = None;
                    }
                    "clear" => {
                        lists.clear("Work", None);
                        of_b = None;
                    }
                    _ => {
                        let since = at.saturating_sub(2);
                        lists.clear("Work", Some(moment(since)));
                        of_b = of_b.filter(|saved| *saved < since);
                    }
                }
                let kept = |tab: &TabId| lists.lists.get(tab).map(|kept| kept.list.1[0]);
                assert_eq!((kept(&a), kept(&b)), (of_a, of_b), "order {order}: {step}");
            }
        }
    }

    #[test]
    fn private_lists_never_reach_another_profile_and_stay_bounded() {
        let mut lists = PrivateLists::default();
        let tab = |name: usize| TabId::new(format!("tab-{name}"));
        lists.keep(
            tab(0),
            "one@Default".into(),
            SystemTime::UNIX_EPOCH,
            Default::default(),
        );
        assert_eq!(lists.take(&tab(0), "Default"), None);
        assert!(lists.lists.is_empty(), "and it is gone after that");
        for name in 1..=3 {
            let state = vec![0; MOST_PRIVATE_BYTES / 2].into();
            lists.keep(
                tab(name),
                "one@Default".into(),
                SystemTime::UNIX_EPOCH,
                (String::new(), state),
            );
        }
        let kept = [1, 2, 3].map(|name| lists.lists.contains_key(&tab(name)));
        assert_eq!(kept, [false, true, true], "the oldest goes first");
    }
}
