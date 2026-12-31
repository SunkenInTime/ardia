use gpui_util::ResultExt as _;
use x11rb::{
    connection::Connection as _,
    protocol::xproto::{self, ConnectionExt as _},
};

use super::{KEYS_FOLLOW_POINTER, X11NativeViews};
use crate::fast::x11_borrowed_keys::{Cause, Holder, Step};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AskedAt {
    LastAnnouncedMove,
    Now,
}

trait RetiringKeys {
    type Error;

    fn are_inside(&mut self) -> Result<bool, Self::Error>;
    fn have_an_announced_move(&self) -> bool;
    fn move_out(&mut self, at: AskedAt);
}

fn hand_over<K: RetiringKeys>(keys: &mut K) -> Result<bool, K::Error> {
    if !keys.are_inside()? {
        return Ok(false);
    }
    if keys.have_an_announced_move() {
        keys.move_out(AskedAt::LastAnnouncedMove);
        if !keys.are_inside()? {
            return Ok(true);
        }
    }
    keys.move_out(AskedAt::Now);
    Ok(true)
}

struct PageKeys<'a> {
    views: &'a X11NativeViews,
    seen_inside: &'a [xproto::Window],
    container: xproto::Window,
    target: xproto::Window,
}

impl RetiringKeys for PageKeys<'_> {
    type Error = anyhow::Error;

    fn are_inside(&mut self) -> anyhow::Result<bool> {
        let focus = self.views.xcb.get_input_focus()?.reply()?.focus;
        Ok(self.seen_inside.contains(&focus)
            || self.views.ancestors(focus).contains(&self.container))
    }

    fn have_an_announced_move(&self) -> bool {
        self.views.focus_moved_at.get() != x11rb::CURRENT_TIME
    }

    fn move_out(&mut self, at: AskedAt) {
        let time = match at {
            AskedAt::LastAnnouncedMove => self.views.focus_moved_at.get(),
            AskedAt::Now => x11rb::CURRENT_TIME,
        };
        self.views.move_focus(self.target, time);
    }
}

impl X11NativeViews {
    pub(super) fn keep_keys_from_leaving_with(&self, container: xproto::Window) {
        let path = self.input_focus_ancestors();
        let Some(end) = path.iter().position(|&window| window == container) else {
            return;
        };
        let (borrowed, step) = self.next_step(Cause::FieldClosed, Holder::Ardia);
        let target = if step == Step::GiveBack {
            KEYS_FOLLOW_POINTER
        } else {
            self.key_window_or_parent()
        };
        let moved = self
            .hand_over_under_grab(PageKeys {
                views: self,
                seen_inside: &path[..=end],
                container,
                target,
            })
            .log_err();
        self.xcb.flush().log_err();
        if moved == Some(true) {
            self.borrows_keys.set(borrowed);
            self.note_view_with_keys(None);
        }
    }

