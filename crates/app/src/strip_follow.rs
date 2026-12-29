use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use engine::EngineTabId;
use state::{TabId, WindowId};

pub const BOUNCE_WINDOW: Duration = Duration::from_secs(2);
pub const ECHO_WINDOW: Duration = Duration::from_secs(2);
pub const AWAIT_WINDOW: Duration = Duration::from_millis(250);
const MAX_ECHOES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Activate,
    Insert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judged {
    Back {
        trigger: Trigger,
        picture_in_picture: bool,
    },
    Elsewhere,
}

#[derive(Clone, Debug)]
struct Switch {
    from: TabId,
    to: TabId,
    at: Instant,
    consent: Option<telemetry::consent::Consent>,
}

#[derive(Default)]
pub struct StripFollow {
    echoes: HashMap<WindowId, VecDeque<(EngineTabId, Instant)>>,
    switches: HashMap<WindowId, Switch>,
    clicks: HashMap<WindowId, (TabId, TabId, Instant)>,
    inserted: VecDeque<(EngineTabId, Instant)>,
    closing_shown: HashMap<WindowId, Instant>,
}

impl StripFollow {
    pub fn awaiting_echo(&mut self, window: &WindowId, now: Instant) -> bool {
        let Some(queue) = self.echoes.get_mut(window) else {
            return false;
        };
        queue.retain(|(_, at)| now.saturating_duration_since(*at) <= ECHO_WINDOW);
        if queue.is_empty() {
            self.echoes.remove(window);
            return false;
        }
        queue
            .iter()
            .any(|(_, at)| now.saturating_duration_since(*at) <= AWAIT_WINDOW)
    }

    pub fn shown_tab_closing(&mut self, window: &WindowId, now: Instant) {
        self.clicks.remove(window);
        self.closing_shown.insert(window.clone(), now);
    }

    pub fn closing_shown(&mut self, window: &WindowId, now: Instant) -> bool {
        match self.closing_shown.get(window) {
            Some(at) if now.saturating_duration_since(*at) <= ECHO_WINDOW => true,
            Some(_) => {
                self.closing_shown.remove(window);
                false
            }
            None => false,
        }
    }

    pub fn inserted(&mut self, tab: EngineTabId, now: Instant) {
        self.inserted
            .retain(|(_, at)| now.saturating_duration_since(*at) <= ECHO_WINDOW);
        if self.inserted.len() >= MAX_ECHOES {
            self.inserted.pop_front();
        }
        self.inserted.push_back((tab, now));
    }

    pub fn take_inserted(&mut self, tab: EngineTabId, now: Instant) -> bool {
        self.inserted
            .retain(|(_, at)| now.saturating_duration_since(*at) <= ECHO_WINDOW);
        let Some(at) = self.inserted.iter().position(|(t, _)| *t == tab) else {
            return false;
        };
        self.inserted.remove(at);
        true
    }

    pub fn sent(&mut self, window: &WindowId, tab: EngineTabId, now: Instant) {
        let queue = self.echoes.entry(window.clone()).or_default();
        queue.retain(|(_, at)| now.saturating_duration_since(*at) <= ECHO_WINDOW);
        if queue.len() >= MAX_ECHOES {
            queue.pop_front();
        }
        queue.push_back((tab, now));
    }

    #[cfg(test)]
    pub fn pending_echoes(&self, window: &WindowId) -> usize {
        self.echoes.get(window).map_or(0, VecDeque::len)
    }

    pub fn is_echo(&mut self, window: &WindowId, tab: EngineTabId, now: Instant) -> bool {
        let Some(queue) = self.echoes.get_mut(window) else {
            return false;
        };
        queue.retain(|(_, at)| now.saturating_duration_since(*at) <= ECHO_WINDOW);
        let Some(at) = queue.iter().position(|(sent, _)| *sent == tab) else {
            return false;
        };
        queue.drain(..=at);
        if queue.is_empty() {
            self.echoes.remove(window);
        }
        self.closing_shown.remove(window);
        true
    }

