use std::time::{Duration, Instant};

use super::*;
use crate::message::LossReason;
use crate::surface::SurfaceHandle;

const ROOM_AFTER: Duration = Duration::from_millis(200);
const PROMPT: Duration = Duration::from_millis(20);
const TRIES: usize = 10;
const HANG_GUARD: Duration = Duration::from_secs(10);

fn navigate(tab: u64) -> Command {
    Command::Navigate {
        tab,
        url: "https://ardia.dev/".into(),
    }
}

fn started(replacing: Option<LossReason>) -> EngineEvent {
    EngineEvent::Started {
        replacing,
        pages: Vec::new(),
    }
}

fn announce(host: &HostSide, epoch: u64) {
    assert!(
        host.lifecycle
            .try_send(Stamped {
                epoch: EngineEpoch(epoch),
                value: started(None),
            })
            .is_ok()
    );
}

#[test]
fn an_engine_event_never_overtakes_its_started_notice() {
    let (mut client, host) = connect(1, 16);
    host.published_epoch.store(1, Ordering::Release);
    assert!(
        host.events
            .try_send(Stamped {
                epoch: EngineEpoch(1),
                value: EngineEvent::Ready,
            })
            .is_ok()
    );
    let mut out = Vec::new();
    let summary = client.poll_events(&mut out, 16);
    assert!(
        out.is_empty(),
        "Ready reached the UI before Started: {out:?}"
    );
    assert_eq!(summary.delivered, 0);

    announce(&host, 1);
    client.poll_events(&mut out, 16);
    let values: Vec<_> = out.iter().map(|event| event.value.clone()).collect();
    assert_eq!(values, vec![started(None), EngineEvent::Ready]);

    out.clear();
    assert!(
        host.events
            .try_send(Stamped {
                epoch: EngineEpoch(2),
                value: EngineEvent::Ready,
            })
            .is_ok()
    );
    host.published_epoch.store(3, Ordering::Release);
    announce(&host, 3);
    let summary = client.poll_events(&mut out, 16);
    assert_eq!(
        (summary.delivered, summary.dropped_stale),
        (1, 1),
        "an event whose Started never came is dropped once a newer engine is announced"
    );
}

fn arrives_within<T>(limit: Duration, answers: &Receiver<T>) -> Option<T> {
    let started = Instant::now();
    loop {
        match answers.try_recv() {
            Ok(answer) => return Some(answer),
            Err(TryRecvError::Empty) if started.elapsed() < limit => std::thread::yield_now(),
            Err(_) => return None,
        }
    }
}

fn answer_before_the_queue_has_room() -> Option<(
    EngineClient,
    HostSide,
    Result<CommandSeq, BackpressureError>,
)> {
    let (mut client, host) = connect(2, 4);
    assert_eq!(client.submit_command(navigate(1)), Ok(CommandSeq(1)));
    assert_eq!(client.submit_command(navigate(2)), Ok(CommandSeq(2)));
    let (begun_tx, begun_rx) = sync_channel(1);
    let (done_tx, done_rx) = sync_channel(1);
    std::thread::spawn(move || {
        let _ = begun_tx.try_send(());
        let started = Instant::now();
        let answer = client.submit_command(navigate(3));
        let prompt = started.elapsed() < PROMPT;
        let _ = done_tx.try_send((client, answer, prompt));
    });
    assert!(
        arrives_within(HANG_GUARD, &begun_rx).is_some(),
        "the submitting thread never started"
    );
    if let Some((client, answer, prompt)) = arrives_within(ROOM_AFTER, &done_rx) {
        return prompt.then_some((client, host, answer));
    }
    assert!(host.commands.try_recv().is_ok());
    assert!(
        arrives_within(HANG_GUARD, &done_rx).is_some(),
        "submit_command never returned"
    );
    None
}

#[test]
fn a_full_queue_refuses_at_once_instead_of_waiting_for_the_engine() {
    let Some((mut client, host, refused)) =
        (0..TRIES).find_map(|_| answer_before_the_queue_has_room())
    else {
        unreachable!("submit_command never answered promptly while the queue was full")
    };
    assert_eq!(refused, Err(BackpressureError::Full(navigate(3))));
    assert!(host.commands.try_recv().is_ok());
    assert_eq!(client.submit_command(navigate(3)), Ok(CommandSeq(3)));
    drop(host);
    assert_eq!(
        client.submit_command(navigate(4)),
        Err(BackpressureError::Disconnected(navigate(4)))
    );
}

