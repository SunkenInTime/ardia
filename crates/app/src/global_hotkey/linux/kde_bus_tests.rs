use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use ashpd::zbus::{self, Connection, message::Header};
use ashpd::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{Chord, GlobalShortcuts, HotKeyRole, Op, apply, counted, kde};

type Options = HashMap<String, OwnedValue>;

#[derive(Debug, PartialEq)]
enum Call {
    Remove(String, String),
    Bind(Vec<String>),
}

type Calls = Arc<Mutex<Vec<Call>>>;

struct Accel {
    calls: Calls,
    actions: Vec<Vec<String>>,
}

#[zbus::interface(name = "org.kde.KGlobalAccel", crate = "ashpd::zbus")]
impl Accel {
    #[zbus(name = "allActionsForComponent")]
    fn actions(&self, query: Vec<String>) -> Vec<Vec<String>> {
        self.actions
            .iter()
            .filter(|row| query == [row[0].as_str(), "", "", ""])
            .cloned()
            .collect()
    }

    #[zbus(name = "unregister")]
    fn unregister(&mut self, component: String, name: String) -> bool {
        self.actions
            .retain(|row| row[0] != component || row[1] != name);
        self.calls
            .lock()
            .unwrap()
            .push(Call::Remove(component, name));
        true
    }
}

struct Shortcuts(Calls);

async fn respond(
    connection: &Connection,
    header: Header<'_>,
    options: Options,
    result: (&str, Value<'_>),
) -> OwnedObjectPath {
    let sender = header.sender().unwrap();
    let id = sender.trim_start_matches(':').replace('.', "_");
    let token = <&str>::try_from(&options["handle_token"]).unwrap();
    let path = format!("/org/freedesktop/portal/desktop/request/{id}/{token}");
    connection
        .emit_signal(
            Some(sender.clone()),
            path.as_str(),
            "org.freedesktop.portal.Request",
            "Response",
            &(0u32, HashMap::from([result])),
        )
        .await
        .unwrap();
    path.try_into().unwrap()
}

#[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts", crate = "ashpd::zbus")]
impl Shortcuts {
    async fn create_session(
        &self,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> OwnedObjectPath {
        let id = header
            .sender()
            .unwrap()
            .trim_start_matches(':')
            .replace('.', "_");
        let token = <&str>::try_from(&options["session_handle_token"]).unwrap();
        let path = format!("/org/freedesktop/portal/desktop/session/{id}/{token}");
        respond(
            connection,
            header,
            options,
            ("session_handle", Value::from(path)),
        )
        .await
    }

    async fn bind_shortcuts(
        &self,
        _session: OwnedObjectPath,
        shortcuts: Vec<(String, Options)>,
        _parent: &str,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> OwnedObjectPath {
        let ids = shortcuts.iter().map(|(id, _)| id.clone()).collect();
        self.0.lock().unwrap().push(Call::Bind(ids));
        let bound = shortcuts
            .into_iter()
            .map(|(id, _)| {
                (
                    id,
                    HashMap::from([
                        ("description", Value::from("New Little Ardia Window")),
                        ("trigger_description", Value::from("Ctrl+J")),
                    ]),
                )
            })
            .collect::<Vec<_>>();
        respond(
            connection,
            header,
            options,
            ("shortcuts", Value::from(bound)),
        )
        .await
    }
}

#[test]
fn apply_unregisters_stale_kde_actions_before_binding_and_when_cleared() {
    let bus = crate::platform::private_bus::PrivateBus::start();
    async_io::block_on(async {
        let app = ui::window::main_app_id(None);
        let chromium = "org.chromium.Chromium";
        let role = HotKeyRole::Little;
        let chord = Chord {
            key_code: 0x6a,
            modifiers: 0x900,
        };
        let current = kde::id(role, chord);
        let old = "little-ardia";
        let action = |owner: &str, name: &str| {
            vec![
                owner.to_owned(),
                name.to_owned(),
                String::new(),
                "New Little Ardia Window".to_owned(),
            ]
        };
        let calls = Calls::default();
        let accel = Accel {
            calls: calls.clone(),
            actions: vec![
                action(&app, old),
                action(&app, &current),
                action(chromium, &current),
                action(&app, "unrelated"),
            ],
        };
        let connect = || zbus::connection::Builder::address(bus.address.as_str()).unwrap();
        let _service = connect()
            .serve_at("/kglobalaccel", accel)
            .unwrap()
            .name("org.kde.kglobalaccel")
            .unwrap()
            .serve_at("/org/freedesktop/portal/desktop", Shortcuts(calls.clone()))
            .unwrap()
            .name("org.freedesktop.portal.Desktop")
            .unwrap()
            .build()
            .await
            .unwrap();
        let portal = GlobalShortcuts::with_connection(connect().build().await.unwrap())
            .await
            .unwrap();
        let mut bound = None;
        let coordinator = Weak::new();
        let register = counted::Counted::new(Op::Register {
            role,
            ticket: 1,
            chord,
        });
        apply(&portal, &coordinator, &mut bound, &[register], true).await;
        assert_eq!(
            *calls.lock().unwrap(),
            [
                Call::Remove(app.clone(), old.into()),
                Call::Remove(chromium.into(), current.clone()),
                Call::Bind(vec![current.clone()]),
            ]
        );
        assert!(bound.is_some());
        calls.lock().unwrap().clear();
        let remove = counted::Counted::new(Op::Unregister { role });
        apply(&portal, &coordinator, &mut bound, &[remove], true).await;
        assert!(bound.is_none());
        assert_eq!(*calls.lock().unwrap(), [Call::Remove(app, current)]);
    });
}
