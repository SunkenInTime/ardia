use std::sync::Weak;

use ui::look::DisplayOptions;
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
};

use crate::coordinator::{AppCoordinator, ShellEffect};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Preferences {
    increase_contrast: bool,
    reduce_transparency: bool,
    reduce_motion: bool,
}

impl Preferences {
    fn update(
        &mut self,
        contrast_flags: Option<u32>,
        transparency: Option<u32>,
        animations: Option<i32>,
    ) {
        if let Some(flags) = contrast_flags {
            self.increase_contrast = flags & HCF_HIGHCONTRASTON != 0;
        }
        if let Some(enabled) = transparency {
            self.reduce_transparency = enabled == 0;
        }
        if let Some(enabled) = animations {
            self.reduce_motion = enabled == 0;
        }
    }

    fn read(&mut self) {
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let flags = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                (&raw mut contrast).cast(),
                0,
            )
        };
        let mut animations = 0_i32;
        let motion = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&raw mut animations).cast(),
                0,
            )
        };
        let transparency = windows_registry::CURRENT_USER
            .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|key| key.get_u32("EnableTransparency"));
        self.update(
            (flags != 0).then_some(contrast.dwFlags),
            transparency.ok(),
            (motion != 0).then_some(animations),
        );
    }

    fn display_options(self) -> DisplayOptions {
        DisplayOptions {
            increase_contrast: self.increase_contrast,
            reduce_transparency: self.reduce_transparency,
        }
    }
}

pub(crate) fn observe(cx: &gpui::App, weak: Weak<AppCoordinator>) -> (DisplayOptions, bool) {
    let mut current = Preferences::default();
    current.read();
    cx.on_system_settings_changed(move || {
        let Some(coordinator) = weak.upgrade() else {
            return;
        };
        let previous = current;
        current.read();
        if current.display_options() != previous.display_options() {
            coordinator.effect(ShellEffect::DisplayOptions(current.display_options()));
        }
        if current.reduce_motion != previous.reduce_motion {
            coordinator.effect(ShellEffect::SystemReduceMotion(current.reduce_motion));
        }
    });
    (current.display_options(), current.reduce_motion)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_accessibility_switch_can_change_independently_and_failed_reads_keep_its_value() {
        for prior in 0..8 {
            for flags in [None, Some(2), Some(3)] {
                for transparency in [None, Some(0), Some(1)] {
                    for animations in [None, Some(0), Some(1)] {
                        let mut preferences = Preferences {
                            increase_contrast: prior & 1 != 0,
                            reduce_transparency: prior & 2 != 0,
                            reduce_motion: prior & 4 != 0,
                        };
                        preferences.update(flags, transparency, animations);
                        assert_eq!(
                            preferences.display_options(),
                            DisplayOptions {
                                increase_contrast: flags.map_or(prior & 1 != 0, |v| v == 3),
                                reduce_transparency: transparency
                                    .map_or(prior & 2 != 0, |v| v == 0),
                            }
                        );
                        assert_eq!(
                            preferences.reduce_motion,
                            animations.map_or(prior & 4 != 0, |v| v == 0)
                        );
                    }
                }
            }
        }
    }
}