#[test]
fn events_from_an_engine_the_host_already_replaced_are_dropped() {
    let (mut client, host) = connect(1, 16);
    let send = |epoch: u64, value: EngineEvent| {
        host.events
            .try_send(Stamped {
                epoch: EngineEpoch(epoch),
                value,
            })
            .is_ok()
    };
    host.published_epoch.store(1, Ordering::Release);
    announce(&host, 1);
    assert!(send(1, EngineEvent::Ready));
    assert!(send(1, EngineEvent::CommandAck { seq: 1 }));
    let mut out = Vec::new();
    let summary = client.poll_events(&mut out, 16);
    assert_eq!(
        (
            summary.delivered,
            summary.dropped_stale,
            summary.epoch_advanced
        ),
        (3, 0, true)
    );

    host.published_epoch.store(2, Ordering::Release);
    assert!(send(1, EngineEvent::CommandAck { seq: 2 }));
    assert!(
        host.lifecycle
            .try_send(Stamped {
                epoch: EngineEpoch(2),
                value: started(Some(LossReason::Hung)),
            })
            .is_ok()
    );
    assert!(send(
        1,
        EngineEvent::NavigationCommitted {
            tab: 1,
            url: "https://stale.example/".into()
        }
    ));
    assert!(send(2, EngineEvent::Ready));
    out.clear();
    let summary = client.poll_events(&mut out, 16);
    assert_eq!((summary.delivered, summary.dropped_stale), (2, 2));
    assert!(out.iter().all(|event| event.epoch == EngineEpoch(2)));
    assert_eq!(client.dropped_stale_total(), 2);
}

#[test]
fn a_surface_from_a_replaced_engine_is_never_shown() {
    let (mut client, host) = connect(1, 16);
    let surface = |epoch: u64, frame_seq: u64| SurfaceFrame {
        epoch: EngineEpoch(epoch),
        tab: 1,
        frame_seq,
        handle: SurfaceHandle::MacOsCaContext {
            context_id: epoch as u32,
            width: 10,
            height: 10,
            scale_bits: 1.0f32.to_bits(),
        },
    };
    announce(&host, 1);
    assert!(
        host.events
            .try_send(Stamped {
                epoch: EngineEpoch(1),
                value: EngineEvent::Surface(surface(1, 1))
            })
            .is_ok()
    );
    let mut out = Vec::new();
    assert!(client.poll_events(&mut out, 16).surface_updated);
    out.clear();
    assert_eq!(client.latest_surface_frame(1), Some(surface(1, 1)));
    host.published_epoch.store(2, Ordering::Release);
    assert!(
        host.events
            .try_send(Stamped {
                epoch: EngineEpoch(1),
                value: EngineEvent::Surface(surface(1, 2))
            })
            .is_ok()
    );
    let summary = client.poll_events(&mut out, 16);
    assert!(!summary.surface_updated);
    assert_eq!(client.latest_surface_frame(1), None);
    assert!(out.is_empty());
}

#[test]
fn a_surface_queued_before_a_tab_closed_never_brings_it_back() {
    let (mut client, host) = connect(4, 16);
    host.published_epoch.store(1, Ordering::Release);
    announce(&host, 1);
    let surface = |frame_seq: u64| SurfaceFrame {
        epoch: EngineEpoch(1),
        tab: 7,
        frame_seq,
        handle: SurfaceHandle::MacOsCaContext {
            context_id: 7,
            width: 10,
            height: 10,
            scale_bits: 1.0f32.to_bits(),
        },
    };
    let send = |value: EngineEvent| {
        host.events
            .try_send(Stamped {
                epoch: EngineEpoch(1),
                value,
            })
            .is_ok()
    };
    assert!(send(EngineEvent::Surface(surface(1))));
    let mut out = Vec::new();
    client.poll_events(&mut out, 16);
    assert_eq!(client.latest_surface_frame(7), Some(surface(1)));

    let close = client.submit_command(Command::Close { tab: 7 });
    assert!(close.is_ok());
    assert_eq!(client.latest_surface_frame(7), None);
    assert!(send(EngineEvent::Surface(surface(2))));
    client.poll_events(&mut out, 16);
    assert_eq!(
        client.latest_surface_frame(7),
        None,
        "a surface the engine sent before the close re-opened the tab"
    );

    let Ok(CommandSeq(seq)) = close else {
        unreachable!("checked above")
    };
    assert!(send(EngineEvent::CommandAck { seq }));
    assert!(send(EngineEvent::Surface(surface(3))));
    client.poll_events(&mut out, 16);
    assert_eq!(client.latest_surface_frame(7), Some(surface(3)));
}

