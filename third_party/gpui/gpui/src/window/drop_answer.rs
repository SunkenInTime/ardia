use super::{AnyMouseListener, App, DispatchPhase, Window};
use crate::{ExternalItems, ExternalPaths, FileDropEvent, MouseUpEvent, PlatformInput};
use std::{
    any::{Any, TypeId},
    mem,
};

struct DropQuery;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropMoment {
    Over,
    Released,
}

impl DropMoment {
    pub(super) fn of(event: &PlatformInput) -> Option<Self> {
        match event {
            PlatformInput::FileDrop(
                FileDropEvent::Entered { .. }
                | FileDropEvent::ItemsEntered { .. }
                | FileDropEvent::Pending { .. },
            ) => Some(Self::Over),
            PlatformInput::FileDrop(FileDropEvent::Submit { .. }) => Some(Self::Released),
            _ => None,
        }
    }
}

impl Window {
    pub(crate) fn on_drop_moment(
        &mut self,
        mut listener: impl FnMut(DropMoment, &mut Window, &mut App) + 'static,
    ) {
        self.invalidator.debug_assert_paint();
        let callback = self.next_frame.mouse_slots.take(
            move |event: &dyn Any, phase: DispatchPhase, window: &mut Window, cx: &mut App| {
                let moment = if event.is::<DropQuery>() {
                    DropMoment::Over
                } else if event.is::<MouseUpEvent>() {
                    DropMoment::Released
                } else {
                    return;
                };
                if phase == DispatchPhase::Bubble {
                    listener(moment, window, cx);
                }
            },
        );
        self.next_frame.mouse_listeners.push(Some(AnyMouseListener {
            event_type: TypeId::of::<MouseUpEvent>(),
            callback,
        }));
    }

    pub(super) fn carries_own_drag(&self, cx: &App) -> bool {
        cx.active_drag.as_ref().is_some_and(|drag| {
            let value = drag.value.as_ref();
            !(value.is::<ExternalPaths>() || value.is::<ExternalItems>())
                || cx.restored_platform_drag(self.handle.window_id())
        })
    }

    pub(super) fn ask_for_drop(&mut self, cx: &mut App) {
        if cx.active_drag.is_none() {
            return;
        }
        let mut listeners = mem::take(&mut self.rendered_frame.mouse_listeners);
        for listener in listeners.iter_mut().rev().flatten() {
            if listener.event_type == TypeId::of::<MouseUpEvent>() {
                listener(&DropQuery, DispatchPhase::Bubble, self, cx);
                if self.drop_answer.is_some() {
                    break;
                }
            }
        }
        self.rendered_frame.mouse_listeners = listeners;
    }
}
