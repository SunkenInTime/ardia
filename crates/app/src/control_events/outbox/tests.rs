use serde_json::{Value, json};

use super::*;

const PAD: usize = 100;

fn event(id: u64, pad: usize) -> String {
    json!({ "event": "e", "id": id, "pad": "x".repeat(pad) }).to_string()
}

fn decide(id: u64, pad: usize) -> String {
    json!({ "decide": format!("d{id}"), "id": id, "pad": "x".repeat(pad) }).to_string()
}

fn send(outbox: &Outbox, line: String) -> Sent {
    let sent = outbox.send(Counted::new(line));
    let held = outbox.held.lock();
    let kept: usize = held.lines.iter().map(Waiting::bytes).sum();
    assert_eq!(kept, held.bytes, "the count matches what is really kept");
    assert!(held.bytes <= outbox.limits.bytes && held.events <= outbox.limits.events);
    sent
}

fn read(outbox: &Outbox) -> Value {
    let line = outbox.next().expect("open").into_inner();
    assert!(line.len() < LINE_BYTE_LIMIT);
    serde_json::from_str(&line).expect("still JSON")
}

#[test]
fn a_reader_that_falls_behind_keeps_the_newest_events_and_learns_how_many_it_missed() {
    let outbox = Outbox::within(CLIENT);
    assert_eq!(send(&outbox, decide(0, PAD)), Sent::Queued);
    for id in 1..=50 {
        assert_eq!(send(&outbox, event(id, 1000 * 1024)), Sent::Queued);
    }
    assert_eq!(read(&outbox)["decide"], "d0", "a question is never dropped");
    let first = read(&outbox);
    let missed = first["dropped"].as_u64().expect("the marker");
    assert!(missed >= 17, "{missed}");
    assert_eq!(first["id"], missed + 1);
    for id in missed + 2..=50 {
        let next = read(&outbox);
        assert_eq!(next["id"], id);
        assert!(next.get("dropped").is_none(), "each loss is told once");
    }
}

#[test]
fn small_events_are_limited_by_count_and_say_so_too() {
    let outbox = Outbox::within(CLIENT);
    for id in 1..=CLIENT.events as u64 + 3 {
        assert_eq!(send(&outbox, event(id, 0)), Sent::Queued);
    }
    let first = read(&outbox);
    assert_eq!((&first["dropped"], &first["id"]), (&json!(3), &json!(4)));
}

#[test]
fn closing_frees_the_lines_and_wakes_the_writer() {
    let outbox = std::sync::Arc::new(Outbox::within(CLIENT));
    let writer = std::thread::spawn({
        let outbox = outbox.clone();
        move || outbox.next().is_none()
    });
    outbox.close();
    assert!(writer.join().expect("joined"));
    assert_eq!(send(&outbox, event(1, PAD)), Sent::Closed);
    assert_eq!(outbox.held.lock().lines.len(), 0);
}

#[test]
fn every_short_run_stays_within_both_limits_and_accounts_for_every_event() {
    const STEPS: [&str; 5] = ["event", "large event", "question", "large question", "read"];
    const LENGTH: u32 = 6;
    let small = std::mem::size_of::<Waiting>() + event(1, 0).len();
    let limits = Limits {
        events: 2,
        bytes: small * 4,
    };
    for run in 0..STEPS.len().pow(LENGTH) {
        let outbox = Outbox::within(limits);
        let (mut events, mut asked) = (0, Vec::new());
        let (mut seen, mut answered) = (0, Vec::new());
        let mut take = || {
            let line = read(&outbox);
            let id = line["id"].as_u64().expect("an id");
            if line.get("decide").is_some() {
                answered.push(id);
                return;
            }
            let missed = line["dropped"].as_u64().unwrap_or(0);
            assert_eq!(id, seen + missed + 1, "run {run}: {line}");
            seen = id;
        };
        for at in 0..LENGTH {
            let step = STEPS[run / STEPS.len().pow(at) % STEPS.len()];
            let pad = if step.starts_with("large") { small } else { 0 };
            if step == "read" {
                if !outbox.held.lock().lines.is_empty() {
                    take();
                }
            } else if step.ends_with("event") {
                events += 1;
                send(&outbox, event(events, pad));
            } else {
                let id = u64::from(at);
                if send(&outbox, decide(id, pad)) == Sent::Queued {
                    asked.push(id);
                }
            }
        }
        while !outbox.held.lock().lines.is_empty() {
            take();
        }
        send(&outbox, event(events + 1, 0));
        take();
        assert_eq!(
            seen,
            events + 1,
            "run {run}: a loss is told with the next event"
        );
        assert_eq!(
            answered, asked,
            "run {run}: every queued question arrives in order"
        );
    }
}