    pub fn clicked(&mut self, window: &WindowId, from: &TabId, to: &TabId, now: Instant) {
        self.clicks
            .insert(window.clone(), (from.clone(), to.clone(), now));
    }

    pub fn undoes_click(
        &mut self,
        window: &WindowId,
        shown: &TabId,
        chosen: &TabId,
        now: Instant,
    ) -> bool {
        let Some((left, clicked, at)) = self.clicks.get(window) else {
            return false;
        };
        if left == chosen && clicked == shown && now.saturating_duration_since(*at) <= AWAIT_WINDOW
        {
            return true;
        }
        self.clicks.remove(window);
        false
    }

    pub fn switched(&mut self, window: &WindowId, from: Option<TabId>, to: TabId, now: Instant) {
        match from.filter(|from| *from != to) {
            Some(from) => {
                let consent = telemetry::counts::consent_in_scope();
                self.switches.insert(
                    window.clone(),
                    Switch {
                        from,
                        to,
                        at: now,
                        consent,
                    },
                );
            }
            None => {
                self.switches.remove(window);
            }
        }
    }

    pub fn judge(
        &mut self,
        window: &WindowId,
        from: &TabId,
        to: &TabId,
        now: Instant,
        trigger: Trigger,
        picture_in_picture: impl FnOnce(&TabId) -> bool,
    ) -> Option<Bounce> {
        let last = self.switches.remove(window)?;
        if *from != last.to || now.saturating_duration_since(last.at) > BOUNCE_WINDOW {
            return None;
        }
        let judged = if *to == last.from {
            Judged::Back {
                trigger,
                picture_in_picture: picture_in_picture(to),
            }
        } else {
            Judged::Elsewhere
        };
        Some(Bounce {
            judged,
            consent: last.consent,
        })
    }

    pub fn forget(&mut self, window: &WindowId) {
        self.echoes.remove(window);
        self.switches.remove(window);
        self.clicks.remove(window);
        self.closing_shown.remove(window);
    }

    #[cfg(test)]
    pub fn kept(&self) -> (usize, usize) {
        (
            self.echoes.len(),
            self.switches.len() + self.clicks.len() + self.closing_shown.len(),
        )
    }
}

pub struct Bounce {
    pub judged: Judged,
    consent: Option<telemetry::consent::Consent>,
}

