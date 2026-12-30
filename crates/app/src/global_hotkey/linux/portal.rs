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
use crate::counted;
use crate::global_hotkey::registry::{GlobalShortcut, Presses};
use crate::global_hotkey::search::HotKeyRole;
use crate::global_hotkey::{self, Chord};

#[path = "kde.rs"]
mod kde;

#[derive(Clone, Copy)]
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

type Batch = Vec<counted::Counted<Op>>;

struct Binding {
    consent: counted::Carried,
    role: HotKeyRole,
    ticket: u64,
    id: String,
    chord: Chord,
}

impl Binding {
    fn refuse(&self, coordinator: &Weak<AppCoordinator>) {
        let _counting = self.consent.enter();
        refuse(coordinator, self.role, self.ticket);
    }
}

fn update(bindings: &mut Vec<Binding>, ops: &[counted::Counted<Op>], kde: bool) {
    for op in ops {
        let _counting = op.enter();
        match *op.get() {
            Op::Unregister { role } => bindings.retain(|binding| binding.role != role),
            Op::Register {
                ticket,
                role,
                chord,
            } => {
                let id = if kde {
                    kde::id(role, chord)
                } else {
                    shortcut_id(role).to_owned()
                };
                bindings.push(Binding {
                    consent: counted::carried(),
                    role,
                    ticket,
                    id,
                    chord,
                });
            }
        }
    }
}

struct Live {
    bindings: Vec<Binding>,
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

fn target(bindings: &[Binding], path: &str, signal: &KeySignal) -> Option<(HotKeyRole, u64)> {
    if signal.session != path {
        return None;
    }
    bindings
        .iter()
        .find(|binding| binding.id == signal.id)
        .map(|binding| (binding.role, binding.ticket))
}

pub struct Portal {
    ops: UnboundedSender<Batch>,
    pending: Vec<counted::Counted<Op>>,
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
        Some(Portal {
            ops,
            next: 0,
            pending: Vec::new(),
        })
    }
}

impl GlobalShortcut for Portal {
    type Handle = u64;

    fn register(&mut self, role: HotKeyRole, chord: Chord) -> Option<u64> {
        if self.ops.is_closed() {
            return None;
        }
        self.next += 1;
        let ticket = self.next;
        self.pending.push(counted::Counted::new(Op::Register {
            ticket,
            role,
            chord,
        }));
        Some(ticket)
    }

    fn unregister(&mut self, role: HotKeyRole, _: u64) {
        self.pending
            .push(counted::Counted::new(Op::Unregister { role }));
    }

