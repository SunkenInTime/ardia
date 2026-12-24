use std::sync::Weak;

use ashpd::desktop::global_shortcuts::{
    Activated, BindShortcutsOptions, Deactivated, GlobalShortcuts, NewShortcut,
};
use ashpd::desktop::{CreateSessionOptions, Session};
use ashpd::zbus;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::future::Either;

use super::{hop, pressed, revoked};
use crate::coordinator::AppCoordinator;
use crate::global_hotkey::registry::{GlobalShortcut, Presses};
use crate::global_hotkey::search::HotKeyRole;
use crate::global_hotkey::{self, Chord};

enum Op {
    Register {
        ticket: u64,
        role: HotKeyRole,
        chord: Chord,
    },
    Unregister {
        role: HotKeyRole,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySignal {
    pub session: String,
    pub id: String,
    pub down: bool,
    pub token: Option<String>,
}

struct Live {
    ticket: u64,
    path: String,
    session: Session<GlobalShortcuts>,
}

type Bound = Option<Live>;

fn session_path(session: &Session<GlobalShortcuts>) -> Option<String> {
    serde_json::to_value(session)
        .ok()?
        .as_str()
        .map(str::to_owned)
}

pub fn ticket_for(live: Option<(u64, &str)>, signal: &KeySignal) -> Option<u64> {
    let (ticket, path) = live?;
    (path == signal.session).then_some(ticket)
}

pub struct Portal {
    ops: UnboundedSender<Op>,
    next: u64,
}

impl Portal {
    pub fn start(coordinator: Weak<AppCoordinator>) -> Option<Self> {
        let (ops, waiting) = unbounded();
        let started = crate::counted::thread_under(
            "ardia-global-shortcuts",
            crate::counted::token(),
            move || async_io::block_on(serve(coordinator, waiting)),
        );
        if let Err(problem) = started {
            log::warn!("the global shortcut portal thread didn't start: {problem}");
            return None;
        }
        Some(Portal { ops, next: 0 })
    }
}

impl GlobalShortcut for Portal {
    type Handle = u64;

    fn register(&mut self, role: HotKeyRole, chord: Chord) -> Option<u64> {
        self.next += 1;
        let ticket = self.next;
        self.ops
            .unbounded_send(Op::Register {
                ticket,
                role,
                chord,
            })
            .ok()?;
        Some(ticket)
    }

    fn unregister(&mut self, role: HotKeyRole, _: u64) {
        if self.ops.unbounded_send(Op::Unregister { role }).is_err() {
            log::debug!("the global shortcut portal thread has stopped");
        }
    }
}

const fn shortcut_id(role: HotKeyRole) -> &'static str {
    match role {
        HotKeyRole::Little => "little-ardia",
        HotKeyRole::Search => "search-with-little-ardia",
    }
}

const fn description(role: HotKeyRole) -> &'static str {
    match role {
        HotKeyRole::Little => "New Little Ardia Window",
        HotKeyRole::Search => "Search with Little Ardia",
    }
}

fn role_of(id: &str) -> Option<HotKeyRole> {
    HotKeyRole::ALL
        .into_iter()
        .find(|role| shortcut_id(*role) == id)
}

fn key_name(keysym: u32) -> Option<String> {
    let name = xkeysym::Keysym::new(keysym).name()?;
    Some(name.strip_prefix("XK_").unwrap_or(name).to_owned())
}

pub fn trigger(chord: Chord) -> Option<String> {
    let has = |bit: u32| chord.modifiers & bit != 0;
    let mut parts: Vec<String> = [
        (global_hotkey::MOD_COMMAND, "CTRL"),
        (global_hotkey::MOD_OPTION, "ALT"),
        (global_hotkey::MOD_SHIFT, "SHIFT"),
        (global_hotkey::MOD_CONTROL, "LOGO"),
    ]
    .into_iter()
    .filter(|(bit, _)| has(*bit))
    .map(|(_, name)| name.to_owned())
    .collect();
    parts.push(key_name(chord.key_code)?);
    Some(parts.join("+"))
}

async fn bind(
    portal: &GlobalShortcuts,
    role: HotKeyRole,
    chord: Chord,
) -> ashpd::Result<Option<Session<GlobalShortcuts>>> {
    let session = portal
        .create_session(CreateSessionOptions::default())
        .await?;
    let preferred = trigger(chord);
    let shortcut = NewShortcut::new(shortcut_id(role), description(role))
        .preferred_trigger(preferred.as_deref());
    let answer = portal
        .bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default())
        .await?
        .response();
    let bound = answer.is_ok_and(|bound| {
        bound
            .shortcuts()
            .iter()
            .any(|shortcut| shortcut.id() == shortcut_id(role))
    });
    if bound {
        return Ok(Some(session));
    }
    close(&session).await;
    Ok(None)
}

