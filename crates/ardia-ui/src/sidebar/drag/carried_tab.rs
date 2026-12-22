use ardia_state::WindowId;

use super::*;
use crate::sidebar::strip_drag;
use crate::window::layout::Rect;

pub const STRIP_GHOST_WIDTH: f32 = 200.0;

thread_local! {
    static BEHIND_PAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[derive(Clone, Copy)]
pub struct PageAbove {
    card: Rect,
    floating: Option<Rect>,
}

impl PageAbove {
    pub fn of(c: &Chrome) -> Option<Self> {
        let page = c.layout.page();
        let toolbar = c.layout.toolbar.max(0.0);
        let frame = ardia_theme::layout::CARD_INSET;
        c.host.tracks_page_slots().then(|| Self {
            card: Rect::new(
                page.x - frame,
                page.y - toolbar,
                page.w + 2.0 * frame,
                page.h + toolbar + frame,
            ),
            floating: c.layout.floating_band(),
        })
    }

    fn hides(&self, x: f32, y: f32) -> bool {
        self.card.contains(x, y) && !self.floating.is_some_and(|band| band.contains(x, y))
    }
}

pub fn note_pointer(page: Option<PageAbove>, at: Point<Pixels>) {
    let (x, y) = crate::scale::logical_point(at);
    BEHIND_PAGE.set(page.is_some_and(|page| page.hides(x, y)));
}

pub fn carried_out(window: &WindowId) -> Option<TabId> {
    strip_drag::with(|c| {
        let point = c.point.filter(|_| c.from.as_ref() == Some(window))?;
        let source = c.windows.get(window)?;
        c.tab
            .clone()
            .filter(|_| BEHIND_PAGE.get() || !source.contains(point))
    })
}

pub fn is_out(window: &str) -> bool {
    carried_out(&WindowId::new(window)).is_some()
}

pub fn carried_tab(c: &Chrome, win: &Window, cx: &App) -> Option<AnyElement> {
    if !cx.has_active_drag() {
        return None;
    }
    let id = carried_out(&c.window.id)?;
    let window = c.window.id.as_str();
    let (held, grab) = with_drag(window, |s| (s.grip.ghost.clone(), Some(s.grip.grab)));
    let ghost = match held {
        Some(ghost) => ghost,
        None => {
            let tab = c.state.tab(id.as_str())?;
            Rc::new(Ghost::new(
                c,
                tab,
                DragKind::Row,
                STRIP_GHOST_WIDTH,
                STRIP_GHOST_WIDTH,
            ))
        }
    };
    let tile = ghost.kind == DragKind::Tile;
    let (w, h, radius) = if tile {
        (
            ghost.tile_width,
            sidebar::pinned_tile_height(),
            ardia_theme::tokens::radius::pinned(),
        )
    } else {
        (
            ghost.row_width,
            sidebar::row_height(),
            row_look::chrome_radius(),
        )
    };
    let grab = grab.unwrap_or_else(|| point(px(w / 2.0), px(h / 2.0)));
    let pointer = win.mouse_position();
    let face = div()
        .debug_selector(|| "carried-tab".into())
        .absolute()
        .left(-grab.x)
        .top(-grab.y)
        .child(ghost_face(&ghost, w, h, radius, tile, 1.0, 0.0));
    Some(
        div()
            .absolute()
            .left(pointer.x)
            .top(pointer.y)
            .size_0()
            .child(gpui::deferred(div().size_0().child(face)).beyond_window())
            .into_any_element(),
    )
}
