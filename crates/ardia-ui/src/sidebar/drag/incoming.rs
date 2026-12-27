use super::*;
use std::{rc::Weak as RcWeak, sync::Weak};

use crate::sidebar::{list_motion, strip_drag};
use ardia_state::windows::BrowserWindow;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incoming {
    Before(TabId),
    End,
}

struct Aimed {
    window: Weak<BrowserWindow>,
    order: RcWeak<Vec<TabId>>,
    pins: RcWeak<HashMap<TabId, Option<TabPin>>>,
    places: (u64, u64),
    y: f32,
    scale: f32,
    row_height: f32,
    spot: Incoming,
    index: Option<usize>,
}

crate::window::forget::window_state! {
    static AIMED: HashMap<String, Aimed>;
}

pub fn incoming_before(rows: &[(TabId, f32)], y: f32, row_height: f32) -> Incoming {
    rows.iter()
        .find(|(_, top)| top + row_height / 2.0 > y)
        .map_or(Incoming::End, |(id, _)| Incoming::Before(id.clone()))
}

pub fn incoming(c: &Chrome) -> Option<Incoming> {
    let window = c.window.id.as_str();
    let state = c.host.store().snapshot();
    let Some((_, y)) = strip_drag::incoming(&c.window.id, &state.focus_order) else {
        AIMED.with_borrow_mut(|aimed| aimed.remove(window));
        return None;
    };
    let drops = DropContext::new(c);
    let places = (list_motion::places_revision(), list_motion::pass(window));
    let (scale, row_height) = (crate::scale::current(), sidebar::row_height());
    let known = AIMED.with_borrow(|aimed| {
        aimed
            .get(window)
            .filter(|a| {
                std::ptr::eq(a.window.as_ptr(), Arc::as_ptr(c.window))
                    && std::ptr::eq(a.order.as_ptr(), Rc::as_ptr(&drops.order))
                    && std::ptr::eq(a.pins.as_ptr(), Rc::as_ptr(&drops.pins))
                    && a.places == places
                    && (a.y, a.scale, a.row_height) == (y, scale, row_height)
            })
            .map(|a| (a.spot.clone(), a.index))
    });
    let (spot, index) = known.unwrap_or_else(|| {
        let (spot, index) = aim(c, &drops, y, row_height);
        let aimed = Aimed {
            window: Arc::downgrade(c.window),
            order: Rc::downgrade(&drops.order),
            pins: Rc::downgrade(&drops.pins),
            places,
            y,
            scale,
            row_height,
            spot: spot.clone(),
            index,
        };
        AIMED.with_borrow_mut(|all| all.insert(window.to_owned(), aimed));
        (spot, index)
    });
    strip_drag::set_insert(&c.window.id, index);
    #[cfg(test)]
    super::incoming_tests::check(c, &spot);
    Some(spot)
}

fn aim(c: &Chrome, drops: &DropContext, y: f32, row_height: f32) -> (Incoming, Option<usize>) {
    #[cfg(test)]
    build_counts::incoming_aimed();
    let window = c.window.id.as_str();
    let rows: Vec<(TabId, f32)> = drops
        .order
        .iter()
        .filter(|id| !matches!(drops.pins.get(*id), Some(Some(pin)) if pin.is_tile()))
        .filter_map(|id| {
            list_motion::row_top(window, id)
                .map(|top| (id.clone(), crate::scale::points(Pixels::from(top))))
        })
        .collect();
    let spot = incoming_before(&rows, y, row_height);
    let index = match &spot {
        Incoming::Before(id) => c.window.tab_ids.iter().position(|t| t == id),
        Incoming::End => None,
    };
    (spot, index)
}

#[cfg(test)]
pub(super) fn kept(window: &ardia_state::WindowId) -> bool {
    AIMED.with_borrow(|aimed| aimed.contains_key(window.as_str()))
}

#[cfg(test)]
pub(super) fn forget(window: &ardia_state::WindowId) -> Option<*const BrowserWindow> {
    let aimed = AIMED.with_borrow_mut(|aimed| aimed.remove(window.as_str()));
    aimed.map(|a| a.window.as_ptr())
}