async fn close(session: &Session<GlobalShortcuts>) {
    if let Err(problem) = session.close().await {
        log::debug!("the global shortcut portal didn't close a session: {problem}");
    }
}

async fn release(bound: &mut Bound) {
    if let Some(live) = bound.take() {
        close(&live.session).await;
    }
}

fn activation_token(
    options: &std::collections::HashMap<String, ashpd::zvariant::OwnedValue>,
) -> Option<String> {
    let token = <&str>::try_from(options.get("activation_token")?).ok()?;
    (!token.is_empty()).then(|| token.to_owned())
}

pub fn key_signal(message: &zbus::Message) -> Option<KeySignal> {
    let body = message.body();
    match message.header().member()?.as_str() {
        "Activated" => {
            let press: Activated = body.deserialize().ok()?;
            Some(KeySignal {
                session: press.session_handle().as_str().to_owned(),
                id: press.shortcut_id().to_owned(),
                down: true,
                token: activation_token(press.options()),
            })
        }
        "Deactivated" => {
            let release: Deactivated = body.deserialize().ok()?;
            Some(KeySignal {
                session: release.session_handle().as_str().to_owned(),
                id: release.shortcut_id().to_owned(),
                down: false,
                token: None,
            })
        }
        _ => None,
    }
}

pub fn admit(presses: &mut Presses, role: HotKeyRole, signal: &KeySignal) -> bool {
    if signal.down {
        presses.pressed(role)
    } else {
        presses.released(role);
        false
    }
}

async fn refuse_everything(coordinator: &Weak<AppCoordinator>, mut waiting: UnboundedReceiver<Op>) {
    while let Some(op) = waiting.next().await {
        if let Op::Register { ticket, role, .. } = op {
            hop(coordinator, move |app| revoked(app, role, ticket));
        }
    }
}

async fn serve(coordinator: Weak<AppCoordinator>, waiting: UnboundedReceiver<Op>) {
    let portal = match GlobalShortcuts::new().await {
        Ok(portal) => portal,
        Err(problem) => {
            log::info!("the desktop has no global shortcuts portal: {problem}");
            return refuse_everything(&coordinator, waiting).await;
        }
    };
    let mut keys = match portal.receive_all_signals().await {
        Ok(signals) => signals,
        Err(problem) => {
            log::info!("the global shortcuts portal didn't report presses: {problem}");
            return refuse_everything(&coordinator, waiting).await;
        }
    };
    let mut waiting = waiting;
    let mut sessions: [Bound; 2] = [None, None];
    let mut presses = Presses::default();
    loop {
        let message = match futures::future::select(waiting.next(), keys.next()).await {
            Either::Left((Some(op), _)) => {
                apply(&portal, &coordinator, &mut sessions, &mut presses, op).await;
                continue;
            }
            Either::Right((Some(message), _)) => message,
            Either::Left((None, _)) | Either::Right((None, _)) => return,
        };
        let Some(signal) = key_signal(&message) else {
            continue;
        };
        let Some(role) = role_of(&signal.id) else {
            continue;
        };
        let live = sessions[role.index()]
            .as_ref()
            .map(|live| (live.ticket, live.path.as_str()));
        let Some(ticket) = ticket_for(live, &signal) else {
            continue;
        };
        if admit(&mut presses, role, &signal) {
            let token = signal.token;
            hop(&coordinator, move |app| pressed(app, role, ticket, token));
        }
    }
}