    fn hand_over_under_grab(&self, mut keys: PageKeys) -> anyhow::Result<bool> {
        let _grab = x11rb::wrapper::GrabServer::grab(self.xcb.as_ref())?;
        hand_over(&mut keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashSet, convert::Infallible};

    const LAST_TICK: u8 = 4;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Place {
        Page,
        ChildOfThePage,
        Container,
        Target,
        OtherPage,
        OtherApp,
        Dialog,
    }

    impl Place {
        fn is_inside(self) -> bool {
            matches!(self, Self::Page | Self::ChildOfThePage | Self::Container)
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct Server {
        focus: Place,
        changed_at: u8,
        clock: u8,
        announced_at: Option<u8>,
        page_alive: bool,
    }

    impl Server {
        fn accepts(self, time: u8) -> bool {
            self.changed_at <= time && time <= self.clock
        }

        fn focus_moves(&mut self, to: Place, time: u8) {
            if self.accepts(time) {
                self.focus = to;
                self.changed_at = time;
            }
        }

        fn page_took_the_keys_unannounced(self) -> bool {
            self.announced_at
                .is_none_or(|announced| self.changed_at > announced)
        }
    }

    #[derive(Debug)]
    struct Handover {
        server: Server,
        asked: Vec<AskedAt>,
    }

    impl RetiringKeys for Handover {
        type Error = Infallible;

        fn are_inside(&mut self) -> Result<bool, Infallible> {
            Ok(self.server.focus.is_inside())
        }

        fn have_an_announced_move(&self) -> bool {
            self.server.announced_at.is_some()
        }

        fn move_out(&mut self, at: AskedAt) {
            self.asked.push(at);
            let time = match at {
                AskedAt::LastAnnouncedMove => self.server.announced_at.unwrap(),
                AskedAt::Now => self.server.clock,
            };
            self.server.focus_moves(Place::Target, time);
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Event {
        TimePasses,
        ArdiaHearsOfAMove,
        PageIsDestroyed,
        FocusMoves(Place, u8),
    }

    fn events(server: Server) -> Vec<Event> {
        let mut events = vec![
            Event::TimePasses,
            Event::ArdiaHearsOfAMove,
            Event::PageIsDestroyed,
        ];
        for time in 0..=server.clock {
            for place in [Place::OtherPage, Place::OtherApp, Place::Dialog] {
                events.push(Event::FocusMoves(place, time));
            }
            if server.page_alive {
                events.push(Event::FocusMoves(Place::Page, time));
                events.push(Event::FocusMoves(Place::ChildOfThePage, time));
            }
        }
        events
    }

    fn after(mut server: Server, event: Event) -> Server {
        match event {
            Event::TimePasses => server.clock = LAST_TICK.min(server.clock + 1),
            Event::ArdiaHearsOfAMove => server.announced_at = Some(server.clock),
            Event::PageIsDestroyed => {
                server.page_alive = false;
                if server.focus.is_inside() {
                    server.focus = Place::Container;
                }
            }
            Event::FocusMoves(place, time) => server.focus_moves(place, time),
        }
        server
    }

    fn check(before: Server) {
        let mut handover = Handover {
            server: before,
            asked: Vec::new(),
        };
        let Ok(moved) = hand_over(&mut handover);
        let Handover { server: end, asked } = handover;
        let told = format!("{before:?} {asked:?} {end:?}");
        if !before.focus.is_inside() {
            assert!(!moved, "reports a move it didn't make: {told}");
            assert!(asked.is_empty(), "asks for keys others hold: {told}");
            assert_eq!(before, end, "changes what others hold");
            return;
        }
        assert!(moved, "keeps quiet about a move: {told}");
        assert_eq!(end.focus, Place::Target, "keys leave with the page: {told}");
        let unannounced = before.page_took_the_keys_unannounced();
        assert_eq!(
            asked.contains(&AskedAt::Now),
            unannounced,
            "uses the current time only where the announced one can't work: {told}"
        );
        for asked_at in 0..=before.clock {
            assert!(
                before.accepts(asked_at) || !end.accepts(asked_at),
                "a request that was too old at {asked_at} counts again: {told}"
            );
            let newer_than_ardias_last_move = before
                .announced_at
                .is_some_and(|announced| asked_at >= announced);
            assert!(
                unannounced || !newer_than_ardias_last_move || end.accepts(asked_at),
                "a dialog that asked at {asked_at} loses its turn: {told}"
            );
        }
    }

    #[test]
    fn keys_leave_a_retiring_page_and_nobody_else_in_every_order_of_events() {
        let mut open = vec![Server {
            focus: Place::Page,
            changed_at: 0,
            clock: 0,
            announced_at: None,
            page_alive: true,
        }];
        let mut seen: HashSet<Server> = open.iter().copied().collect();
        while let Some(server) = open.pop() {
            check(server);
            for event in events(server) {
                let next = after(server, event);
                if seen.insert(next) {
                    open.push(next);
                }
            }
        }
        let inside = seen
            .iter()
            .filter(|server| server.focus.is_inside())
            .count();
        assert_eq!(
            (inside, seen.len() - inside),
            (210, 420),
            "every state with the keys inside the page and outside it is reached"
        );
    }
}
