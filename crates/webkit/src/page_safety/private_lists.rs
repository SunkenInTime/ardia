use std::time::SystemTime;

use super::saved_lists::SavedList;
use super::*;
use crate::page::private_base;

const MOST_PRIVATE_BYTES: usize = 64 * 1024 * 1024;

struct PrivateList {
    saved: SystemTime,
    profile: String,
    list: SavedList,
    fallback: Option<u64>,
}

#[derive(Default)]
struct PrivateLists {
    lists: HashMap<TabId, PrivateList>,
}

impl PrivateLists {
    fn discard_other_profile(&mut self, tab: &TabId, profile: Option<&str>) {
        if self
            .lists
            .get(tab)
            .is_some_and(|kept| Some(kept.profile.as_str()) != profile)
        {
            self.lists.remove(tab);
        }
    }

    fn keep(&mut self, tab: TabId, profile: String, saved: SystemTime, list: SavedList) -> bool {
        self.discard_other_profile(&tab, Some(&profile));
        let used: usize = self.lists.values().map(|kept| kept.list.1.len()).sum();
        if self.lists.contains_key(&tab) || list.1.len() > MOST_PRIVATE_BYTES - used {
            return false;
        }
        self.lists.insert(
            tab,
            PrivateList {
                saved,
                profile,
                list,
                fallback: None,
            },
        );
        true
    }

    fn get(&self, tab: &TabId, profile: &str) -> Option<SavedList> {
        let kept = self.lists.get(tab)?;
        (kept.profile == profile).then(|| kept.list.clone())
    }

    fn restored(&mut self, tab: &TabId, state: &[u8]) {
        if self
            .lists
            .get(tab)
            .is_some_and(|kept| std::ptr::eq(&*kept.list.1, state))
        {
            self.lists.remove(tab);
        }
    }

    fn replacement(&mut self, tab: &TabId, view: u64, url: &str) {
        if let Some(kept) = self.lists.get_mut(tab) {
            if kept.fallback.take() == Some(view) && text::same_page(&kept.list.0, url) {
                return;
            }
            self.lists.remove(tab);
        }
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

pub(super) fn keep_as_it_closes(delegate: &PageDelegate, destination: Option<&str>) -> bool {
    let profile = delegate.ivars().profile.borrow().clone();
    let current = known_safety(delegate, |s| {
        s.private
            && s.history_generation.is_some()
            && s.history_generation == open_history(&profile)
    });
    if !current.unwrap_or(false) {
        return false;
    }
    let Some(tab) = delegate.ivars().tab.borrow().clone() else {
        return false;
    };
    let Some(list) = delegate.web().and_then(|web| live_history(&web)) else {
        return false;
    };
    if destination.is_some_and(|url| !text::same_page(&list.0, url)) {
        return false;
    }
    with_lists(|lists| lists.keep(tab, profile, SystemTime::now(), list))
}

pub(super) fn bind(spec: &PageSpec) {
    with_lists(|lists| {
        lists.discard_other_profile(&spec.tab, spec.private.then_some(&spec.profile))
    });
}

pub(super) fn fallback(tab: &TabId, state: &[u8], view: u64) {
    with_lists(|lists| {
        if let Some(kept) = lists.lists.get_mut(tab)
            && std::ptr::eq(&*kept.list.1, state)
        {
            kept.fallback = Some(view);
        }
    });
}

pub(super) fn committed(delegate: &PageDelegate, web: &WKWebView) {
    let ivars = delegate.ivars();
    if known_safety(delegate, |s| {
        s.private && !s.showing_error && s.history_generation.is_some()
    }) == Some(true)
        && !ivars.first_load.waiting()
        && let Some(tab) = ivars.tab.borrow().as_ref()
        && owns_view(tab, web)
    {
        let url = committed_url(web);
        if !url.is_empty() {
            with_lists(|lists| lists.replacement(tab, ivars.generation.get(), &url));
        }
    }
}

pub(super) fn get(spec: &PageSpec) -> Option<SavedList> {
    with_lists(|lists| lists.get(&spec.tab, &spec.profile))
}

pub(super) fn restored(tab: &TabId, state: &[u8]) {
    with_lists(|lists| lists.restored(tab, state));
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
        const STEPS: [&str; 9] = [
            "a sleeps",
            "a wakes",
            "gate interrupted",
            "replacement commits",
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
                        of_a.get_or_insert(at);
                    }
                    "a wakes" | "gate interrupted" => {
                        let woken = lists.get(&a, first);
                        assert_eq!(
                            woken.as_ref().map(|(_, state)| state[0]),
                            of_a,
                            "order {order}"
                        );
                        if step == "a wakes"
                            && let Some((_, state)) = woken
                        {
                            lists.restored(&a, &state);
                            of_a = None;
                        }
                    }
                    "replacement commits" => {
                        lists.replacement(&a, 1, "https://replacement.test/");
                        of_a = None;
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
                        of_b.get_or_insert(at);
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
    fn a_fallback_load_keeps_the_list_until_a_replacement_commits() {
        let tab = TabId::new("fallback");
        let url = "https://same.test/";
        let list: SavedList = (url.into(), [1].into());
        with_lists(|lists| {
            assert!(lists.keep(
                tab.clone(),
                "one@Home".into(),
                SystemTime::UNIX_EPOCH,
                list.clone()
            ));
        });
        fallback(&tab, &list.1, 1);
        with_lists(|lists| {
            lists.replacement(&tab, 1, url);
            assert_eq!(lists.get(&tab, "one@Home"), Some(list));
            lists.replacement(&tab, 1, "https://another.test/");
            assert!(lists.get(&tab, "one@Home").is_none());
        });
    }

    #[test]
    fn a_changed_profile_can_sleep_without_reusing_the_previous_profiles_list() {
        let mut lists = PrivateLists::default();
        let tab = TabId::new("moved");
        let now = SystemTime::UNIX_EPOCH;
        let first = ("https://same.test/".to_owned(), Arc::from([1]));
        let second = ("https://same.test/".to_owned(), Arc::from([2]));
        assert!(lists.keep(tab.clone(), "one@Home".into(), now, first.clone()));
        assert!(!lists.keep(tab.clone(), "one@Home".into(), now, second.clone()));
        assert!(lists.keep(tab.clone(), "two@Work".into(), now, second.clone()));
        lists.restored(&tab, &first.1);
        assert_eq!(lists.get(&tab, "one@Home"), None);
        assert_eq!(lists.get(&tab, "two@Work"), Some(second));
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
        assert_eq!(lists.get(&tab(0), "Default"), None);
        assert!(lists.get(&tab(0), "one@Default").is_some());
        for name in 1..=3 {
            let state = vec![0; MOST_PRIVATE_BYTES / 2].into();
            let accepted = lists.keep(
                tab(name),
                "one@Default".into(),
                SystemTime::UNIX_EPOCH,
                (String::new(), state),
            );
            assert_eq!(accepted, name < 3);
        }
        assert!(!lists.keep(
            tab(4),
            "one@Default".into(),
            SystemTime::UNIX_EPOCH,
            (String::new(), vec![0; MOST_PRIVATE_BYTES + 1].into())
        ));
        let kept = [1, 2, 3].map(|name| lists.lists.contains_key(&tab(name)));
        assert_eq!(kept, [true, true, false], "refuse the third sleep");
    }
}
