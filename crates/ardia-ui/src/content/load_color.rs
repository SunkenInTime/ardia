use crate::content::load_fill::GLOW;
use crate::primitives::theme_bridge::hsla;
use gpui::Hsla;

pub const GLOW_CONTRAST_ON_DARK: f32 = 7.0;
pub const WASH_CONTRAST_ON_DARK: f32 = 3.0;
pub const LIFT_STEP: f32 = 0.01;
pub const LOAD_HUE_STEP: f32 = 0.08;
pub const LEAST_BLEND: f32 = 0.004;

fn theme_rgba(color: Hsla) -> ardia_theme::RgbaColor {
    let rgb = color.to_rgb();
    ardia_theme::RgbaColor::new(rgb.r, rgb.g, rgb.b, rgb.a)
}

fn opaque(color: Hsla) -> Hsla {
    Hsla { a: 1.0, ..color }
}

pub fn glow_contrast(color: Hsla, backdrop: Hsla) -> f32 {
    let ground = theme_rgba(opaque(backdrop));
    let peak = GLOW.last().map_or(1.0, |stop| stop.1);
    theme_rgba(color.opacity(peak))
        .over(ground)
        .contrast_ratio(ground)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadColors {
    pub primary: Hsla,
    pub secondary: Hsla,
}

impl LoadColors {
    pub fn single(color: Hsla) -> Self {
        LoadColors {
            primary: color,
            secondary: color,
        }
    }

    pub fn preset(color: ardia_theme::ProfileColor) -> Self {
        let spec = color.spec();
        let second = spec.palette.map(|palette| palette.power_up()[2]);
        LoadColors {
            primary: hsla(spec.swatch),
            secondary: hsla(second.unwrap_or(spec.swatch)),
        }
    }

    pub fn custom(accent: Hsla) -> Self {
        LoadColors {
            primary: accent,
            secondary: Hsla {
                h: (accent.h + LOAD_HUE_STEP).fract(),
                ..accent
            },
        }
    }

    pub fn on(self, backdrop: Option<Hsla>) -> Self {
        let Some(backdrop) = backdrop else {
            return self;
        };
        let primary = legible_on(self.primary, backdrop);
        if !self.blends() {
            return Self::single(primary);
        }
        LoadColors {
            primary,
            secondary: lifted_to(WASH_CONTRAST_ON_DARK, self.secondary, backdrop),
        }
    }

    pub fn blends(&self) -> bool {
        theme_rgba(self.primary).distance(theme_rgba(self.secondary)) > LEAST_BLEND
    }
}

fn lifted_to(contrast: f32, color: Hsla, backdrop: Hsla) -> Hsla {
    if theme_rgba(opaque(backdrop)).is_light() {
        return color;
    }
    let mut lifted = color;
    while lifted.l < 1.0 && glow_contrast(lifted, backdrop) < contrast {
        lifted.l = (lifted.l + LIFT_STEP).min(1.0);
    }
    lifted
}

pub fn legible_on(color: Hsla, backdrop: Hsla) -> Hsla {
    lifted_to(GLOW_CONTRAST_ON_DARK, color, backdrop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swatch(color: ardia_theme::ProfileColor) -> Hsla {
        crate::primitives::theme_bridge::hsla(color.spec().swatch)
    }

    fn ground(hex: u32) -> Hsla {
        crate::primitives::theme_bridge::hsla(ardia_theme::RgbaColor::hex(hex))
    }

    #[test]
    fn the_glow_lifts_until_it_reads_on_dark_grounds_and_keeps_its_hue() {
        let plum = swatch(ardia_theme::ProfileColor::Plum);
        let dark_site = ground(0x121212);
        assert!(glow_contrast(plum, dark_site) < GLOW_CONTRAST_ON_DARK);
        let lifted = legible_on(plum, dark_site);
        assert!(glow_contrast(lifted, dark_site) >= GLOW_CONTRAST_ON_DARK);
        assert!((lifted.h - plum.h).abs() < 1e-4);
        assert!((lifted.s - plum.s).abs() < 1e-4);
        assert!(lifted.l > plum.l);
        for color in ardia_theme::ProfileColor::ALL {
            for hex in [0x000000, 0x121212, 0x1E1E1E, 0x202124, 0x2B2D31, 0x3A1F4D] {
                let dark = ground(hex);
                assert!(
                    glow_contrast(legible_on(swatch(color), dark), dark) >= GLOW_CONTRAST_ON_DARK,
                    "{color:?} on {hex:06X}"
                );
            }
        }
    }

    #[test]
    fn preset_profiles_blend_into_their_palette_and_neutral_stays_one_colour() {
        for color in ardia_theme::ProfileColor::ALL {
            let colors = LoadColors::preset(color);
            assert_eq!(colors.primary, swatch(color));
            assert_eq!(colors.blends(), !color.spec().is_neutral(), "{color:?}");
        }
        assert!(!LoadColors::single(swatch(ardia_theme::ProfileColor::Plum)).blends());
    }

    #[test]
    fn custom_themes_blend_into_the_next_hue_and_greys_stay_one_colour() {
        for hex in [0x3355EE, 0xEE3355, 0xF2C230] {
            let colors = LoadColors::custom(ground(hex));
            assert_eq!(colors.primary, ground(hex));
            assert!(colors.blends() && (0.0..1.0).contains(&colors.secondary.h));
        }
        let grey = LoadColors::custom(ground(0x808080));
        assert!(!grey.blends() && !grey.on(Some(ground(0x121212))).blends());
        let near_black = LoadColors::custom(ground(0x000008));
        assert!(near_black.on(Some(ground(0x121212))).blends());
    }

    #[test]
    fn both_colours_read_on_dark_grounds_and_one_colour_stays_one() {
        let dark = ground(0x121212);
        for color in ardia_theme::ProfileColor::ALL {
            let lifted = LoadColors::preset(color).on(Some(dark));
            assert!(glow_contrast(lifted.primary, dark) >= GLOW_CONTRAST_ON_DARK);
            assert!(glow_contrast(lifted.secondary, dark) >= WASH_CONTRAST_ON_DARK);
            assert_eq!(lifted.blends(), !color.spec().is_neutral(), "{color:?}");
        }
    }

    #[test]
    fn the_blend_and_the_sheen_show_on_light_and_dark_fields() {
        use crate::content::load_fill::{BLEND_START, SHEEN_STRENGTH};
        const GLOW_NEAR_THE_LINE: f32 = 0.4;
        const LEAST_SHIFT: f32 = 20.0 / 255.0;
        let shift = |a: ardia_theme::RgbaColor, b: ardia_theme::RgbaColor| {
            let channels = [a.r - b.r, a.g - b.g, a.b - b.b];
            channels.into_iter().map(f32::abs).fold(0.0, f32::max)
        };
        for color in ardia_theme::ProfileColor::ALL {
            if color.spec().is_neutral() {
                continue;
            }
            for hex in [0xF7F3F2, 0x222226] {
                let colors = LoadColors::preset(color).on(Some(ground(hex)));
                let wash = |strength: f32, under: ardia_theme::RgbaColor| {
                    let alpha = GLOW_NEAR_THE_LINE * strength;
                    theme_rgba(colors.secondary.opacity(alpha)).over(under)
                };
                let plain = theme_rgba(colors.primary.opacity(GLOW_NEAR_THE_LINE))
                    .over(ardia_theme::RgbaColor::hex(hex));
                let middle = wash(BLEND_START / 2.0, plain);
                for (part, from, to) in [
                    ("blend", plain, wash(BLEND_START, plain)),
                    ("sheen", middle, wash(SHEEN_STRENGTH, middle)),
                ] {
                    let seen = shift(from, to) * 255.0;
                    assert!(
                        seen >= LEAST_SHIFT * 255.0,
                        "{color:?} {part} on {hex:06X} moves only {seen} of 255"
                    );
                }
            }
        }
    }

    #[test]
    fn a_translucent_ground_is_judged_as_its_opaque_colour() {
        let plum = swatch(ardia_theme::ProfileColor::Plum);
        let dark = ground(0x121212);
        let half = dark.opacity(0.5);
        assert_eq!(glow_contrast(plum, half), glow_contrast(plum, dark));
        assert_eq!(legible_on(plum, half), legible_on(plum, dark));
    }

    #[test]
    fn mid_grey_grounds_lift_to_the_brightest_ink_the_glow_can_carry() {
        let plum = swatch(ardia_theme::ProfileColor::Plum);
        let mid = ground(0x707070);
        let lifted = legible_on(plum, mid);
        assert_eq!(lifted.l, 1.0);
        assert!(glow_contrast(lifted, mid) > glow_contrast(plum, mid));
        let dark_ink = Hsla { l: 0.0, ..plum };
        assert!(glow_contrast(lifted, mid) >= glow_contrast(dark_ink, mid));
    }

    #[test]
    fn an_unknown_ground_keeps_the_colours_and_a_known_dark_one_lifts_them() {
        let plum = LoadColors::preset(ardia_theme::ProfileColor::Plum);
        assert_eq!(plum.on(None), plum);
        let dark = ground(0x121212);
        let lifted = plum.on(Some(dark));
        assert_eq!(lifted.primary, legible_on(plum.primary, dark));
        assert!(lifted.primary.l > plum.primary.l);
    }

    #[test]
    fn light_grounds_keep_the_profile_colour() {
        for color in ardia_theme::ProfileColor::ALL {
            for hex in [0xFFFFFF, 0xF5F5F7, 0xE8E3DD] {
                assert_eq!(legible_on(swatch(color), ground(hex)), swatch(color));
            }
        }
    }
}
