use super::*;
use crate::linux::open_pickers::OpenPickers;
use futures::{FutureExt as _, channel::mpsc, stream};

const PATH: &str = "/org/freedesktop/portal/desktop/request/1_5/pick";

fn changed(old: &str, new: &str) -> NameOwnerChanged {
    NameOwnerChanged::from_message(
        Message::signal(
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameOwnerChanged",
        )
        .unwrap()
        .build(&(PORTAL, old, new))
        .unwrap(),
    )
    .unwrap()
}

fn response(owner: &str, path: &str, code: u32) -> zbus::Result<Message> {
    let files = HashMap::from([("uris", Value::from(vec!["file:///tmp/choice"]))]);
    Message::signal(path, REQUEST, "Response")?
        .sender(owner)?
        .build(&(code, files))
}

#[test]
fn only_the_service_and_handle_that_accepted_the_dialog_can_answer_or_end_it() {
    for old in ["", ":1.1", ":1.2"] {
        for new in ["", ":1.3"] {
            for sender in [":1.1", ":1.2"] {
                for path in [PATH, "/another"] {
                    let (answers, responses) = mpsc::unbounded();
                    let (owners, changes) = mpsc::unbounded();
                    let mut choice = Box::pin(wait_for_choice(":1.2", PATH, responses, changes));
                    assert!(choice.as_mut().now_or_never().is_none());
                    answers.unbounded_send(response(sender, path, 0)).unwrap();
                    owners.unbounded_send(changed(old, new)).unwrap();
                    let result = choice.as_mut().now_or_never();
                    if sender == ":1.2" && path == PATH {
                        let files = result.unwrap().unwrap().unwrap();
                        assert_eq!(files.uris()[0].as_str(), "file:///tmp/choice");
                    } else if old == ":1.2" {
                        assert_eq!(result.unwrap().unwrap_err().to_string(), STOPPED);
                    } else {
                        assert!(result.is_none());
                        answers.unbounded_send(response(":1.2", PATH, 0)).unwrap();
                        assert!(choice.now_or_never().unwrap().unwrap().is_some());
                    }
                }
            }
        }
    }
}

#[test]
fn cancellation_or_backend_failure_frees_the_window_while_the_portal_stays_up() {
    let window = OpenPickers::default();
    for code in [1, 2] {
        let (answers, responses) = mpsc::unbounded();
        let mut dialog = Box::pin(async {
            let _picker = window.open().unwrap();
            wait_for_choice(":1.2", PATH, responses, stream::pending()).await
        });
        assert!(dialog.as_mut().now_or_never().is_none());
        assert!(window.open().is_err());
        answers
            .unbounded_send(response(":1.2", PATH, code))
            .unwrap();
        assert!(dialog.now_or_never().unwrap().unwrap().is_none());
        assert!(window.open().is_ok());
    }
}

#[test]
fn a_lost_watch_cannot_leave_an_unanswered_dialog_waiting() {
    let choice = wait_for_choice(":1.2", PATH, stream::pending(), stream::empty());
    assert_eq!(
        choice.now_or_never().unwrap().unwrap_err().to_string(),
        STOPPED
    );
}

#[test]
fn an_early_response_and_a_departing_owner_on_a_private_bus() -> Result<()> {
    smol::block_on(select(
        Box::pin(check_dialog_lifecycle()),
        Box::pin(async {
            smol::Timer::after(Duration::from_secs(15)).await;
            anyhow::bail!("timed out waiting for the private portal")
        }),
    ))
    .factor_first()
    .0
}

async fn check_dialog_lifecycle() -> Result<()> {
    use crate::linux::test_bus::TestBus;
    use zbus::{
        connection::Builder,
        zvariant::{ObjectPath, OwnedValue},
    };

    let (_daemon, address) = TestBus::start()?;
    let server = Builder::address(address.as_str())?.build().await?;
    let client = Builder::address(address.as_str())?.build().await?;
    let mut calls = MessageStream::for_match_rule(
        MatchRule::builder().msg_type(Type::MethodCall).build(),
        &server,
        None,
    )
    .await?;
    server.request_name(PORTAL).await?;
    let serve = async {
        for method in ["OpenFile", "SaveFile"] {
            let call = calls.next().await.expect("no request")?;
            let header = call.header();
            assert_eq!(header.member().unwrap().as_str(), method);
            let (_, _, options): (String, String, HashMap<String, OwnedValue>) =
                call.body().deserialize()?;
            assert!(bool::try_from(&options["modal"])?);
            assert!(!<&str>::try_from(&options["handle_token"])?.is_empty());
            if method == "OpenFile" {
                server
                    .emit_signal(
                        Some(header.sender().unwrap().as_str()),
                        PATH,
                        REQUEST,
                        "Response",
                        &(2u32, HashMap::<&str, Value>::new()),
                    )
                    .await?;
            }
            server.reply(&header, &ObjectPath::try_from(PATH)?).await?;
        }
        server.release_name(PORTAL).await?;
        let close = calls.next().await.expect("no close")?;
        let header = close.header();
        assert_eq!(header.member().unwrap().as_str(), "Close");
        assert_eq!(header.path().unwrap().as_str(), PATH);
        assert_eq!(
            header.destination().unwrap().as_str(),
            server.unique_name().unwrap().as_str()
        );
        anyhow::Ok(())
    };
    let ask = async {
        let open = choose_on(&client, "OpenFile", None, "Open", HashMap::new()).await?;
        assert!(open.is_none());
        let save = choose_on(&client, "SaveFile", None, "Save", HashMap::new()).await;
        assert_eq!(save.unwrap_err().to_string(), STOPPED);
        anyhow::Ok(())
    };
    futures::try_join!(serve, ask)?;
    Ok(())
}
