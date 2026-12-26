use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use ardia_state::TabId;

use super::site_answers;

pub const REQUEST_PREFIX: &str = "wk-permission-";
pub const WAITERS_PER_PROMPT: usize = 64;
pub const DISPLAY_PER_TAB: usize = 16;
pub const DISPLAY_DENY: isize = 0;
pub const DISPLAY_SCREEN: isize = 1;
pub const DISPLAY_WINDOW: isize = 2;
pub const PERMISSION_PROMPT: isize = 0;
pub const PERMISSION_GRANT: isize = 1;
pub const PERMISSION_DENY: isize = 2;

pub type Decide = Box<dyn FnOnce(bool)>;
pub type DecideDisplay = Box<dyn FnOnce(isize)>;

struct Asking {
    tab: TabId,
    profile: String,
    origin: String,
    kinds: Vec<String>,
    decide: Decide,
}

struct Pending {
    tab: TabId,
    profile: String,
    origin: String,
    kinds: Vec<String>,
    decisions: Vec<Decide>,
}

pub enum Settled {
    Answered(bool),
    Joined,
    Asked(String),
}

#[derive(Default)]
struct Book {
    asking: HashMap<u64, Asking>,
    pending: HashMap<String, Pending>,
    displays: HashMap<TabId, Vec<DecideDisplay>>,
    queries: HashMap<u64, crate::answer::Answer<isize>>,
    captures: HashMap<TabId, Vec<Capture>>,
    next: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Capture {
    profile: String,
    origin: String,
    kind: String,
}

thread_local! {
    static BOOK: RefCell<Book> = RefCell::new(Book::default());
    static NEXT_REQUEST: Cell<u64> = const { Cell::new(0) };
}

fn with_book<R>(run: impl FnOnce(&mut Book) -> R) -> R {
    BOOK.with(|book| run(&mut book.borrow_mut()))
}

pub fn capture_kinds(media_type: isize) -> Vec<String> {
    match media_type {
        0 => vec!["camera".into()],
        1 => vec!["microphone".into()],
        _ => vec!["camera".into(), "microphone".into()],
    }
}

fn queried_kind(name: &str) -> Option<&'static str> {
    match name {
        "geolocation" => Some("location"),
        "camera" => Some("camera"),
        "microphone" => Some("microphone"),
        _ => None,
    }
}

fn query_decision(profile: &str, origin: &str, name: &str) -> isize {
    match queried_kind(name).and_then(|kind| site_answers::answer(profile, origin, kind)) {
        Some(true) => PERMISSION_GRANT,
        Some(false) => PERMISSION_DENY,
        None => PERMISSION_PROMPT,
    }
}

pub fn answer_query(
    profile: &str,
    origin: &str,
    name: &str,
    reply: impl FnOnce(isize) + 'static,
    load: impl FnOnce(Box<dyn FnOnce() + Send>),
) {
    if queried_kind(name).is_none() {
        return reply(PERMISSION_PROMPT);
    }
    let id = with_book(|book| {
        book.next += 1;
        let answer = crate::answer::Answer::new(PERMISSION_PROMPT, reply);
        book.queries.insert(book.next, answer);
        book.next
    });
    let (profile, origin, name) = (profile.to_owned(), origin.to_owned(), name.to_owned());
    load(Box::new(move || {
        if let Some(answer) = with_book(|book| book.queries.remove(&id)) {
            answer.give(query_decision(&profile, &origin, &name));
        }
    }));
}

pub fn display_decision(source: Option<&str>) -> isize {
    match source.unwrap_or_default() {
        s if s.starts_with("screen:") => DISPLAY_SCREEN,
        s if s.starts_with("window:") => DISPLAY_WINDOW,
        _ => DISPLAY_DENY,
    }
}

pub fn site_of(protocol: &str, host: &str, port: isize) -> Option<String> {
    if protocol.is_empty() || host.is_empty() {
        return None;
    }
    let protocol = protocol.to_ascii_lowercase();
    let host = host.to_ascii_lowercase();
    let default = matches!((protocol.as_str(), port), ("http", 80) | ("https", 443));
    Some(if port > 0 && !default {
        format!("{protocol}://{host}:{port}")
    } else {
        format!("{protocol}://{host}")
    })
}

fn capture_store(profile: &str) -> String {
    if profile.contains('@') {
        format!("private@{}", super::page::private_base(profile))
    } else {
        profile.to_owned()
    }
}

