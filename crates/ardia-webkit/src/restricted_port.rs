pub const WEBKIT_ERROR_DOMAIN: &str = "WebKitErrorDomain";
pub const RESTRICTED_PORT: i64 = 103;

const RESTRICTED_PORTS: &[u16] = &[
    0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101,
    102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427,
    465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990,
    993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667,
    6668, 6669, 6679, 6697, 10080,
];

pub fn is_restricted_port(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.port()
                .is_some_and(|port| RESTRICTED_PORTS.contains(&port))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockPage {
    RestrictedPort,
    Strict,
}

struct Pending<N> {
    navigation: N,
    url: String,
    kind: BlockPage,
}

pub struct PendingBlockPages<N> {
    pages: Vec<Pending<N>>,
    fallback_available: bool,
}

impl<N> Default for PendingBlockPages<N> {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            fallback_available: false,
        }
    }
}

impl<N: std::ops::Deref> PendingBlockPages<N> {
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    pub fn sent(&mut self, navigation: N, url: &str, kind: BlockPage) {
        self.pages.push(Pending {
            navigation,
            url: url.to_owned(),
            kind,
        });
        self.fallback_available = true;
    }

    fn matches(&self, navigation: Option<*const N::Target>, url: &str) -> bool {
        match navigation {
            Some(id) => self.pages.iter().any(|p| std::ptr::eq(&*p.navigation, id)),
            None => self.fallback_available && self.pages.last().is_some_and(|p| p.url == url),
        }
    }

    pub fn allows(&mut self, navigation: Option<*const N::Target>, url: &str) -> bool {
        let allowed = self.matches(navigation, url);
        self.fallback_available = false;
        if let Some(id) = navigation
            && let Some(index) = self
                .pages
                .iter()
                .position(|p| std::ptr::eq(&*p.navigation, id))
        {
            self.pages.drain(..index);
        }
        allowed
    }

    pub fn failed(&mut self, navigation: &N::Target) {
        if self
            .pages
            .last()
            .is_some_and(|p| std::ptr::eq(&*p.navigation, navigation))
        {
            self.fallback_available = false;
        }
        self.pages
            .retain(|p| !std::ptr::eq(&*p.navigation, navigation));
    }

    pub fn committed_strict_url(&mut self, navigation: Option<&N::Target>) -> Option<String> {
        let navigation = navigation?;
        let index = self
            .pages
            .iter()
            .position(|p| std::ptr::eq(&*p.navigation, navigation))?;
        let page = self.pages.drain(..=index).next_back()?;
        if self.pages.is_empty() {
            self.fallback_available = false;
        }
        (page.kind == BlockPage::Strict).then_some(page.url)
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.fallback_available = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_page_passes_belong_to_live_navigations() {
        use BlockPage::{RestrictedPort, Strict};

        #[derive(Clone, Copy, Debug)]
        enum Event {
            Send(BlockPage),
            Decide(usize),
            Commit(usize),
            Stop,
            Terminate,
            Fail(usize),
        }

        use Event::*;
        let events = |oldest, newest| {
            [
                Send(RestrictedPort),
                Send(Strict),
                Decide(oldest),
                Decide(newest),
                Decide(5),
                Commit(oldest),
                Commit(newest),
                Commit(5),
                Stop,
                Terminate,
                Fail(oldest),
            ]
        };
        let url = "http://127.0.0.1:1/";
        let strict = "https://blocked.example/";
        let ids = [0u8; 6];
        let choices = events(0, 0).len();
        for sequence in 0..choices.pow(5) {
            let mut remaining = sequence;
            let mut pages = PendingBlockPages::default();
            let mut live = [None; 6];
            for step in 0..5 {
                let oldest = live.iter().position(Option::is_some).unwrap_or(step);
                let newest = live.iter().rposition(Option::is_some).unwrap_or(step);
                let event = events(oldest, newest)[remaining % choices];
                remaining /= choices;
                match event {
                    Send(kind) => {
                        pages.sent(&ids[step], if kind == Strict { strict } else { url }, kind);
                        live[step] = Some(kind);
                    }
                    Decide(id) => {
                        let target = if live[id] == Some(Strict) {
                            strict
                        } else {
                            url
                        };
                        assert_eq!(pages.allows(Some(&ids[id]), target), live[id].is_some());
                        if live[id].is_some() {
                            live[..id].fill(None);
                        }
                    }
                    Commit(id) => {
                        let strict_url = pages.committed_strict_url(Some(&ids[id]));
                        assert_eq!(
                            strict_url.as_deref(),
                            (live[id] == Some(Strict)).then_some(strict)
                        );
                        if live[id].is_some() {
                            live[..=id].fill(None);
                        }
                    }
                    Stop => {}
                    Terminate => {
                        pages.clear();
                        live.fill(None);
                    }
                    Fail(id) => {
                        pages.failed(&ids[id]);
                        live[id] = None;
                    }
                }
                assert_eq!(
                    pages.is_empty(),
                    live.iter().all(Option::is_none),
                    "{sequence} {event:?}"
                );
                for (id, expected) in live.iter().enumerate() {
                    assert_eq!(
                        pages.matches(Some(&ids[id]), url),
                        expected.is_some(),
                        "{sequence} {event:?} {id}"
                    );
                }
            }
        }

        for burst in [1, 8, 9, 20, 64] {
            let loads = [0u8; 256];
            let mut pages = PendingBlockPages::default();
            let mut decisions = std::collections::VecDeque::new();
            let mut next = 0;
            for _ in 0..burst {
                pages.sent(&loads[next], url, RestrictedPort);
                decisions.push_back(next);
                next += 1;
            }
            let mut allowed = 0;
            while let Some(load) = decisions.pop_front() {
                if pages.allows(Some(&loads[load]), url) {
                    allowed += 1;
                } else {
                    assert!(next < loads.len(), "burst {burst} never settles");
                    pages.sent(&loads[next], url, RestrictedPort);
                    decisions.push_back(next);
                    next += 1;
                }
            }
            assert_eq!(allowed, burst, "burst {burst}");
            assert_eq!(next, burst, "burst {burst}");
            assert!(pages.matches(Some(&loads[burst - 1]), url));
            assert_eq!(pages.committed_strict_url(Some(&loads[burst - 1])), None);
            assert!(pages.is_empty());
        }

        let mut pages = PendingBlockPages::default();
        pages.sent(&ids[0], url, RestrictedPort);
        assert_eq!(pages.committed_strict_url(Some(&ids[5])), None);
        assert_eq!(pages.committed_strict_url(None), None);
        assert!(pages.allows(None, url));
        assert!(!pages.allows(None, url));
        pages.sent(&ids[1], strict, Strict);
        assert!(!pages.allows(None, url));
        assert!(pages.allows(Some(&ids[1]), strict));
        assert_eq!(
            pages.committed_strict_url(Some(&ids[1])).as_deref(),
            Some(strict)
        );
        assert!(pages.is_empty());
    }
}
