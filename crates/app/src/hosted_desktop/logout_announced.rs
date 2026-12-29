use std::sync::Weak;

use futures_lite::StreamExt;
use oo7::zbus;

use super::session_end::{save_for_an_announced_end, session_goes_on};
use crate::coordinator::AppCoordinator;

const MANAGER: &str = "org.gnome.SessionManager";
const MANAGER_PATH: &str = "/org/gnome/SessionManager";
const CLIENT: &str = "org.gnome.SessionManager.ClientPrivate";
const APP_ID: &str = "ardia";
const ROOM_FOR_EVERY_PROGRAMS_SIGNALS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Session {
    Ends,
    GoesOn,
}

pub(crate) fn save_first(app: Weak<AppCoordinator>) {
    let started = crate::counted::thread_under(
        "ardia-logout-announced",
        crate::counted::token(),
        move || {
            let told = |session| match session {
                Session::Ends => save_for_an_announced_end(&app),
                Session::GoesOn => session_goes_on(&app),
            };
            if let Err(problem) = async_io::block_on(listen(None, told)) {
                log::info!("the desktop doesn't announce a logout: {problem}");
            }
        },
    );
    if let Err(problem) = started {
        log::warn!("couldn't listen for the desktop's logout: {problem}");
    }
}

async fn listen(bus: Option<&str>, told: impl Fn(Session)) -> zbus::Result<()> {
    let bus = match bus {
        Some(address) => zbus::connection::Builder::address(address)?.build().await?,
        None => zbus::Connection::session().await?,
    };
    let manager = zbus::fdo::DBusProxy::new(&bus)
        .await?
        .get_name_owner(MANAGER.try_into()?)
        .await?;
    let from_the_manager = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(manager.as_str())?
        .interface(CLIENT)?
        .build();
    let mut heard = zbus::MessageStream::for_match_rule(
        from_the_manager,
        &bus,
        Some(ROOM_FOR_EVERY_PROGRAMS_SIGNALS),
    )
    .await?;
    let registered = bus
        .call_method(
            Some(manager.as_str()),
            MANAGER_PATH,
            Some(MANAGER),
            "RegisterClient",
            &(APP_ID, ""),
        )
        .await?;
    let client: zbus::zvariant::OwnedObjectPath = registered.body().deserialize()?;
    let mut ends = false;
    while let Some(message) = heard.next().await {
        let message = message?;
        let header = message.header();
        if header.path().map(|path| path.as_str()) != Some(client.as_str()) {
            continue;
        }
        match header.member().map(|member| member.as_str()) {
            Some("QueryEndSession") => {}
            Some("EndSession") => {
                ends = true;
                told(Session::Ends);
            }
            Some("CancelEndSession") => {
                if std::mem::take(&mut ends) {
                    told(Session::GoesOn);
                }
                continue;
            }
            _ => continue,
        }
        let ready = (true, "");
        let answered = bus
            .call_method(
                Some(manager.as_str()),
                client.as_str(),
                Some(CLIENT),
                "EndSessionResponse",
                &ready,
            )
            .await;
        if let Err(problem) = answered {
            log::warn!("the desktop didn't take the answer about its logout: {problem}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::Duration;

    use super::*;
    use crate::platform::private_bus::PrivateBus;

    const GIVE_UP: Duration = Duration::from_secs(60);
    const OUR_CLIENT: &str = "/org/gnome/SessionManager/Client7";

    #[derive(Debug, PartialEq)]
    enum Seen {
        Registered,
        Told(Session),
        Answered(bool),
    }

    fn connect(bus: &PrivateBus) -> zbus::Connection {
        async_io::block_on(async {
            zbus::connection::Builder::address(bus.address.as_str())
                .unwrap()
                .build()
                .await
                .unwrap()
        })
    }

    struct Desktop {
        bus: PrivateBus,
        manager: zbus::Connection,
        seen: Receiver<Seen>,
    }

    impl Desktop {
        fn with_ardia_listening() -> Desktop {
            Desktop::with_ardia_saving(|| {})
        }

        fn with_ardia_saving(save: impl Fn() + Send + 'static) -> Desktop {
            let bus = PrivateBus::start();
            let (see, seen) = channel();
            let manager = connect(&bus);
            async_io::block_on(manager.request_name(MANAGER)).unwrap();
            manage(manager.clone(), see.clone());
            let address = bus.address.clone();
            std::thread::spawn(move || {
                let told = |session| {
                    see.send(Seen::Told(session)).unwrap();
                    if session == Session::Ends {
                        save();
                    }
                };
                let _ = async_io::block_on(listen(Some(&address), told));
            });
            assert_eq!(seen.recv_timeout(GIVE_UP), Ok(Seen::Registered));
            Desktop { bus, manager, seen }
        }

        fn says(&self, from: &zbus::Connection, path: &str, what: &str) {
            let to_everybody = None::<&str>;
            let sent = from.emit_signal(to_everybody, path, CLIENT, what, &(0_u32,));
            async_io::block_on(sent).unwrap();
        }

        fn sees(&self) -> Seen {
            self.seen.recv_timeout(GIVE_UP).unwrap()
        }
    }

    fn manage(manager: zbus::Connection, see: Sender<Seen>) {
        let mut calls = zbus::MessageStream::from(&manager);
        std::thread::spawn(move || {
            async_io::block_on(async {
                while let Some(Ok(call)) = calls.next().await {
                    let header = call.header();
                    match header.member().map(|member| member.as_str()) {
                        Some("RegisterClient") => {
                            let path = zbus::zvariant::ObjectPath::try_from(OUR_CLIENT).unwrap();
                            manager.reply(&header, &path).await.unwrap();
                            see.send(Seen::Registered).unwrap();
                        }
                        Some("EndSessionResponse") => {
                            assert_eq!(header.path().unwrap().as_str(), OUR_CLIENT);
                            let (ready, _): (bool, String) = call.body().deserialize().unwrap();
                            manager.reply(&header, &()).await.unwrap();
                            see.send(Seen::Answered(ready)).unwrap();
                        }
                        _ => {}
                    }
                }
            });
        });
    }

    #[test]
    fn a_logout_waits_for_the_save_and_the_question_before_it_does_not() {
        let desktop = Desktop::with_ardia_listening();
        for _ in 0..2 {
            desktop.says(&desktop.manager, OUR_CLIENT, "QueryEndSession");
            assert_eq!(desktop.sees(), Seen::Answered(true));
        }
        desktop.says(&desktop.manager, OUR_CLIENT, "EndSession");
        assert_eq!(desktop.sees(), Seen::Told(Session::Ends));
        assert_eq!(desktop.sees(), Seen::Answered(true));
    }

    #[test]
    fn a_logout_called_off_after_its_end_was_announced_is_taken_back_once() {
        let desktop = Desktop::with_ardia_listening();
        for _ in 0..2 {
            desktop.says(&desktop.manager, OUR_CLIENT, "EndSession");
            assert_eq!(desktop.sees(), Seen::Told(Session::Ends));
            assert_eq!(desktop.sees(), Seen::Answered(true));
            for _ in 0..2 {
                desktop.says(&desktop.manager, OUR_CLIENT, "CancelEndSession");
            }
            assert_eq!(desktop.sees(), Seen::Told(Session::GoesOn));
        }
    }

    #[test]
    fn only_the_session_manager_can_announce_a_logout_and_only_to_our_client() {
        let desktop = Desktop::with_ardia_listening();
        let stranger = connect(&desktop.bus);
        desktop.says(&stranger, OUR_CLIENT, "EndSession");
        desktop.says(&desktop.manager, "/somebody/else", "EndSession");
        desktop.says(&desktop.manager, OUR_CLIENT, "CancelEndSession");
        desktop.says(&desktop.manager, OUR_CLIENT, "QueryEndSession");
        assert_eq!(desktop.sees(), Seen::Answered(true));
    }

    #[test]
    fn signals_for_many_other_programs_during_the_save_do_not_block_the_listening() {
        let (saved, wait_for_the_save) = channel();
        let desktop = Desktop::with_ardia_saving(move || wait_for_the_save.recv().unwrap());
        desktop.says(&desktop.manager, OUR_CLIENT, "EndSession");
        assert_eq!(desktop.sees(), Seen::Told(Session::Ends));
        for _ in 0..300 {
            desktop.says(&desktop.manager, "/somebody/else", "EndSession");
        }
        saved.send(()).unwrap();
        assert_eq!(desktop.sees(), Seen::Answered(true));
        desktop.says(&desktop.manager, OUR_CLIENT, "CancelEndSession");
        assert_eq!(desktop.sees(), Seen::Told(Session::GoesOn));
    }

    #[test]
    fn a_desktop_without_a_session_manager_ends_the_listening_at_once() {
        let bus = PrivateBus::start();
        let ended = async_io::block_on(listen(Some(&bus.address), |told| panic!("{told:?}")));
        assert!(ended.is_err());
    }
}
