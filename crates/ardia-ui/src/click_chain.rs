use std::cell::RefCell;

use gpui::{ClickEvent, MouseDownEvent, Window, WindowId};

#[derive(Default)]
struct Press {
    serial: u64,
    targets: Vec<(WindowId, String, usize)>,
}

impl Press {
    fn clicks(&self, window: WindowId, target: &str) -> Option<usize> {
        self.targets
            .iter()
            .find(|(at, name, _)| *at == window && name == target)
            .map(|(_, _, clicks)| *clicks)
    }
}

#[derive(Default)]
pub(crate) struct Chain {
    previous: Press,
    current: Press,
}

impl Chain {
    pub(crate) fn count(
        &mut self,
        serial: u64,
        window: WindowId,
        target: &str,
        raw: usize,
    ) -> usize {
        self.turn_to(serial);
        if let Some(clicks) = self.current.clicks(window, target) {
            return clicks;
        }
        let continued = self
            .previous
            .clicks(window, target)
            .filter(|_| raw > 1 && self.previous.serial.wrapping_add(1) == serial);
        let clicks = continued.map_or(1, |before| (before + 1).min(raw));
        self.current
            .targets
            .push((window, target.to_owned(), clicks));
        clicks
    }

    fn turn_to(&mut self, serial: u64) {
        if self.current.serial == serial {
            return;
        }
        let current = std::mem::take(&mut self.current);
        self.previous = if current.serial.wrapping_add(1) == serial {
            current
        } else {
            Press::default()
        };
        self.current.serial = serial;
    }
}

thread_local! {
    static CHAIN: RefCell<Chain> = RefCell::default();
}

fn counted(target: &str, raw: usize, window: &Window) -> usize {
    let serial = window.mouse_down_serial();
    let id = window.window_handle().window_id();
    CHAIN.with(|chain| chain.borrow_mut().count(serial, id, target, raw))
}

pub(crate) fn tab_target(tab: &ardia_state::tabs::Tab) -> String {
    format!("tab-clicks:{}", tab.pin_key())
}

pub fn down(target: &str, event: &MouseDownEvent, window: &Window) -> usize {
    counted(target, event.click_count, window)
}

pub fn click(target: &str, event: &ClickEvent, window: &Window) -> usize {
    match event {
        ClickEvent::Mouse(mouse) => counted(target, mouse.down.click_count, window),
        ClickEvent::Keyboard(_) | ClickEvent::Touch(_) => event.click_count(),
    }
}

#[cfg(test)]
mod tests {
    use super::Chain;
    use gpui::WindowId;

    fn window(raw: u64) -> WindowId {
        WindowId::from(raw)
    }

    #[test]
    fn a_double_click_on_one_target_counts_two() {
        let mut chain = Chain::default();
        assert_eq!(chain.count(1, window(1), "row:a", 1), 1);
        assert_eq!(chain.count(2, window(1), "row:a", 2), 2);
        assert_eq!(chain.count(3, window(1), "row:a", 3), 3);
    }

    #[test]
    fn a_second_press_on_another_target_starts_over() {
        let mut chain = Chain::default();
        assert_eq!(chain.count(1, window(1), "row:a", 1), 1);
        assert_eq!(chain.count(2, window(1), "row:b", 2), 1);
        assert_eq!(chain.count(3, window(1), "row:b", 3), 2);
    }

    #[test]
    fn a_press_no_target_counted_breaks_the_chain() {
        let mut chain = Chain::default();
        assert_eq!(chain.count(1, window(1), "row:a", 1), 1);
        assert_eq!(chain.count(3, window(1), "row:a", 2), 1);
    }

    #[test]
    fn the_same_target_in_another_window_starts_over() {
        let mut chain = Chain::default();
        assert_eq!(chain.count(1, window(1), "row:a", 1), 1);
        assert_eq!(chain.count(2, window(2), "row:a", 2), 1);
    }

    #[test]
    fn a_press_counted_twice_keeps_one_answer() {
        let mut chain = Chain::default();
        assert_eq!(chain.count(1, window(1), "row:a", 1), 1);
        assert_eq!(chain.count(2, window(1), "row:a", 2), 2);
        assert_eq!(chain.count(2, window(1), "row:a", 2), 2);
        assert_eq!(chain.count(3, window(1), "row:a", 1), 1);
    }

    #[test]
    fn nested_targets_each_keep_their_own_chain() {
        let mut chain = Chain::default();
        assert_eq!(chain.count(1, window(1), "child", 1), 1);
        assert_eq!(chain.count(1, window(1), "parent", 1), 1);
        assert_eq!(chain.count(2, window(1), "child", 2), 2);
        assert_eq!(chain.count(2, window(1), "parent", 2), 2);
    }

    #[test]
    fn a_fresh_press_the_platform_counts_once_never_continues() {
        let mut chain = Chain::default();
        assert_eq!(chain.count(1, window(1), "row:a", 1), 1);
        assert_eq!(chain.count(2, window(1), "row:a", 1), 1);
    }

    #[test]
    fn the_serial_wrapping_keeps_the_chain() {
        let mut chain = Chain::default();
        assert_eq!(chain.count(u64::MAX, window(1), "row:a", 1), 1);
        assert_eq!(chain.count(0, window(1), "row:a", 2), 2);
    }
}