    fn commit(&mut self) {
        if !self.pending.is_empty()
            && self
                .ops
                .unbounded_send(std::mem::take(&mut self.pending))
                .is_err()
        {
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
    bindings: &mut Vec<Binding>,
    coordinator: &Weak<AppCoordinator>,
) -> ashpd::Result<Option<Live>> {
    let session = portal
        .create_session(CreateSessionOptions::default())
        .await?;
    let shortcuts: Vec<_> = bindings
        .iter()
        .map(|binding| {
            NewShortcut::new(&binding.id, description(binding.role))
                .preferred_trigger(trigger(binding.chord).as_deref())
        })
        .collect();
    let answer = portal
        .bind_shortcuts(&session, &shortcuts, None, BindShortcutsOptions::default())
        .await
        .and_then(|request| request.response());
    if let (Ok(bound), Some(path)) = (&answer, session_path(&session)) {
        bindings.retain(|binding| {
            let accepted = bound
                .shortcuts()
                .iter()
                .any(|shortcut| shortcut.id() == binding.id);
            if !accepted {
                binding.refuse(coordinator);
            }
            accepted
        });
        if !bindings.is_empty() {
            return Ok(Some(Live {
                bindings: std::mem::take(bindings),
                path,
                session,
            }));
        }
    }
    close(&session).await;
    answer?;
    Ok(None)
}

async fn close(session: &Session<GlobalShortcuts>) {
    if let Err(problem) = session.close().await {
        log::debug!("the global shortcut portal didn't close a session: {problem}");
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

fn refuse(coordinator: &Weak<AppCoordinator>, role: HotKeyRole, ticket: u64) {
    hop(coordinator, move |app| revoked(app, role, ticket));
}

async fn refuse_everything(
    coordinator: &Weak<AppCoordinator>,
    mut waiting: UnboundedReceiver<Batch>,
) {
    while let Some(ops) = waiting.next().await {
        for op in ops {
            let _counting = op.enter();
            if let Op::Register { ticket, role, .. } = *op.get() {
                refuse(coordinator, role, ticket);
            }
        }
    }
}

async fn serve(coordinator: Weak<AppCoordinator>, waiting: UnboundedReceiver<Batch>) {
    let kde = kde::desktop(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default());
    let portal = match if kde {
        kde::connect().await
    } else {
        GlobalShortcuts::new().await
    } {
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
            Either::Left((Some(ops), _)) => {
                if kde {
                    presses = Presses::default();
                    apply(&portal, &coordinator, &mut sessions[0], &ops, true).await;
                } else {
                    for op in ops {
                        let role = match *op.get() {
                            Op::Register { role, .. } | Op::Unregister { role } => role,
                        };
                        presses.forget(role);
                        apply(
                            &portal,
                            &coordinator,
                            &mut sessions[role.index()],
                            &[op],
                            false,
                        )
                        .await;
                    }
                }
                continue;
            }
            Either::Right((Some(message), _)) => message,
            Either::Left((None, _)) | Either::Right((None, _)) => return,
        };
        let Some(signal) = key_signal(&message) else {
            continue;
        };
        let Some((role, ticket)) = sessions
            .iter()
            .flatten()
            .find_map(|live| target(&live.bindings, &live.path, &signal))
        else {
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
    bound: &mut Bound,
    ops: &[counted::Counted<Op>],
    kde: bool,
) {
    let mut bindings = if let Some(live) = bound.take() {
        close(&live.session).await;
        live.bindings
    } else {
        Vec::new()
    };
    update(&mut bindings, ops, kde);
    if kde && let Err(problem) = kde::release_stale(portal.connection(), &bindings).await {
        log::debug!("could not release old KDE global shortcuts: {problem}");
    }
    if bindings.is_empty() {
        return;
    }
    match bind(portal, &mut bindings, coordinator).await {
        Ok(live) => *bound = live,
        Err(problem) => log::info!("the global shortcuts portal refused the shortcuts: {problem}"),
    }
    for binding in bindings {
        binding.refuse(coordinator);
    }
}

#[cfg(test)]
#[path = "kde_bus_tests.rs"]
mod kde_bus_tests;

#[cfg(test)]
mod tests {
    use super::{Binding, KeySignal, activation_token, admit, key_signal, shortcut_id, target};
    use crate::global_hotkey::registry::Presses;
    use crate::global_hotkey::search::HotKeyRole;
    use ashpd::zbus;
    use ashpd::zvariant::{ObjectPath, OwnedValue, Str, Value};

    const SESSION: &str = "/org/freedesktop/portal/desktop/session/1_7/new";

    #[test]
    fn joint_bindings_keep_the_consent_of_each_registration() {
        use super::{GlobalShortcut, Portal, counted, unbounded, update};
        let (ops, mut waiting) = unbounded();
        let mut portal = Portal {
            ops,
            pending: Vec::new(),
            next: 0,
        };
        let epochs = [telemetry::Consent::from_epoch("first"), None];
        for (role, epoch) in HotKeyRole::ALL.into_iter().zip(&epochs) {
            telemetry::counts::counting_under(epoch.clone(), || {
                let chord = super::global_hotkey::unmodified(role.id());
                portal.register(role, chord).unwrap();
            });
        }
        portal.commit();
        let mut bindings = Vec::new();
        telemetry::counts::counting_under(telemetry::Consent::from_epoch("worker"), || {
            update(&mut bindings, &waiting.try_recv().unwrap(), true);
        });
        assert_eq!(bindings.len(), epochs.len());
        for (binding, epoch) in bindings.iter().zip(epochs) {
            let _counting = binding.consent.enter();
            assert_eq!(counted::token(), epoch);
        }
    }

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

    fn binding(role: HotKeyRole) -> Binding {
        Binding {
            role,
            consent: crate::counted::carried(),
            ticket: 9,
            id: shortcut_id(role).to_owned(),
            chord: super::global_hotkey::unmodified(0x20),
        }
    }

    fn fires(messages: &[zbus::Message]) -> Vec<bool> {
        let mut presses = Presses::default();
        let bindings = HotKeyRole::ALL.map(binding);
        messages
            .iter()
            .map(|message| {
                let signal = key_signal(message).expect("a key signal");
                let (role, _) = target(&bindings, SESSION, &signal).expect("our shortcut");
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
        let live = [binding(HotKeyRole::Little)];
        assert_eq!(
            target(&live, SESSION, &current),
            Some((HotKeyRole::Little, 9))
        );
        let stale = KeySignal {
            session: "/org/freedesktop/portal/desktop/session/1_7/old".to_owned(),
            ..current.clone()
        };
        assert_eq!(
            target(&live, SESSION, &stale),
            None,
            "a buffered press from the old session must not open Little Ardia"
        );
        assert_eq!(target(&[], SESSION, &current), None);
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
