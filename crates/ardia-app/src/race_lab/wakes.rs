use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::coordinator::AppCoordinator;

use super::{Lab, LabOptions};

fn chain(app: &AppCoordinator, left: usize) {
    if left == 0 {
        return;
    }
    app.post(move |app| chain(app, left - 1));
}

#[test]
fn class6_a_pump_that_leaves_work_always_asks_for_another() {
    let lab = Lab::new(LabOptions::default());
    let mut lost = Vec::new();
    for length in [1usize, 8, 15, 16, 17, 40] {
        lab.settle();
        chain(&lab.app, length);
        let before = lab.wakes.load(Ordering::Relaxed);
        lab.app.pump();
        let after = lab.wakes.load(Ordering::Relaxed);
        let more = lab.app.pump().jobs;
        if more > 0 && after == before {
            lost.push(length);
        }
    }
    assert!(
        lost.is_empty(),
        "chains of {lost:?} posts left work after a pump with no wake"
    );
}

#[test]
fn class6_posts_from_workers_during_a_pump_wake_the_shell() {
    let lab = Lab::new(LabOptions::default());
    let app = Arc::clone(&lab.app);
    let (go, ready) = std::sync::mpsc::channel::<()>();
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        let _ = ready.recv();
        app.post(|_| {});
        let _ = done.send(());
    });
    lab.settle();
    let before = lab.wakes.load(Ordering::Relaxed);
    let _ = go.send(());
    let _ = finished.recv_timeout(super::GIVE_UP);
    let _ = worker.join();
    assert!(
        lab.wakes.load(Ordering::Relaxed) > before,
        "a worker post never woke the shell"
    );
    assert!(lab.app.pump().jobs > 0, "the worker's job was lost");
}
