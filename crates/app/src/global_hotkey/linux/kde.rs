use super::{Binding, Chord, GlobalShortcuts, HotKeyRole, description, shortcut_id, zbus};

pub(super) fn desktop(names: &str) -> bool {
    names
        .split(':')
        .any(|name| name.eq_ignore_ascii_case("KDE"))
}

pub(super) fn id(role: HotKeyRole, chord: Chord) -> String {
    format!(
        "{}-{:08x}-{:08x}",
        shortcut_id(role),
        chord.modifiers,
        chord.key_code
    )
}

pub(super) async fn connect() -> ashpd::Result<GlobalShortcuts> {
    let connection = zbus::Connection::session().await?;
    let app = ui::window::WindowClass::Main.app_id();
    if app == ui::window::main_app_id(None) {
        let options = std::collections::HashMap::<&str, ashpd::zvariant::Value<'_>>::new();
        if let Err(problem) = connection
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.host.portal.Registry"),
                "Register",
                &(&app, options),
            )
            .await
        {
            log::debug!("the shortcut portal will infer the application name: {problem}");
        }
    }
    GlobalShortcuts::with_connection(connection).await
}

fn stale(name: &str, label: &str, bindings: &[Binding]) -> bool {
    if bindings.iter().any(|binding| binding.id == name) {
        return false;
    }
    HotKeyRole::ALL.into_iter().any(|role| {
        let base = shortcut_id(role);
        label == description(role)
            && (name == base
                || name.strip_prefix(base).is_some_and(|suffix| {
                    let Some((mods, key)) =
                        suffix.strip_prefix('-').and_then(|s| s.split_once('-'))
                    else {
                        return false;
                    };
                    [mods, key]
                        .iter()
                        .all(|part| part.len() == 8 && part.bytes().all(|b| b.is_ascii_hexdigit()))
                }))
    })
}

pub(super) async fn release_stale(
    connection: &zbus::Connection,
    bindings: &[Binding],
) -> zbus::Result<()> {
    let app = ui::window::main_app_id(None);
    if ui::window::WindowClass::Main.app_id() != app {
        return Ok(());
    }
    let accel = zbus::Proxy::new(
        connection,
        "org.kde.kglobalaccel",
        "/kglobalaccel",
        "org.kde.KGlobalAccel",
    )
    .await?;
    for (component, keep) in [(app.as_str(), bindings), ("org.chromium.Chromium", &[][..])] {
        let actions: Vec<Vec<String>> = accel
            .call("allActionsForComponent", &(vec![component, "", "", ""],))
            .await?;
        for action in actions {
            let [owner, name, _, label] = action.as_slice() else {
                continue;
            };
            if owner == component && stale(name, label, keep) {
                let _: bool = accel.call("unregister", &(component, name)).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{KeySignal, Portal, target, unbounded, update};
    use super::*;
    use crate::global_hotkey::registry::Registry;
    use crate::global_hotkey::search::HotKeys;

    #[test]
    fn only_kde_uses_joint_registration() {
        for name in ["KDE", "plasma:kde", "KDE:Plasma"] {
            assert!(desktop(name));
        }
        for name in ["", "GNOME", "ubuntu:GNOME", "Hyprland", "notKDE"] {
            assert!(!desktop(name));
        }
    }

    #[test]
    fn only_exact_ardia_actions_can_be_retired() {
        for role in HotKeyRole::ALL {
            let base = shortcut_id(role);
            let label = description(role);
            assert!(stale(base, label, &[]));
            assert!(!stale(base, "Chromium", &[]));
            for suffix in ["-other", "-12345678-1234567z", "-12345678-123456789"] {
                assert!(!stale(&format!("{base}{suffix}"), label, &[]));
            }
            assert!(!stale("other", label, &[]));
        }
    }

    #[test]
    fn every_change_releases_old_keys_before_kde_binds_the_complete_set() {
        let chord = |key_code| {
            Some(Chord {
                key_code,
                modifiers: 0x900,
            })
        };
        let keys = [None, chord(0x6a), chord(0x6e)];
        let states: Vec<_> = keys
            .into_iter()
            .flat_map(|little| keys.map(|search| HotKeys::of(little, search)))
            .collect();
        for &before in &states {
            for &after in &states {
                let (ops, mut waiting) = unbounded();
                let mut portal = Portal {
                    ops,
                    pending: Vec::new(),
                    next: 0,
                };
                let mut registry = Registry::default();
                let mut bindings = Vec::new();
                let mut saved = Vec::<(String, HotKeyRole, Chord)>::new();
                let mut previous = HotKeys::default();
                for wanted in [before, after, after, HotKeys::default()] {
                    registry.sync(&mut portal, wanted, false);
                    if previous != wanted {
                        let batch = waiting.try_recv().expect("one registry update");
                        update(&mut bindings, &batch, true);
                    }
                    previous = wanted;
                    assert!(waiting.try_recv().is_err());
                    saved.retain(|(name, role, _)| !stale(name, description(*role), &bindings));
                    for binding in &bindings {
                        if !saved.iter().any(|(name, _, _)| *name == binding.id) {
                            assert!(
                                !saved.iter().any(|(_, _, key)| *key == binding.chord),
                                "the previous action still owns the key"
                            );
                            saved.push((binding.id.clone(), binding.role, binding.chord));
                        }
                        let signal = KeySignal {
                            session: "current".into(),
                            id: binding.id.clone(),
                            down: true,
                            token: None,
                        };
                        assert_eq!(
                            target(&bindings, "current", &signal),
                            Some((binding.role, binding.ticket))
                        );
                        assert!(registry.holds(binding.role, binding.ticket));
                    }
                    assert_eq!(saved.len(), bindings.len());
                    for role in HotKeyRole::ALL {
                        let key = saved
                            .iter()
                            .find(|(_, owner, _)| *owner == role)
                            .map(|(_, _, key)| *key);
                        assert_eq!(key, role.chord(wanted));
                    }
                }
            }
        }
    }
}
