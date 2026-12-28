use std::cell::Cell;
use std::rc::Rc;

use gpui::{Pixels, ScrollHandle};

use crate::scale::px;

#[derive(Clone, Default)]
pub(crate) struct MenuScroll {
    pub(crate) rows: ScrollHandle,
    row_height: Rc<Cell<Pixels>>,
    scrolled_away: Rc<Cell<bool>>,
}

impl MenuScroll {
    fn drawn(&self, row: usize) -> Option<(Pixels, Pixels)> {
        let (row, offset) = (self.rows.bounds_for_item(row)?, self.rows.offset().y);
        Some((row.top() + offset, row.bottom() + offset))
    }

    fn fits(&self, (top, bottom): (Pixels, Pixels), room: Pixels) -> bool {
        let list = self.rows.bounds().top();
        top + gpui::px(1.) >= list && bottom <= list + room + gpui::px(0.5)
    }

    pub(crate) fn show_row(&self, row: usize) {
        self.scrolled_away.set(false);
        self.rows.scroll_to_item(row);
    }

    pub(super) fn follow(&self, row: usize, room: Pixels) {
        let row_height = px(ardia_theme::layout::panel::ROW_HEIGHT);
        let rescaled = self.row_height.replace(row_height) != row_height;
        let place = self.drawn(row).filter(|_| !rescaled);
        let fits = |room| place.is_some_and(|place| self.fits(place, room));
        if fits(self.rows.bounds().size.height) {
            self.scrolled_away.set(false);
        }
        if !fits(room) && !self.scrolled_away.get() {
            self.rows.scroll_to_item(row);
        }
    }

    pub(super) fn scrolled_by_hand(&self, row: usize) {
        let room = self.rows.bounds().size.height;
        let offset = self.rows.offset().y;
        let settling = offset.clamp(-self.rows.max_offset().y, gpui::px(0.)) - offset;
        let away = self
            .drawn(row)
            .is_some_and(|(top, bottom)| !self.fits((top + settling, bottom + settling), room));
        self.scrolled_away.set(away);
    }
}
