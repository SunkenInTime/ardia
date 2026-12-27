use super::super::super::late_events_tests::{Plugin, WAIT};
use super::*;

fn told_when_a_message_comes(closes: bool, full: bool) -> Vec<(String, String)> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = url::Url::parse(&format!("ws://{}/", listener.local_addr().unwrap())).unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        socket.send(tungstenite::Message::text("late")).unwrap();
        let _ = socket.close(None);
        let ended = loop {
            if let Err(ended) = socket.read() {
                break ended;
            }
        };
        assert!(!transient(&ended), "the connection stayed open: {ended}");
    });
    let plugin = Plugin::start();
    let control: Control = Arc::default();
    let dials = Arc::default();
    let until = Instant::now() + WAIT;
    let socket = connect_socket(&url, &[], &control, &dials, &|| true, until).unwrap();
    if full {
        plugin.keep_busy_with_a_full_queue();
    }
    let still_open = || {
        let open = !control.closing.load(Ordering::Acquire);
        if open {
            let _ = plugin.release.send(());
        }
        open
    };
    let (_outgoing, incoming) = channel();
    let queued = AtomicUsize::new(0);
    run_socket_pump(
        7,
        socket,
        &incoming,
        &queued,
        &control,
        &|| true,
        &|message| {
            control.closing.store(closes, Ordering::Release);
            deliver(&plugin.ctx, message, &still_open);
        },
    );
    cut(&control);
    assert!(control.stream.lock().is_none(), "nothing keeps it open");
    server.join().unwrap();
    let _ = plugin.release.send(());
    plugin.all_told()
}

#[test]
fn a_message_that_was_read_before_the_close_arrives_once_if_there_is_room() {
    let late = [("message".to_owned(), "late".to_owned())];
    assert_eq!(told_when_a_message_comes(true, false), late);
    assert_eq!(told_when_a_message_comes(false, false), late);
}

#[test]
fn a_message_for_a_full_queue_waits_and_arrives_once_unless_the_socket_closes() {
    let late = [("message".to_owned(), "late".to_owned())];
    assert_eq!(told_when_a_message_comes(false, true), late);
    assert_eq!(told_when_a_message_comes(true, true), []);
}