fn noting_grants(
    tab: &TabId,
    profile: &str,
    origin: &str,
    kinds: &[String],
    decide: Decide,
) -> Decide {
    let tab = tab.clone();
    let granted: Vec<Capture> = kinds
        .iter()
        .map(|kind| Capture {
            profile: capture_store(profile),
            origin: origin.to_owned(),
            kind: kind.clone(),
        })
        .collect();
    Box::new(move |allowed| {
        if allowed {
            with_book(|book| {
                let held = book.captures.entry(tab).or_default();
                for capture in granted {
                    if !held.contains(&capture) {
                        held.push(capture);
                    }
                }
            });
        }
        decide(allowed);
    })
}

pub fn may_capture(tab: &TabId, origin: &str) -> bool {
    with_book(|book| {
        book.captures.get(tab).is_some_and(|held| {
            held.iter().any(|capture| {
                capture.origin == origin && matches!(capture.kind.as_str(), "camera" | "microphone")
            })
        })
    })
}

pub fn blocked_captures(profile: &str, origin: &str, kind: &str) -> Vec<TabId> {
    let profile = capture_store(profile);
    with_book(|book| {
        let mut stopped = Vec::new();
        for (tab, held) in &mut book.captures {
            let before = held.len();
            held.retain(|c| !(c.profile == profile && c.origin == origin && c.kind == kind));
            if held.len() != before {
                stopped.push(tab.clone());
            }
        }
        book.captures.retain(|_, held| !held.is_empty());
        stopped
    })
}

pub fn request(tab: &TabId, profile: &str, origin: &str, kinds: Vec<String>, decide: Decide) {
    let Some(coordinator) = crate::host::coordinator() else {
        return decide(false);
    };
    let decide = noting_grants(tab, profile, origin, &kinds, decide);
    let id = with_book(|book| {
        book.next += 1;
        book.asking.insert(
            book.next,
            Asking {
                tab: tab.clone(),
                profile: profile.to_owned(),
                origin: origin.to_owned(),
                kinds,
                decide,
            },
        );
        book.next
    });
    let (profile, origin) = (profile.to_owned(), origin.to_owned());
    coordinator.capture(profile, origin, id);
}

pub fn settle(
    tab: &TabId,
    profile: &str,
    origin: &str,
    kinds: Vec<String>,
    decide: Decide,
    answers: &[Option<bool>],
) -> Settled {
    if answers.contains(&Some(false)) {
        decide(false);
        return Settled::Answered(false);
    }
    if !answers.is_empty() && answers.iter().all(|a| *a == Some(true)) {
        decide(true);
        return Settled::Answered(true);
    }
    let mut slot = Some(decide);
    let joined = with_book(|book| {
        let waiting = book.pending.values_mut().find(|p| {
            p.tab == *tab && p.profile == profile && p.origin == origin && p.kinds == kinds
        })?;
        if waiting.decisions.len() >= WAITERS_PER_PROMPT {
            return Some(false);
        }
        waiting.decisions.extend(slot.take());
        Some(true)
    });
    let Some(decide) = slot else {
        return Settled::Joined;
    };
    if joined == Some(false) {
        decide(false);
        return Settled::Answered(false);
    }
    let request_id = NEXT_REQUEST.with(|next| {
        next.set(next.get() + 1);
        format!("{REQUEST_PREFIX}{}", next.get())
    });
    with_book(|book| {
        book.pending.insert(
            request_id.clone(),
            Pending {
                tab: tab.clone(),
                profile: profile.to_owned(),
                origin: origin.to_owned(),
                kinds,
                decisions: vec![decide],
            },
        )
    });
    Settled::Asked(request_id)
}

pub fn resolve(request_id: &str, allowed: bool) -> Option<(String, String, Vec<String>)> {
    let pending = with_book(|book| book.pending.remove(request_id))?;
    for decide in pending.decisions {
        decide(allowed);
    }
    Some((pending.profile, pending.origin, pending.kinds))
}

pub fn pending_count() -> usize {
    with_book(|book| book.pending.len())
}

pub fn drop_tab(tab: &TabId) -> Vec<String> {
    let (requests, displays, asking) = with_book(|book| {
        let (gone, kept): (HashMap<String, Pending>, HashMap<String, Pending>) =
            std::mem::take(&mut book.pending)
                .into_iter()
                .partition(|(_, p)| p.tab == *tab);
        book.pending = kept;
        let (asked, waiting): (HashMap<u64, Asking>, HashMap<u64, Asking>) =
            std::mem::take(&mut book.asking)
                .into_iter()
                .partition(|(_, a)| a.tab == *tab);
        book.asking = waiting;
        book.captures.remove(tab);
        (gone, book.displays.remove(tab).unwrap_or_default(), asked)
    });
    for decide in displays {
        decide(DISPLAY_DENY);
    }
    for (_, asked) in asking {
        (asked.decide)(false);
    }
    requests
        .into_iter()
        .map(|(id, pending)| {
            for decide in pending.decisions {
                decide(false);
            }
            id
        })
        .collect()
}

