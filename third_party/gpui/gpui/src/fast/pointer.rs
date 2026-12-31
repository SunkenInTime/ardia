use crate::{DispatchPhase, MouseExitEvent, MouseMoveEvent, StyleRefinement, Window};

const MAX_CORRECTIONS_IN_A_ROW: u8 = 3;

#[derive(Copy, Clone, Default, Eq, PartialEq)]
pub(crate) struct HoverFlips {
    sequence: u32,
    in_a_row: u8,
}

impl HoverFlips {
    fn note(&mut self, flipped: bool, sequence: u32) -> u8 {
        if self.sequence != sequence || !flipped {
            self.in_a_row = 0;
        }
        self.sequence = sequence;
        self.in_a_row = self.in_a_row.saturating_add(flipped as u8);
        self.in_a_row
    }
}

pub(crate) fn finish_frame(window: &mut Window) {
    let state = &mut window.retained_state;
    if !std::mem::take(&mut state.hover_correction_requested) {
        state.hover_correction_sequence = state.hover_correction_sequence.wrapping_add(1);
    }
}

fn only_recolors_text(style: &StyleRefinement) -> bool {
    if style.text.color.is_none() {
        return false;
    }
    let mut rest = style.clone();
    rest.text.color = None;
    rest.background = None;
    rest.border_color = None;
    rest.opacity = None;
    rest == StyleRefinement::default()
}

pub(crate) fn follow_hover(
    kept: Option<std::rc::Rc<std::cell::RefCell<crate::ElementHoverState>>>,
    style: Option<&StyleRefinement>,
    hitbox: crate::HitboxId,
    window: &mut Window,
) {
    let state = kept.unwrap_or_else(|| {
        std::rc::Rc::new(std::cell::RefCell::new(crate::ElementHoverState {
            element: !window.last_input_was_touch() && hitbox.is_hovered(window),
            ..Default::default()
        }))
    });
    note_painted_hover(&Some(state.clone()), style, false, &hitbox, window);
    let current_view = window.current_view();
    let subtrees = crate::fast::retained::enclosing_retained_subtrees(window);
    window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let hovered = hitbox.is_hovered(window);
        if hovered != state.borrow().element {
            state.borrow_mut().element = hovered;
            crate::fast::retained::invalidate_retained_subtrees(window, &subtrees);
            cx.notify(current_view);
        }
    });
}

pub(crate) fn note_painted_hover(
    state: &Option<std::rc::Rc<std::cell::RefCell<crate::ElementHoverState>>>,
    style: Option<&StyleRefinement>,
    group: bool,
    hitbox: &crate::HitboxId,
    window: &mut Window,
) {
    let Some(state) = state else {
        return;
    };
    let hovered = !window.last_input_was_touch() && hitbox.is_hovered(window);
    let flips = {
        let mut state = state.borrow_mut();
        let state = &mut *state;
        let (laid_out, flips) = if group {
            (&mut state.group, &mut state.group_flips)
        } else {
            (&mut state.element, &mut state.element_flips)
        };
        let changed = std::mem::replace(laid_out, hovered) != hovered;
        let flipped = changed && !window.last_input_was_keyboard();
        flips.note(flipped, window.retained_state.hover_correction_sequence)
    };

    let state = state.clone();
    let current_view = window.current_view();
    let subtrees = crate::fast::retained::enclosing_retained_subtrees(window);
    if (1..=MAX_CORRECTIONS_IN_A_ROW).contains(&flips) && style.is_some_and(only_recolors_text) {
        window
            .retained_state
            .subtrees_dirty_next_frame
            .extend(subtrees.iter().cloned());
        window.retained_state.hover_correction_requested = true;
        window.request_animation_frame();
    }
    window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let was_hovered = {
            let mut state = state.borrow_mut();
            let hovered = if group {
                &mut state.group
            } else {
                &mut state.element
            };
            std::mem::replace(hovered, false)
        };
        if was_hovered {
            crate::fast::retained::invalidate_retained_subtrees(window, &subtrees);
            cx.notify(current_view);
        }
    });
}
