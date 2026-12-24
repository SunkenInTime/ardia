use gpui::{Context, Window};

use crate::sidebar::edge_peek::{PointerWatch, reveal_band};
use crate::window::browser_window::BrowserWindowView;

impl BrowserWindowView {
    fn outside_the_peek(&self, x: f32, y: f32) -> bool {
        self.layout.is_some_and(|layout| {
            !layout.peek.is_some_and(|rect| rect.contains(x, y))
                && !layout.resize.is_some_and(|rect| rect.contains(x, y))
        })
    }

    pub(crate) fn sidebar_peek_press_away(&mut self, [x, y]: [f32; 2], window: &Window) {
        self.sidebar_edge.empty.pressed_away =
            self.outside_the_peek(x, y) && !self.sidebar_peek_in_use(window);
    }

    pub(crate) fn sidebar_peek_press_away_ended(
        &mut self,
        [x, y]: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pressed_away = std::mem::take(&mut self.sidebar_edge.empty.pressed_away);
        let Some(layout) = self.layout else { return };
        if !pressed_away
            || !self.sidebar_edge.empty.shown
            || !self.sidebar_edge.peek.gate.is_out()
            || !self.outside_the_peek(x, y)
        {
            return;
        }
        let strip = PointerWatch {
            holding: false,
            band: reveal_band(false),
            hold_width: 0.0,
            trailing: layout.trailing,
            width: layout.width,
            height: layout.height,
        };
        self.sidebar_edge.empty.shown = false;
        self.sidebar_edge.empty.by_hand();
        self.sidebar_edge.timer = None;
        self.sidebar_edge.peek.dismissed(strip.over(x, y));
        self.ui.edge = false;
        self.ui.peek_hover = false;
        self.ui.url_hover = false;
        self.ui.url_buttons_hover = false;
        self.update_peek(window, cx);
    }
}
