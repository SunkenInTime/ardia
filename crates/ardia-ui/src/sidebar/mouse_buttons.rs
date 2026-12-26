use std::cell::Cell;
use std::sync::Arc;

use ardia_state::windows::WindowKind;
use ardia_state::{ProfileId, WindowId};
use gpui::{
    App, DispatchPhase, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent,
    NavigationDirection, Styled, Window, canvas,
};

use crate::keybindings::MouseShortcutTable;
use crate::msg::Emit;
use crate::sidebar::footer::page_to_profile;
use crate::window::chrome::Chrome;

pub const STEP_COUNT: &str = "profile_mouse_button_steps";

struct ProfileSteps {
    order: Arc<Vec<ProfileId>>,
    at: Cell<usize>,
    bound: MouseShortcutTable,
    emit: Emit,
    window_id: WindowId,
}

impl ProfileSteps {
    fn press(
        &self,
        direction: NavigationDirection,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut App,
    ) {
        if event.modifiers.modified()
            || crate::settings::mouse_stored(event.button, event.modifiers)
                .is_some_and(|stored| self.bound.binds(&stored))
        {
            return;
        }
        cx.stop_propagation();
        let target = match direction {
            NavigationDirection::Back => self.at.get().checked_sub(1),
            NavigationDirection::Forward => Some(self.at.get() + 1),
        };
        let Some((target, profile)) =
            target.and_then(|target| Some((target, self.order.get(target)?)))
        else {
            return;
        };
        self.at.set(target);
        ardia_telemetry::counts::count(STEP_COUNT);
        page_to_profile(&self.window_id, profile, target, &self.emit, window, cx);
    }
}

pub fn profile_step_area(c: &Chrome) -> Option<impl IntoElement + use<>> {
    if !c.state.settings.mouse_buttons_switch_profiles
        || c.window.kind == WindowKind::Incognito
        || c.state.profile_order.len() < 2
    {
        return None;
    }
    let index = c
        .state
        .profile_order
        .iter()
        .position(|id| *id == c.window.profile_id)?;
    let steps = ProfileSteps {
        order: Arc::clone(&c.state.profile_order),
        at: Cell::new(index),
        bound: MouseShortcutTable::of(c.state),
        emit: c.emit.clone(),
        window_id: c.window.id.clone(),
    };
    Some(
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let MouseButton::Navigate(direction) = event.button else {
                        return;
                    };
                    if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                        steps.press(direction, event, window, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0(),
    )
}