impl Bounce {
    pub fn count(&self) {
        let count = |field| telemetry::counts::add_for(self.consent.as_ref(), field, 1);
        match self.judged {
            Judged::Elsewhere => count("strip_bounces_elsewhere"),
            Judged::Back {
                trigger,
                picture_in_picture,
            } => {
                count("strip_bounces_back");
                count(match trigger {
                    Trigger::Activate => "strip_bounces_back_activate",
                    Trigger::Insert => "strip_bounces_back_insert",
                });
                if picture_in_picture {
                    count("strip_bounces_back_pip");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(n: u64) -> EngineTabId {
        EngineTabId::from_raw(n).expect("a nonzero id")
    }

    #[test]
    fn every_activation_the_app_sent_is_an_echo_even_when_two_arrive_late() {
        let w = WindowId::new("w");
        let now = Instant::now();
        let mut f = StripFollow::default();
        f.sent(&w, tab(1), now);
        f.sent(&w, tab(2), now);
        assert!(
            f.is_echo(&w, tab(1), now),
            "the first switch comes back after the second was sent"
        );
        assert!(f.is_echo(&w, tab(2), now));
        assert!(
            !f.is_echo(&w, tab(3), now),
            "a tab the app never asked for is Chromium's own"
        );
        assert_eq!(f.kept(), (0, 0));
    }

    #[test]
    fn a_switch_the_app_sent_is_awaited_until_its_echo() {
        let w = WindowId::new("w");
        let now = Instant::now();
        let mut f = StripFollow::default();
        assert!(!f.awaiting_echo(&w, now));
        f.sent(&w, tab(2), now);
        assert!(
            f.awaiting_echo(&w, now),
            "an older Chromium event must not undo it"
        );
        assert!(f.is_echo(&w, tab(2), now));
        assert!(!f.awaiting_echo(&w, now));
        f.sent(&w, tab(3), now);
        assert!(
            !f.awaiting_echo(&w, now + AWAIT_WINDOW + Duration::from_millis(1)),
            "a switch to a tab already active in its strip sends no echo; it stops holding Chromium's choices"
        );
        assert!(f.is_echo(&w, tab(3), now + AWAIT_WINDOW + Duration::from_millis(1)));
        assert_eq!(f.kept(), (0, 0));
    }

    #[test]
    fn closing_the_shown_tab_holds_chromiums_pick_until_the_apps_own_echo() {
        let w = WindowId::new("w");
        let now = Instant::now();
        let mut f = StripFollow::default();
        f.shown_tab_closing(&w, now);
        f.sent(&w, tab(1), now);
        assert!(
            f.closing_shown(&w, now),
            "Chromium's successor arrives first"
        );
        assert!(f.is_echo(&w, tab(1), now));
        assert!(!f.closing_shown(&w, now), "Ardia's own pick landed");
        f.shown_tab_closing(&w, now);
        assert!(!f.closing_shown(&w, now + ECHO_WINDOW + Duration::from_millis(1)));
        assert_eq!(f.kept(), (0, 0));
    }

    #[test]
    fn an_echo_that_never_came_does_not_hide_a_later_choice_for_long() {
        let w = WindowId::new("w");
        let now = Instant::now();
        let mut f = StripFollow::default();
        f.sent(&w, tab(1), now);
        assert!(!f.is_echo(&w, tab(1), now + ECHO_WINDOW + Duration::from_millis(1)));
    }

    #[test]
    fn a_later_echo_clears_the_ones_before_it() {
        let w = WindowId::new("w");
        let now = Instant::now();
        let mut f = StripFollow::default();
        f.sent(&w, tab(1), now);
        f.sent(&w, tab(2), now);
        assert!(f.is_echo(&w, tab(2), now));
        assert!(
            !f.is_echo(&w, tab(1), now),
            "tab 1's echo was skipped, so tab 1 now is Chromium's"
        );
    }

    #[test]
    fn chromium_selecting_the_tab_just_left_within_two_seconds_is_a_bounce_back() {
        let w = WindowId::new("w");
        let (a, b, c) = (TabId::new("a"), TabId::new("b"), TabId::new("c"));
        let now = Instant::now();
        let mut f = StripFollow::default();
        f.switched(&w, Some(a.clone()), b.clone(), now);
        let back = f
            .judge(
                &w,
                &b,
                &a,
                now + Duration::from_millis(300),
                Trigger::Activate,
                |_| true,
            )
            .map(|b| b.judged);
        assert_eq!(
            back,
            Some(Judged::Back {
                trigger: Trigger::Activate,
                picture_in_picture: true
            })
        );
        f.switched(&w, Some(a.clone()), b.clone(), now);
        assert_eq!(
            f.judge(&w, &b, &c, now, Trigger::Insert, |_| false)
                .map(|b| b.judged),
            Some(Judged::Elsewhere)
        );
        f.switched(&w, Some(a.clone()), b.clone(), now);
        assert_eq!(
            f.judge(
                &w,
                &b,
                &a,
                now + BOUNCE_WINDOW + Duration::from_millis(1),
                Trigger::Activate,
                |_| false
            )
            .map(|b| b.judged),
            None,
            "too late to be a bounce"
        );
        f.switched(&w, Some(a.clone()), b.clone(), now);
        assert_eq!(
            f.judge(&w, &c, &a, now, Trigger::Activate, |_| false)
                .map(|b| b.judged),
            None,
            "the app's selection moved on since"
        );
        assert_eq!(f.kept(), (0, 0));
    }
}
