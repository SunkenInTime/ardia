use std::cell::Cell;
use std::rc::Rc;

use gpui::{Bounds, HitboxLayer, IntoElement, Pixels, Point, Styled, Window, canvas};

#[derive(Clone, Default)]
pub struct CoverProbe {
    layer: Rc<Cell<Option<HitboxLayer>>>,
    area: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl CoverProbe {
    pub fn marker(&self) -> impl IntoElement + use<> {
        let (layer, area) = (self.layer.clone(), self.area.clone());
        canvas(
            move |bounds, window, _| {
                layer.set(Some(window.hitbox_layer()));
                area.set(Some(bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub fn uncovered_at(&self, position: Point<Pixels>, window: &Window) -> bool {
        self.layer
            .get()
            .is_none_or(|layer| layer.is_hovered_at(position, window))
    }

    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.area.get()
    }
}