async fn apply(
    portal: &GlobalShortcuts,
    coordinator: &Weak<AppCoordinator>,
    sessions: &mut [Bound; 2],
    presses: &mut Presses,
    op: Op,
) {
    match op {
        Op::Register {
            ticket,
            role,
            chord,
        } => {
            release(&mut sessions[role.index()]).await;
            presses.forget(role);
            match bind(portal, role, chord).await {
                Ok(Some(session)) => match session_path(&session) {
                    Some(path) => {
                        sessions[role.index()] = Some(Live {
                            ticket,
                            path,
                            session,
                        })
                    }
                    None => {
                        close(&session).await;
                        hop(coordinator, move |app| revoked(app, role, ticket));
                    }
                },
                Ok(None) => hop(coordinator, move |app| revoked(app, role, ticket)),
                Err(problem) => {
                    log::info!("the global shortcuts portal refused a shortcut: {problem}");
                    hop(coordinator, move |app| revoked(app, role, ticket));
                }
            }
        }
        Op::Unregister { role } => {
            release(&mut sessions[role.index()]).await;
            presses.forget(role);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KeySignal, activation_token, admit, key_signal, role_of, shortcut_id, ticket_for};
    use crate::global_hotkey::registry::Presses;
    use crate::global_hotkey::search::HotKeyRole;
    use ashpd::zbus;
    use ashpd::zvariant::{ObjectPath, OwnedValue, Str, Value};

    const SESSION: &str = "/org/freedesktop/portal/desktop/session/1_7/new";

    fn sent(name: &str, role: HotKeyRole, at: u64) -> zbus::Message {
        let options = std::collections::HashMap::from([("activation_token", Value::from("xdg"))]);
        let session = ObjectPath::try_from(SESSION).expect("a session path");
        zbus::Message::signal(
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.GlobalShortcuts",
            name,
        )
        .and_then(|signal| signal.build(&(session, shortcut_id(role), at, options)))
        .expect("a portal signal")
    }

    fn signal(role: HotKeyRole, down: bool) -> KeySignal {
        KeySignal {
            session: SESSION.to_owned(),
            id: shortcut_id(role).to_owned(),
            down,
            token: down.then(|| "xdg".to_owned()),
        }
    }

    fn fires(messages: &[zbus::Message]) -> Vec<bool> {
        let mut presses = Presses::default();
        messages
            .iter()
            .map(|message| {
                let signal = key_signal(message).expect("a key signal");
                let role = role_of(&signal.id).expect("our shortcut");
                admit(&mut presses, role, &signal)
            })
            .collect()
    }

    #[test]
    fn every_press_fires_on_a_desktop_that_sends_zero_for_every_time() {
        use HotKeyRole::Search;
        let press = || sent("Activated", Search, 0);
        let release = || sent("Deactivated", Search, 0);
        assert_eq!(
            fires(&[press(), release(), press(), release(), press()]),
            [true, false, true, false, true]
        );
        assert_eq!(
            fires(&[press(), press(), press(), release(), press()]),
            [true, false, false, false, true],
            "a held key still counts as one press"
        );
    }

    #[test]
    fn overlapping_presses_fire_in_the_order_they_arrive_whatever_their_times_say() {
        use HotKeyRole::{Little, Search};
        for times in [[0; 5], [1, 2, 3, 4, 5], [5, 4, 3, 2, 1]] {
            let messages = [
                sent("Activated", Little, times[0]),
                sent("Activated", Search, times[1]),
                sent("Deactivated", Search, times[2]),
                sent("Deactivated", Little, times[3]),
                sent("Activated", Search, times[4]),
            ];
            assert_eq!(fires(&messages), [true, true, false, false, true]);
        }
    }

    #[test]
    fn only_presses_and_releases_are_read_from_the_portal() {
        for role in HotKeyRole::ALL {
            assert_eq!(
                key_signal(&sent("Activated", role, 7)),
                Some(signal(role, true))
            );
            assert_eq!(
                key_signal(&sent("Deactivated", role, 7)),
                Some(signal(role, false))
            );
            assert_eq!(key_signal(&sent("ShortcutsChanged", role, 7)), None);
        }
    }

    #[test]
    fn a_signal_from_a_replaced_session_never_reaches_the_new_binding() {
        let current = signal(HotKeyRole::Little, true);
        let live = Some((9, current.session.as_str()));
        assert_eq!(ticket_for(live, &current), Some(9));
        let stale = KeySignal {
            session: "/org/freedesktop/portal/desktop/session/1_7/old".to_owned(),
            ..current.clone()
        };
        assert_eq!(
            ticket_for(live, &stale),
            None,
            "a buffered press from the old session must not open Little Ardia"
        );
        assert_eq!(ticket_for(None, &current), None);
    }

    #[test]
    fn the_activation_token_is_read_from_the_press_options() {
        let options = std::collections::HashMap::from([(
            "activation_token".to_owned(),
            OwnedValue::from(Str::from("xdg-token")),
        )]);
        assert_eq!(activation_token(&options).as_deref(), Some("xdg-token"));
        let empty = std::collections::HashMap::from([(
            "activation_token".to_owned(),
            OwnedValue::from(Str::from("")),
        )]);
        assert_eq!(activation_token(&empty), None);
        assert_eq!(activation_token(&std::collections::HashMap::new()), None);
    }
}
