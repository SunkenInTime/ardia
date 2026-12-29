use indexmap::IndexMap;

use crate::shortcuts::{Key, Shortcut, ShortcutMap};

pub const SWITCHER_FORWARD: &str = "tabSwitcher:forward";
pub const SWITCHER_BACKWARD: &str = "tabSwitcher:backward";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtrlTabKeys {
    Switcher,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtrlTabCombos {
    pub forward: Shortcut,
    pub backward: Shortcut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CtrlTabCustomTarget {
    Combo(Shortcut),
    Command(&'static str),
}

fn tab_with_one_modifier(shortcut: &Shortcut) -> bool {
    let m = shortcut.modifiers;
    let held = [m.control, m.option, m.shift, m.command, m.function]
        .into_iter()
        .filter(|on| *on)
        .count();
    shortcut.key == Key::Tab && held == 1 && !m.shift
}

pub fn ctrl_tab_combos(map: &ShortcutMap) -> Option<CtrlTabCombos> {
    let forward = *map
        .defaults(SWITCHER_FORWARD)
        .iter()
        .find(|k| tab_with_one_modifier(k))?;
    let mut backward = forward;
    backward.modifiers.shift = true;
    Some(CtrlTabCombos { forward, backward })
}

fn held_only_by(map: &ShortcutMap, combo: &Shortcut, id: &str) -> bool {
    map.bindings(id).contains(combo) && map.holders(combo).iter().all(|holder| holder == id)
}

pub fn ctrl_tab_keys(map: &ShortcutMap) -> CtrlTabKeys {
    match ctrl_tab_combos(map) {
        Some(combos)
            if held_only_by(map, &combos.forward, SWITCHER_FORWARD)
                && held_only_by(map, &combos.backward, SWITCHER_BACKWARD) =>
        {
            CtrlTabKeys::Switcher
        }
        _ => CtrlTabKeys::Custom,
    }
}

pub fn ctrl_tab_custom_target(map: &ShortcutMap) -> Option<CtrlTabCustomTarget> {
    let combos = ctrl_tab_combos(map)?;
    let forward_held = held_only_by(map, &combos.forward, SWITCHER_FORWARD);
    let (combo, command) = if forward_held {
        (combos.backward, SWITCHER_BACKWARD)
    } else {
        (combos.forward, SWITCHER_FORWARD)
    };
    Some(if map.holders(&combo).is_empty() {
        CtrlTabCustomTarget::Command(command)
    } else {
        CtrlTabCustomTarget::Combo(combo)
    })
}

pub fn ctrl_tab_overrides(
    overrides: &IndexMap<String, Vec<String>>,
    combos: CtrlTabCombos,
    map: &ShortcutMap,
) -> IndexMap<String, Vec<String>> {
    let taken = [combos.forward, combos.backward];
    let mut next = IndexMap::new();
    for (id, keys) in overrides {
        let takes_ctrl_tab = keys
            .first()
            .filter(|key| !key.is_empty())
            .and_then(|_| Shortcut::from_stored(keys))
            .is_some_and(|stored| taken.contains(&stored));
        if takes_ctrl_tab || id == SWITCHER_FORWARD || id == SWITCHER_BACKWARD {
            continue;
        }
        next.insert(id.clone(), keys.clone());
    }
    for (id, combo) in [
        (SWITCHER_FORWARD, combos.forward),
        (SWITCHER_BACKWARD, combos.backward),
    ] {
        if !map.defaults(id).contains(&combo) {
            next.insert(id.to_owned(), combo.to_stored());
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{Modifiers, Platform, default_sources, set_override};

    fn map_with(overrides: &IndexMap<String, Vec<String>>) -> ShortcutMap {
        ShortcutMap::resolve(&default_sources(Platform::Mac, &[]), overrides)
    }

    fn ctrl(shift: bool) -> Shortcut {
        Shortcut::new(
            Key::Tab,
            Modifiers {
                control: true,
                shift,
                ..Modifiers::NONE
            },
        )
    }

    #[test]
    fn ctrl_tab_is_the_switchers_until_something_else_takes_it() {
        let none = IndexMap::new();
        let map = map_with(&none);
        assert_eq!(
            ctrl_tab_combos(&map),
            Some(CtrlTabCombos {
                forward: ctrl(false),
                backward: ctrl(true)
            })
        );
        assert_eq!(ctrl_tab_keys(&map), CtrlTabKeys::Switcher);

        let mut stepping = IndexMap::new();
        set_override(&mut stepping, "nextTab", Some(&ctrl(false)));
        let map = map_with(&stepping);
        assert_eq!(ctrl_tab_keys(&map), CtrlTabKeys::Custom);
        assert_eq!(
            ctrl_tab_custom_target(&map),
            Some(CtrlTabCustomTarget::Combo(ctrl(false)))
        );
        let restored = ctrl_tab_overrides(&stepping, ctrl_tab_combos(&map).unwrap(), &map);
        assert!(restored.is_empty(), "{restored:?}");
        assert_eq!(ctrl_tab_keys(&map_with(&restored)), CtrlTabKeys::Switcher);

        let mut moved = IndexMap::new();
        set_override(
            &mut moved,
            SWITCHER_BACKWARD,
            Some(&Shortcut::new(Key::Char('j'), Modifiers::COMMAND)),
        );
        let map = map_with(&moved);
        assert_eq!(ctrl_tab_keys(&map), CtrlTabKeys::Custom);
        assert_eq!(
            ctrl_tab_custom_target(&map),
            Some(CtrlTabCustomTarget::Command(SWITCHER_BACKWARD))
        );
        let restored = ctrl_tab_overrides(&moved, ctrl_tab_combos(&map).unwrap(), &map);
        assert_eq!(ctrl_tab_keys(&map_with(&restored)), CtrlTabKeys::Switcher);
    }
}