pub fn drain_on_exit() {
    let (displays, asking, pending, queries) = BOOK
        .try_with(|book| {
            let mut book = book.borrow_mut();
            book.captures.clear();
            (
                std::mem::take(&mut book.displays),
                std::mem::take(&mut book.asking),
                std::mem::take(&mut book.pending),
                std::mem::take(&mut book.queries),
            )
        })
        .unwrap_or_default();
    for query in queries.into_values() {
        query.give(PERMISSION_PROMPT);
    }
    for displays in displays.into_values() {
        for decide in displays {
            decide(DISPLAY_DENY);
        }
    }
    for asked in asking.into_values() {
        (asked.decide)(false);
    }
    for pending in pending.into_values() {
        for decide in pending.decisions {
            decide(false);
        }
    }
}

pub fn hold_display(tab: &TabId, decide: DecideDisplay) -> Result<(), DecideDisplay> {
    with_book(|book| {
        let held = book.displays.entry(tab.clone()).or_default();
        if held.len() >= DISPLAY_PER_TAB {
            return Err(decide);
        }
        held.push(decide);
        Ok(())
    })
}

pub fn answer_display(tab: &TabId, source: Option<&str>) -> bool {
    let Some(decide) = with_book(|book| {
        let held = book.displays.get_mut(tab)?;
        let first = (!held.is_empty()).then(|| held.remove(0));
        if held.is_empty() {
            book.displays.remove(tab);
        }
        first
    }) else {
        return false;
    };
    let decision = display_decision(source);
    if decision != DISPLAY_DENY {
        super::telemetry::note_webkit_count("screenShareAllowed");
    }
    decide(decision);
    true
}

