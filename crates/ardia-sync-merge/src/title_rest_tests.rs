use super::*;
use serde_json::json;

const STEP: Millis = TITLE_REST_MS / 2;

#[derive(Clone, Copy, Debug)]
enum Happens {
    ATitle(usize),
    BTitle(usize),
    OtherPage,
    OtherOrder,
    TimePasses,
    ClockGoesBack,
}

const EVENTS: [Happens; 8] = [
    Happens::ATitle(0),
    Happens::ATitle(1),
    Happens::ATitle(2),
    Happens::BTitle(1),
    Happens::OtherPage,
    Happens::OtherOrder,
    Happens::TimePasses,
    Happens::ClockGoesBack,
];

#[derive(Clone, Default)]
struct Computer {
    titles: [usize; 2],
    page: usize,
    swapped: bool,
    told: Option<Value>,
    rest: TitleRest,
    now: Millis,
    titled_at: [Option<Millis>; 2],
}

impl Computer {
    fn list(&self) -> Value {
        let mut tabs = vec![
            json!({ "u": format!("a{}", self.page), "t": self.titles[0] }),
            json!({ "u": "b", "t": self.titles[1] }),
        ];
        if self.swapped {
            tabs.reverse();
        }
        json!({ "n": "Mac", "tabs": tabs })
    }

    fn does(&mut self, what: Happens) {
        match what {
            Happens::ATitle(title) => self.titles[0] = title,
            Happens::BTitle(title) => self.titles[1] = title,
            Happens::OtherPage => {
                self.page = 1 - self.page;
                self.titled_at[0] = None;
            }
            Happens::OtherOrder => self.swapped = !self.swapped,
            Happens::TimePasses => self.now += STEP,
            Happens::ClockGoesBack => self.now -= 3 * STEP,
        }
    }

    fn syncs(&mut self, case: &dyn Fn() -> String) {
        let here = self.list();
        let mut list = here.clone();
        let sends = self.rest.hold(&mut list, self.told.as_ref(), self.now);
        let shown = |list: &Value, url: &str| {
            let mut tabs = list["tabs"].as_array().into_iter().flatten();
            tabs.find(|tab| tab["u"] == url).map(|tab| tab["t"].clone())
        };
        let urls = [format!("a{}", self.page), "b".to_owned()];
        let told = self.told.clone().unwrap_or_default();
        let order = |list: &Value| -> Vec<String> {
            let tabs = list["tabs"].as_array().into_iter().flatten();
            tabs.map(|tab| tab["u"].to_string()).collect()
        };
        let same_pages = order(&told) == order(&here);
        let new = [0, 1].map(|n| same_pages && shown(&told, &urls[n]) != shown(&here, &urls[n]));
        let rested = |n: usize| {
            let at = self.titled_at[n];
            at.is_none_or(|at| self.now < at || self.now - at >= TITLE_REST_MS)
        };
        let may_go = !same_pages || (0..2).any(|n| new[n] && rested(n));
        let expected = if may_go { &here } else { &told };
        assert_eq!(&list, expected, "{}", case());
        assert_eq!(self.rest.waits(), list != here, "{}", case());
        if list != told {
            for n in (0..2).filter(|n| new[*n]) {
                self.titled_at[n] = Some(self.now);
            }
            self.told = Some(list);
            self.rest.sent(sends, self.now);
        } else if self.rest.waits() {
            let mut later = self.clone();
            let mut list = here.clone();
            let ten_minutes_on = later.now + TITLE_REST_MS;
            later.rest.hold(&mut list, Some(&told), ten_minutes_on);
            assert_eq!(list, here, "{}: a title never goes out", case());
        }
    }
}

fn after(computer: &Computer, path: &mut Vec<Happens>, left: usize) -> usize {
    if left == 0 {
        return 1;
    }
    let mut tried = 0;
    for what in EVENTS {
        path.push(what);
        let mut next = computer.clone();
        next.does(what);
        next.syncs(&|| format!("{path:?}"));
        tried += after(&next, path, left - 1);
        path.pop();
    }
    tried
}

#[test]
fn pages_go_out_at_once_and_the_title_of_one_at_most_every_ten_minutes_in_any_order() {
    let mut computer = Computer::default();
    computer.syncs(&|| "first".to_owned());
    assert_eq!(after(&computer, &mut Vec::new(), 6), EVENTS.len().pow(6));
}

#[test]
fn a_page_whose_title_keeps_changing_does_not_hold_back_the_title_of_another() {
    let list = |a: usize, b: &str| {
        let tabs = json!([{ "u": "a", "t": a }, { "u": "b", "t": b }]);
        json!({ "n": "Mac", "tabs": tabs })
    };
    let mut rest = TitleRest::default();
    let sent = rest.hold(&mut list(1, ""), Some(&list(0, "")), 0);
    assert_eq!(sent, [("a".to_owned(), 1)]);
    rest.sent(sent, 0);
    let mut here = list(2, "");
    rest.hold(&mut here, Some(&list(1, "")), 1);
    assert_eq!((here, rest.waits()), (list(1, ""), true));
    let mut here = list(3, "Loaded");
    let sent = rest.hold(&mut here, Some(&list(1, "")), 2);
    assert_eq!((here, rest.waits()), (list(3, "Loaded"), false));
    assert_eq!(sent, ["a", "b"].map(|url| (url.to_owned(), 1)));
}

#[test]
fn two_tabs_with_one_page_each_have_their_own_wait() {
    let list = |first: &str, second: &str| {
        let tabs = json!([{ "u": "a", "t": first }, { "u": "a", "t": second }]);
        json!({ "n": "Mac", "tabs": tabs })
    };
    let mut rest = TitleRest::default();
    let mut look = |mut here: Value, told: &Value, now: Millis| {
        let titles = rest.hold(&mut here, Some(told), now);
        if here != *told {
            rest.sent(titles, now);
        }
        here
    };
    let told = look(list("1", "x"), &list("0", "x"), 0);
    assert_eq!(told, list("1", "x"));
    let told = look(list("2", "x"), &told, 1);
    assert_eq!(told, list("1", "x"), "the first tab's title rests");
    let told = look(list("2", "y"), &told, 2);
    assert_eq!(
        told,
        list("2", "y"),
        "the second one's never went out alone"
    );
    let told = look(list("3", "z"), &told, 3);
    assert_eq!(told, list("2", "y"), "now both rest");
}

#[test]
fn a_new_name_of_the_computer_goes_out_at_once() {
    let list = |name: &str, title: &str| json!({ "n": name, "tabs": [{ "u": "a", "t": title }] });
    let mut rest = TitleRest::default();
    rest.sent(vec![("a".to_owned(), 1)], 0);
    let mut here = list("New", "2");
    assert!(rest.hold(&mut here, Some(&list("Old", "1")), 1).is_empty());
    assert_eq!(here, list("New", "2"));
}
