use std::ops::RangeInclusive;

use gpui::accesskit::{Action, ActionData};
use gpui::{App, SharedString, StatefulInteractiveElement, Window};

pub use gpui::accesskit::{Role, Toggled};

mod amount;
pub use amount::{Scale, number_in};

pub trait Accessible: StatefulInteractiveElement {
    fn a11y(self, role: Role, label: impl Into<SharedString>) -> Self {
        self.a11y_raw(role, crate::i18n::shared(label.into()))
    }

    fn a11y_raw(self, role: Role, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        let element = if pressable(role) {
            self.role(role).aria_pressable()
        } else {
            self.role(role)
        };
        if label.is_empty() {
            element
        } else {
            element.aria_label(label)
        }
    }

    fn a11y_button(self, label: impl Into<SharedString>) -> Self {
        self.a11y(Role::Button, label).aria_pressable()
    }

    fn a11y_tab(self, title: impl Into<SharedString>, selected: bool) -> Self {
        self.a11y_raw(Role::Tab, title).aria_selected(selected)
    }

    fn a11y_maybe(self, role: Role, label: Option<SharedString>) -> Self {
        match label {
            Some(label) => self.a11y(role, label),
            None => self.role(role),
        }
        .aria_pressable()
    }

    fn a11y_amount(
        self,
        value: f64,
        range: RangeInclusive<f64>,
        show: impl Fn(f64) -> String,
        read: impl Fn(&str) -> Option<f64> + 'static,
        set: Option<impl Fn(f64, &mut Window, &mut App) + 'static>,
    ) -> Self {
        let (min, max) = range.into_inner();
        let shown = show(value);
        let own = read(&shown);
        #[cfg(test)]
        amount::assert_reads_back(&shown, own, min..=max, &show);
        let element = self
            .aria_value(shown)
            .aria_numeric_value(value)
            .aria_min_numeric_value(min)
            .aria_max_numeric_value(max);
        let Some(set) = set else {
            return element;
        };
        element.on_a11y_action(Action::SetValue, move |data, window, cx| {
            let asked = match data {
                Some(ActionData::NumericValue(asked)) => Some(*asked),
                Some(ActionData::Value(text)) => {
                    read(text).map(|asked| if Some(asked) == own { value } else { asked })
                }
                _ => None,
            };
            if let Some(asked) = asked.filter(|asked| !asked.is_nan()) {
                set(asked.clamp(min, max), window, cx);
            }
        })
    }

    fn a11y_toggled(self, on: bool) -> Self {
        self.aria_toggled(toggled(on))
    }
}

impl<E: StatefulInteractiveElement> Accessible for E {}

pub fn pressable(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Switch
            | Role::CheckBox
            | Role::RadioButton
            | Role::Tab
            | Role::Link
            | Role::ListBoxOption
    )
}

pub fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}