pub fn capture_request(id: u64) -> Option<(TabId, ardia_engine::PermissionRequest)> {
    let asking = with_book(|book| book.asking.remove(&id))?;
    let answers: Vec<Option<bool>> = asking
        .kinds
        .iter()
        .map(|kind| site_answers::answer(&asking.profile, &asking.origin, kind))
        .collect();
    let tab = asking.tab.clone();
    let kinds = asking.kinds.clone();
    let origin = asking.origin.clone();
    let Settled::Asked(request_id) = settle(
        &asking.tab,
        &asking.profile,
        &asking.origin,
        asking.kinds,
        asking.decide,
        &answers,
    ) else {
        return None;
    };
    let request = ardia_engine::PermissionRequest {
        id: request_id,
        origin,
        permissions: kinds,
        extra: Default::default(),
    };
    Some((tab, request))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    fn recorder() -> (Rc<RefCell<Vec<bool>>>, impl Fn() -> Decide) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let make = {
            let seen = seen.clone();
            move || -> Decide {
                let seen = seen.clone();
                Box::new(move |allowed| seen.borrow_mut().push(allowed))
            }
        };
        (seen, make)
    }

    #[test]
    fn a_tab_may_capture_only_on_the_site_it_let_use_the_camera_or_microphone() {
        let (tab, site) = (TabId::new("capture-test"), "https://call.example");
        let grant = |kind: &str, allowed| {
            noting_grants(&tab, "p", site, &[kind.to_owned()], Box::new(|_| {}))(allowed)
        };
        grant("location", true);
        grant("camera", false);
        assert!(!may_capture(&tab, site));
        grant("microphone", true);
        assert!(may_capture(&tab, site));
        assert!(!may_capture(&tab, "https://other.example"));
        drop_tab(&tab);
        assert!(!may_capture(&tab, site));
    }

    #[test]
    fn a_permission_query_gives_the_saved_answer_of_that_site_and_kind() {
        let (profile, site) = ("query-test", "https://query.example");
        for (name, kind) in [
            ("geolocation", "location"),
            ("camera", "camera"),
            ("microphone", "microphone"),
        ] {
            for (answer, decision) in [
                (Some(true), PERMISSION_GRANT),
                (Some(false), PERMISSION_DENY),
                (None, PERMISSION_PROMPT),
            ] {
                site_answers::note(profile, site, kind, answer);
                assert_eq!(query_decision(profile, site, name), decision, "{name}");
            }
            site_answers::note(profile, site, kind, Some(true));
            for (profile, site) in [(profile, "https://other.example"), ("other-test", site)] {
                assert_eq!(
                    query_decision(profile, site, name),
                    PERMISSION_PROMPT,
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn a_permission_query_waits_until_the_saved_answers_are_loaded() {
        let (profile, site) = ("query-wait-test", "https://query-wait.example");
        let got = std::rc::Rc::new(Cell::new(None));
        let ask = |name: &str| {
            let (seen, mut loading) = (got.clone(), None);
            let reply = move |decision| seen.set(Some(decision));
            answer_query(profile, site, name, reply, |done| loading = Some(done));
            loading
        };
        let loaded = ask("camera").expect("the saved answers are asked for");
        assert_eq!(got.get(), None, "no answer before they are loaded");
        site_answers::note(profile, site, "camera", Some(true));
        loaded();
        assert_eq!(got.take(), Some(PERMISSION_GRANT));
        assert!(ask("notifications").is_none(), "nothing to load");
        assert_eq!(got.get(), Some(PERMISSION_PROMPT));
    }

    #[test]
    fn a_permission_query_still_loading_at_exit_is_answered_once() {
        let (profile, site) = ("query-exit-test", "https://query-exit.example");
        site_answers::note(profile, site, "camera", Some(true));
        let got = std::rc::Rc::new(RefCell::new(Vec::new()));
        let seen = got.clone();
        let mut loading = None;
        let reply = move |decision| seen.borrow_mut().push(decision);
        answer_query(profile, site, "camera", reply, |done| loading = Some(done));
        drain_on_exit();
        assert_eq!(*got.borrow(), [PERMISSION_PROMPT]);
        loading.expect("the saved answers are asked for")();
        assert_eq!(got.borrow().len(), 1, "a late load answers nobody twice");
    }

    #[test]
    fn a_frame_of_another_site_cannot_read_the_sites_notification_answer() {
        let (profile, site) = ("frame-query-test", "https://frame-query.example");
        for answer in [Some(true), Some(false)] {
            site_answers::note(profile, site, site_answers::NOTIFICATIONS, answer);
            for name in ["notifications", "push", "screen-wake-lock"] {
                assert_eq!(
                    query_decision(profile, site, name),
                    PERMISSION_PROMPT,
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn saved_answers_decide_without_asking_and_asks_share_one_prompt() {
        let tab = TabId::new("perm-tab");
        let (seen, decide) = recorder();
        let kinds = capture_kinds(0);
        assert!(matches!(
            settle(
                &tab,
                "p",
                "https://a.com",
                kinds.clone(),
                decide(),
                &[Some(false)]
            ),
            Settled::Answered(false)
        ));
        assert!(matches!(
            settle(
                &tab,
                "p",
                "https://a.com",
                kinds.clone(),
                decide(),
                &[Some(true)]
            ),
            Settled::Answered(true)
        ));
        let Settled::Asked(id) =
            settle(&tab, "p", "https://a.com", kinds.clone(), decide(), &[None])
        else {
            panic!("an unanswered request asks");
        };
        assert!(id.starts_with(REQUEST_PREFIX));
        assert!(matches!(
            settle(&tab, "p", "https://a.com", kinds, decide(), &[None]),
            Settled::Joined
        ));
        assert_eq!(*seen.borrow(), vec![false, true]);
        assert!(resolve(&id, true).is_some());
        assert_eq!(*seen.borrow(), vec![false, true, true, true]);
        assert!(resolve(&id, true).is_none());
    }

    #[test]
    fn closing_the_tab_denies_what_it_was_waiting_on() {
        let tab = TabId::new("perm-closing");
        let (seen, decide) = recorder();
        let Settled::Asked(id) = settle(
            &tab,
            "p",
            "https://b.com",
            capture_kinds(2),
            decide(),
            &[None, None],
        ) else {
            panic!("an unanswered request asks");
        };
        let shown = Rc::new(Cell::new(-1));
        let answer = shown.clone();
        assert!(hold_display(&tab, Box::new(move |d| answer.set(d))).is_ok());
        assert_eq!(drop_tab(&tab), vec![id]);
        assert_eq!(*seen.borrow(), vec![false]);
        assert_eq!(shown.get(), DISPLAY_DENY);
        assert!(!answer_display(&tab, Some("screen:1")));
    }

    #[test]
    fn a_lookup_still_loading_when_the_tab_goes_is_denied_and_never_prompts() {
        let tab = TabId::new("perm-lookup-gone");
        let (seen, decide) = recorder();
        let id = with_book(|book| {
            book.next += 1;
            book.asking.insert(
                book.next,
                Asking {
                    tab: tab.clone(),
                    profile: "p".into(),
                    origin: "https://c.com".into(),
                    kinds: capture_kinds(0),
                    decide: decide(),
                },
            );
            book.next
        });
        assert!(drop_tab(&tab).is_empty());
        assert_eq!(*seen.borrow(), vec![false]);
        assert!(with_book(|book| !book.asking.contains_key(&id)));
    }

    #[test]
    fn blocking_a_site_finds_the_tabs_it_granted_capture_to() {
        let tab = TabId::new("perm-capturing");
        let other = TabId::new("perm-capturing-other");
        let (seen, decide) = recorder();
        noting_grants(&tab, "p", "https://cam.com", &capture_kinds(2), decide())(true);
        noting_grants(&other, "p", "https://else.com", &capture_kinds(0), decide())(true);
        noting_grants(&other, "p", "https://cam.com", &capture_kinds(0), decide())(false);
        assert_eq!(*seen.borrow(), vec![true, true, false]);
        assert_eq!(
            blocked_captures("p", "https://cam.com", "camera"),
            vec![tab.clone()]
        );
        assert!(blocked_captures("p", "https://cam.com", "camera").is_empty());
        assert_eq!(
            blocked_captures("p", "https://cam.com", "microphone"),
            vec![tab]
        );
        assert!(blocked_captures("q", "https://else.com", "camera").is_empty());
        drop_tab(&other);
        assert!(blocked_captures("p", "https://else.com", "camera").is_empty());
    }

    #[test]
    fn blocking_in_one_private_window_stops_capture_in_another_of_that_session() {
        let tab = TabId::new("perm-private-capturing");
        let (_, decide) = recorder();
        noting_grants(
            &tab,
            "incognito-w1@p",
            "https://cam.com",
            &capture_kinds(0),
            decide(),
        )(true);
        assert!(blocked_captures("p", "https://cam.com", "camera").is_empty());
        assert!(blocked_captures("incognito-w9@q", "https://cam.com", "camera").is_empty());
        assert_eq!(
            blocked_captures("incognito-w2@p", "https://cam.com", "camera"),
            vec![tab]
        );
    }

    #[test]
    fn draining_on_exit_denies_every_waiting_decision_and_keeps_lookup_ids_unique() {
        std::thread::spawn(|| {
            let tab = TabId::new("perm-exit");
            let (seen, decide) = recorder();
            let Settled::Asked(id) = settle(
                &tab,
                "p",
                "https://exit.com",
                capture_kinds(0),
                decide(),
                &[None],
            ) else {
                panic!("an unanswered request asks");
            };
            let looking_up = with_book(|book| {
                book.next += 1;
                book.asking.insert(
                    book.next,
                    Asking {
                        tab: tab.clone(),
                        profile: "p".into(),
                        origin: "https://exit.com".into(),
                        kinds: capture_kinds(1),
                        decide: decide(),
                    },
                );
                book.next
            });
            let shown = Rc::new(Cell::new(-1));
            let answer = shown.clone();
            assert!(hold_display(&tab, Box::new(move |d| answer.set(d))).is_ok());
            noting_grants(&tab, "p", "https://exit.com", &capture_kinds(0), decide())(true);
            seen.borrow_mut().clear();
            drain_on_exit();
            assert_eq!(*seen.borrow(), vec![false, false]);
            assert_eq!(shown.get(), DISPLAY_DENY);
            assert_eq!(pending_count(), 0);
            assert!(resolve(&id, true).is_none());
            assert!(blocked_captures("p", "https://exit.com", "camera").is_empty());
            assert_eq!(with_book(|book| book.next), looking_up);
            drain_on_exit();
            assert_eq!(seen.borrow().len(), 2);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn display_answers_pick_screen_or_window() {
        assert_eq!(display_decision(Some("screen:2")), DISPLAY_SCREEN);
        assert_eq!(display_decision(Some("window:9")), DISPLAY_WINDOW);
        assert_eq!(display_decision(None), DISPLAY_DENY);
        assert_eq!(
            site_of("HTTPS", "Meet.Example", 443).as_deref(),
            Some("https://meet.example")
        );
        assert_eq!(
            site_of("http", "a.b", 8080).as_deref(),
            Some("http://a.b:8080")
        );
        assert_eq!(site_of("", "a.b", 0), None);
    }
}
