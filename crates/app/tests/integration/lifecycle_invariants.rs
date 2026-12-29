use std::time::Duration;

#[test]
fn shared_timer_wheel_wakes_translate_sleep_within_independent_deadline() {
    use std::sync::mpsc;

    let (tx, rx) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let result = futures::executor::block_on(app::translate::sleep(Duration::from_millis(15)))
            .map_err(|_| "translate::sleep canceled");
        let _ = tx.send(result);
    });

    let outcome = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("translate::sleep must wake within independent 5s deadline");
    waiter.join().expect("waiter thread joins");
    assert_eq!(outcome, Ok(()), "translate::sleep must resolve Ok(())");
}
