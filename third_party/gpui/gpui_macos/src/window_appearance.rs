use gpui::WindowAppearance;
use objc2::{msg_send, rc::Retained};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAccessibilityHighContrastAqua,
    NSAppearanceNameAccessibilityHighContrastDarkAqua,
    NSAppearanceNameAccessibilityHighContrastVibrantDark,
    NSAppearanceNameAccessibilityHighContrastVibrantLight, NSAppearanceNameAqua,
    NSAppearanceNameDarkAqua, NSAppearanceNameVibrantDark, NSAppearanceNameVibrantLight,
};
use objc2_foundation::{NSArray, NSString};
use std::cell::OnceCell;

fn aqua_match_names() -> Retained<NSArray<NSString>> {
    thread_local! {
        static NAMES: OnceCell<Retained<NSArray<NSString>>> = const { OnceCell::new() };
    }
    NAMES.with(|cell| {
        cell.get_or_init(|| unsafe {
            NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua])
        })
        .clone()
    })
}

pub(crate) fn window_appearance_from_native(appearance: Option<&NSAppearance>) -> WindowAppearance {
    let Some(appearance) = appearance else {
        return WindowAppearance::Light;
    };
    let name: Option<Retained<NSString>> = unsafe { msg_send![appearance, name] };
    name.and_then(|name| appearance_from_name(&name))
        .or_else(|| {
            let best = appearance.bestMatchFromAppearancesWithNames(&aqua_match_names())?;
            appearance_from_name(&best)
        })
        .unwrap_or(WindowAppearance::Light)
}

fn appearance_from_name(name: &NSString) -> Option<WindowAppearance> {
    let known = unsafe {
        [
            (NSAppearanceNameAqua, WindowAppearance::Light),
            (NSAppearanceNameDarkAqua, WindowAppearance::Dark),
            (NSAppearanceNameVibrantLight, WindowAppearance::VibrantLight),
            (NSAppearanceNameVibrantDark, WindowAppearance::VibrantDark),
            (
                NSAppearanceNameAccessibilityHighContrastAqua,
                WindowAppearance::Light,
            ),
            (
                NSAppearanceNameAccessibilityHighContrastDarkAqua,
                WindowAppearance::Dark,
            ),
            (
                NSAppearanceNameAccessibilityHighContrastVibrantLight,
                WindowAppearance::VibrantLight,
            ),
            (
                NSAppearanceNameAccessibilityHighContrastVibrantDark,
                WindowAppearance::VibrantDark,
            ),
        ]
    };
    known
        .into_iter()
        .find_map(|(known, appearance)| name.isEqualToString(known).then_some(appearance))
}

pub(crate) fn is_dark(appearance: &NSAppearance) -> bool {
    matches!(
        window_appearance_from_native(Some(appearance)),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub(crate) fn same_appearance(
    current: Option<&NSAppearance>,
    wanted: Option<&NSAppearance>,
) -> bool {
    match (current, wanted) {
        (None, None) => true,
        (Some(current), Some(wanted)) => {
            let current: Option<Retained<NSString>> = unsafe { msg_send![current, name] };
            let wanted: Option<Retained<NSString>> = unsafe { msg_send![wanted, name] };
            matches!((current, wanted), (Some(current), Some(wanted)) if current.isEqualToString(&wanted))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::{AllocAnyThread as _, DefinedClass as _, define_class};
    use objc2_foundation::NSCopying as _;

    define_class!(
        #[unsafe(super(NSAppearance))]
        #[ivars = Retained<NSString>]
        struct NamedAppearance;

        impl NamedAppearance {
            #[unsafe(method_id(name))]
            fn reported_name(&self) -> Retained<NSString> {
                self.ivars().clone()
            }
        }
    );

    fn reporting(name: &NSString) -> Retained<NamedAppearance> {
        let this = NamedAppearance::alloc().set_ivars(name.copy());
        unsafe { msg_send![super(this), init] }
    }

    fn from_name(name: &NSString) -> WindowAppearance {
        let appearance = NSAppearance::appearanceNamed(name).expect("AppKit ships this appearance");
        window_appearance_from_native(Some(&appearance))
    }

    #[test]
    fn maps_every_named_appearance_and_nil() {
        unsafe {
            assert_eq!(from_name(NSAppearanceNameAqua), WindowAppearance::Light);
            assert_eq!(from_name(NSAppearanceNameDarkAqua), WindowAppearance::Dark);
            assert_eq!(
                from_name(NSAppearanceNameVibrantLight),
                WindowAppearance::VibrantLight
            );
            assert_eq!(
                from_name(NSAppearanceNameVibrantDark),
                WindowAppearance::VibrantDark
            );
        }
        assert_eq!(window_appearance_from_native(None), WindowAppearance::Light);
    }

    #[test]
    fn increase_contrast_keeps_the_light_or_dark_and_vibrant_side() {
        let names = unsafe {
            [
                (
                    NSAppearanceNameAccessibilityHighContrastAqua,
                    WindowAppearance::Light,
                ),
                (
                    NSAppearanceNameAccessibilityHighContrastDarkAqua,
                    WindowAppearance::Dark,
                ),
                (
                    NSAppearanceNameAccessibilityHighContrastVibrantLight,
                    WindowAppearance::VibrantLight,
                ),
                (
                    NSAppearanceNameAccessibilityHighContrastVibrantDark,
                    WindowAppearance::VibrantDark,
                ),
            ]
        };
        for (name, expected) in names {
            let appearance = reporting(name);
            assert_eq!(
                window_appearance_from_native(Some(&appearance)),
                expected,
                "{name}"
            );
            assert_eq!(
                is_dark(&appearance),
                matches!(
                    expected,
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn same_appearance_compares_names_and_nil() {
        let named = |name: &NSString| NSAppearance::appearanceNamed(name).unwrap();
        let (aqua, dark) =
            unsafe { (named(NSAppearanceNameAqua), named(NSAppearanceNameDarkAqua)) };
        let aqua_again = unsafe { named(NSAppearanceNameAqua) };
        assert!(same_appearance(None, None));
        assert!(same_appearance(Some(&aqua), Some(&aqua_again)));
        assert!(!same_appearance(Some(&aqua), Some(&dark)));
        assert!(!same_appearance(None, Some(&dark)));
        assert!(!same_appearance(Some(&aqua), None));
    }

    #[test]
    fn is_dark_agrees_with_the_window_appearance_side() {
        unsafe {
            for (name, dark) in [
                (NSAppearanceNameAqua, false),
                (NSAppearanceNameDarkAqua, true),
                (NSAppearanceNameVibrantLight, false),
                (NSAppearanceNameVibrantDark, true),
            ] {
                let appearance = NSAppearance::appearanceNamed(name).unwrap();
                assert_eq!(is_dark(&appearance), dark);
            }
        }
    }
}