#[test]
fn a_command_too_large_for_a_frame_is_refused_up_front() {
    let (mut client, host) = connect(4, 4);
    let huge = Command::Navigate {
        tab: 1,
        url: "a".repeat(crate::frame::MAX_PAYLOAD_LEN),
    };
    assert_eq!(
        client.submit_command(huge.clone()),
        Err(BackpressureError::TooLarge(huge))
    );
    assert!(host.commands.try_recv().is_err());
    assert_eq!(client.submit_command(navigate(1)), Ok(CommandSeq(1)));
}

#[test]
fn polling_stops_at_its_budget() {
    let (mut client, host) = connect(1, 16);
    announce(&host, 1);
    for seq in 0..10 {
        assert!(
            host.events
                .try_send(Stamped {
                    epoch: EngineEpoch(1),
                    value: EngineEvent::CommandAck { seq }
                })
                .is_ok()
        );
    }
    let mut out = Vec::new();
    assert_eq!(client.poll_events(&mut out, 4).delivered, 4);
    assert_eq!(client.poll_events(&mut out, 100).delivered, 7);
}

#[test]
fn a_command_is_only_ever_for_the_engine_the_ui_was_last_told_about() {
    let (mut client, host) = connect(8, 16);
    let meant_for = |host: &HostSide| host.commands.try_recv().ok().map(|sent| sent.epoch.get());
    let lifecycle = |epoch: u64, value: EngineEvent| {
        let epoch = EngineEpoch(epoch);
        host.lifecycle.try_send(Stamped { epoch, value }).is_ok()
    };
    let mut out = Vec::new();
    assert!(client.submit_command(navigate(1)).is_ok());
    assert_eq!(meant_for(&host), Some(1));
    host.published_epoch.store(1, Ordering::Release);
    announce(&host, 1);
    client.poll_events(&mut out, 16);

    let reason = LossReason::Crashed;
    assert!(lifecycle(1, EngineEvent::Lost { reason }));
    assert!(client.submit_command(navigate(2)).is_ok());
    assert_eq!(meant_for(&host), Some(1), "the UI hadn't heard of the loss");
    client.poll_events(&mut out, 16);
    assert!(client.submit_command(navigate(3)).is_ok());
    assert_eq!(meant_for(&host), Some(2), "the UI knew of the loss");

    host.published_epoch.store(3, Ordering::Release);
    assert_eq!(
        client.submit_command(navigate(4)),
        Err(BackpressureError::EngineReplaced(navigate(4)))
    );
    assert_eq!(meant_for(&host), None);
    assert!(lifecycle(3, started(Some(reason))));
    client.poll_events(&mut out, 16);
    assert_eq!(client.submit_command(navigate(4)), Ok(CommandSeq(4)));
    assert_eq!(meant_for(&host), Some(3));
}

#[test]
fn refused_commands_are_reported_once() {
    let (mut client, host) = connect(1, 1);
    host.refused.fetch_add(2, Ordering::AcqRel);
    let mut out = Vec::new();
    assert_eq!(client.poll_events(&mut out, 16).refused_commands, 2);
    assert_eq!(client.poll_events(&mut out, 16).refused_commands, 0);
}

#[test]
fn a_tab_closed_between_engines_stays_closed_to_the_old_ones_late_surfaces() {
    let (mut client, host) = connect(4, 16);
    host.published_epoch.store(1, Ordering::Release);
    announce(&host, 1);
    let lost = Stamped {
        epoch: EngineEpoch(1),
        value: EngineEvent::Lost {
            reason: LossReason::Hung,
        },
    };
    assert!(host.lifecycle.try_send(lost).is_ok());
    let mut out = Vec::new();
    client.poll_events(&mut out, 16);
    assert!(client.submit_command(Command::Close { tab: 7 }).is_ok());
    let late = SurfaceFrame {
        epoch: EngineEpoch(1),
        tab: 7,
        frame_seq: 1,
        handle: SurfaceHandle::MacOsCaContext {
            context_id: 7,
            width: 10,
            height: 10,
            scale_bits: 1.0f32.to_bits(),
        },
    };
    let late = Stamped {
        epoch: EngineEpoch(1),
        value: EngineEvent::Surface(late),
    };
    assert!(host.events.try_send(late).is_ok());
    client.poll_events(&mut out, 16);
    assert_eq!(client.latest_surface_frame(7), None);
}
