use std::sync::mpsc;

use parking_lot::Mutex;

use super::*;
use crate::net::Reply;
use crate::net::stub::StubTransport;

#[test]
fn every_staged_slot_transition_keeps_channels_apart() {
    let befores = [
        None,
        Some((false, 1)),
        Some((false, 2)),
        Some((true, 1)),
        Some((true, 2)),
    ];
    for before in befores {
        for channel in [false, true] {
            for pick in 0..4 {
                for offer in 0..3 {
                    for ready in 0..3 {
                        check_staged_step(before, channel, pick, offer, ready);
                    }
                }
            }
        }
    }
}

#[test]
fn every_progress_sequence_stays_monotonic_and_bounded() {
    let values = [0, 1, 2, 3, 5, u64::MAX];
    for total in values {
        for a in values {
            for b in values {
                for c in values {
                    for d in values {
                        check_progress(total, [a, b, c, d]);
                    }
                }
            }
        }
    }
}

#[test]
fn every_gate_sequence_of_six_events_ends_idle() {
    for code in 0..4u32.pow(6) {
        let mut events = [0u8; 6];
        let mut rest = code;
        for event in &mut events {
            *event = (rest % 4) as u8;
            rest /= 4;
        }
        check_gate(events);
    }
}

#[test]
fn every_plan_stages_only_requested_known_packages() {
    for fetch in [false, true] {
        for bytes in [None, Some(0), Some(7), Some(u64::MAX)] {
            check_plan(fetch, bytes);
        }
    }
}

const SIZED: u8 = 4;
const UNSIZED: u8 = 3;

#[derive(Clone)]
struct Scripted {
    checked: Result<Checked<u8>, Failure>,
    reports: Vec<u64>,
    staged: Result<u8, Failure>,
    stages: Arc<Mutex<u32>>,
    feed: Arc<Mutex<()>>,
}

impl Scripted {
    fn offering(offer: u8, staged: Result<u8, Failure>) -> Self {
        Self {
            checked: Ok(Checked::Offer(offer)),
            reports: vec![2, 1, 5, 9, 5],
            staged,
            stages: Arc::default(),
            feed: Arc::default(),
        }
    }
}

impl UpdateInstaller for Scripted {
    type Install = ();
    type Offer = u8;
    type Ready = u8;

    const THREAD: &'static str = "lifecycle-test";
    const START_FAILURE: &'static str = "couldn't start the lifecycle test";

    fn feed_url(&self, channel: UpdateChannel) -> String {
        format!("{channel:?}")
    }

    fn install(&self) {}

    fn check(
        &self,
        _transport: &dyn Transport,
        _install: &(),
        _channel: UpdateChannel,
    ) -> Result<Checked<u8>, Failure> {
        let _answers = self.feed.lock();
        self.checked.clone()
    }

    fn package_bytes(offer: &u8) -> Option<u64> {
        (*offer == SIZED).then_some(7)
    }

    fn stage(
        &self,
        _transport: &dyn Transport,
        _offer: &u8,
        _downloads: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<u8, Failure> {
        *self.stages.lock() += 1;
        for received in &self.reports {
            progress(*received, 0);
        }
        self.staged.clone()
    }

    fn version(offer: &u8) -> &str {
        ["0.2.3", "0.2.4", "0.2.5"][usize::from(offer - UNSIZED)]
    }

    fn staged_offer(ready: &u8) -> &u8 {
        ready
    }
}

fn offline() -> Arc<dyn Transport> {
    StubTransport::new(Box::new(|_, _, _| Reply::default()))
}

fn run(installer: &Scripted, fetch: bool) -> (Session<u8, u8>, Vec<u64>) {
    run_over(None, installer, fetch)
}

fn run_over(staged: Option<u8>, installer: &Scripted, fetch: bool) -> (Session<u8, u8>, Vec<u64>) {
    let mut seen = Vec::new();
    let session = run_session(
        installer,
        &*offline(),
        installer.checked.clone(),
        staged.as_ref(),
        Path::new("/nonexistent"),
        fetch,
        &mut |_, received, _| seen.push(received),
    );
    (session, seen)
}

#[test]
fn a_session_stages_only_a_requested_download_and_reports_monotonic_progress() {
    let unsized_offer = Scripted::offering(UNSIZED, Ok(UNSIZED));
    assert_eq!(run(&unsized_offer, true), (Session::Found(UNSIZED), vec![]));
    assert_eq!(*unsized_offer.stages.lock(), 0);

    let sized = Scripted::offering(SIZED, Ok(SIZED));
    assert_eq!(run(&sized, false), (Session::Found(SIZED), vec![]));
    assert_eq!(
        *sized.stages.lock(),
        0,
        "a check without download never stages"
    );
    assert_eq!(run(&sized, true), (Session::Ready(SIZED), vec![0, 2, 5, 7]));
    assert_eq!(
        run_over(Some(SIZED), &sized, true).1,
        vec![2, 5, 7],
        "a release that is already downloaded never shows an empty download"
    );

    let stages = *sized.stages.lock();
    assert_eq!(
        run_over(Some(SIZED + 1), &sized, true),
        (Session::Found(SIZED), vec![]),
        "an older answer from the feed never replaces a newer downloaded package"
    );
    assert_eq!(*sized.stages.lock(), stages);

    let rejected = Scripted::offering(SIZED, Err(Failure::Checksum));
    assert_eq!(
        run(&rejected, true),
        (Session::Failed(Failure::Checksum), vec![0, 2, 5, 7]),
        "a payload that fails verification never becomes Ready"
    );

    let current = Scripted {
        checked: Ok(Checked::UpToDate {
            newer_than_latest: true,
        }),
        ..Scripted::offering(SIZED, Ok(SIZED))
    };
    assert_eq!(
        run(&current, true).0,
        Session::UpToDate {
            newer_than_latest: true
        }
    );

    let missing = Scripted {
        checked: Ok(Checked::Missing),
        ..Scripted::offering(SIZED, Ok(SIZED))
    };
    assert_eq!(
        run(&missing, true).0,
        Session::UpToDate {
            newer_than_latest: false
        }
    );
    assert_eq!(
        run_over(Some(SIZED), &missing, true).0,
        Session::Failed(Failure::Status(404)),
        "a release that can't be read never counts as nothing newer once one is downloaded"
    );

    let other_feed = Scripted {
        checked: Ok(Checked::OtherFeed),
        ..Scripted::offering(SIZED, Ok(SIZED))
    };
    for fetch in [false, true] {
        assert_eq!(
            run(&other_feed, fetch).0,
            Session::UpToDate {
                newer_than_latest: false
            }
        );
        assert_eq!(
            run_over(Some(SIZED), &other_feed, fetch),
            (Session::Found(SIZED), vec![]),
            "a feed that isn't for this install leaves the downloaded release offered"
        );
    }
    assert_eq!(*other_feed.stages.lock(), 0);
}

fn finish_on(backend: &DesktopBackend<Scripted>, channel: UpdateChannel) -> Session<u8, u8> {
    let (done, wait) = mpsc::channel();
    assert!(backend.begin(channel, true, move |_, session| {
        done.send(session).ok();
    }));
    wait.recv().unwrap()
}

#[test]
fn a_backend_keeps_its_staged_update_per_channel_until_another_is_downloaded_or_it_is_dropped() {
    let staged = Scripted::offering(SIZED, Ok(SIZED));
    let backend = DesktopBackend::with_installer(staged, PathBuf::new(), offline());
    assert_eq!(
        finish_on(&backend, UpdateChannel::Nightly),
        Session::Ready(SIZED)
    );
    assert!(!backend.busy());
    assert_eq!(backend.ready(UpdateChannel::Nightly), Some(SIZED));
    assert_eq!(backend.ready(UpdateChannel::Stable), None);
    assert_eq!(backend.feed_url(UpdateChannel::Stable), "Stable");

    let failing = DesktopBackend {
        installer: Scripted::offering(SIZED, Err(Failure::Checksum)),
        ..backend.clone()
    };
    assert_eq!(
        finish_on(&failing, UpdateChannel::Nightly),
        Session::Failed(Failure::Checksum)
    );
    assert!(
        !failing.busy(),
        "a failed download never leaves the worker stuck"
    );
    assert_eq!(
        failing.ready(UpdateChannel::Nightly),
        Some(SIZED),
        "a failed newer download keeps the verified one"
    );

    let other_release = DesktopBackend {
        installer: Scripted::offering(UNSIZED, Ok(UNSIZED)),
        ..backend.clone()
    };
    assert_eq!(
        finish_on(&other_release, UpdateChannel::Nightly),
        Session::Found(UNSIZED)
    );
    assert_eq!(
        backend.ready(UpdateChannel::Nightly),
        Some(SIZED),
        "an offer that isn't downloaded never retires the package that is"
    );

    let other_feed = DesktopBackend {
        installer: Scripted {
            checked: Ok(Checked::OtherFeed),
            ..Scripted::offering(SIZED, Ok(SIZED))
        },
        ..backend.clone()
    };
    assert_eq!(
        finish_on(&other_feed, UpdateChannel::Nightly),
        Session::Found(SIZED)
    );
    assert_eq!(backend.ready(UpdateChannel::Nightly), Some(SIZED));

    backend.forget_ready_where(UpdateChannel::Stable, |_| true);
    assert_eq!(backend.ready(UpdateChannel::Nightly), Some(SIZED));
    backend.forget_ready_where(UpdateChannel::Nightly, |offer| *offer == UNSIZED);
    assert_eq!(backend.ready(UpdateChannel::Nightly), Some(SIZED));
    backend.forget_ready_where(UpdateChannel::Nightly, |offer| *offer == SIZED);
    assert_eq!(backend.ready(UpdateChannel::Nightly), None);
}

#[test]
fn a_click_ends_a_slow_read_and_makes_a_plain_check_download() {
    let slow = Scripted::offering(SIZED, Ok(SIZED));
    let backend = DesktopBackend::with_installer(slow.clone(), PathBuf::new(), offline());
    assert_eq!(
        finish_on(&backend, UpdateChannel::Stable),
        Session::Ready(SIZED)
    );

    let (done, wait) = mpsc::channel();
    let start = |fetch| {
        let done = done.clone();
        backend
            .begin_with_progress(
                UpdateChannel::Stable,
                fetch,
                |_, _, _| {},
                move |_, _, session| {
                    done.send(session).ok();
                },
            )
            .expect("the backend is idle")
    };
    let limit = std::time::Duration::from_secs(20);
    let held = slow.feed.lock();
    let session = start(false);
    let click = |until| backend.join_click(until);
    assert_eq!(click(Some(Instant::now())), Some(session));
    assert_eq!(
        wait.recv_timeout(limit).unwrap(),
        Session::Failed(Failure::Unreachable("no answer in time".to_owned()))
    );
    assert!(!backend.busy());
    assert_eq!(backend.ready(UpdateChannel::Stable), Some(SIZED));

    let stages = *slow.stages.lock();
    let session = start(false);
    let later = Some(Instant::now() + limit);
    assert_eq!(click(later), Some(session));
    assert_eq!(click(Some(Instant::now())), Some(session));
    assert_eq!(
        backend.worker.read_until(),
        later,
        "a second click keeps the first limit"
    );
    drop(held);
    assert_eq!(wait.recv_timeout(limit).unwrap(), Session::Ready(SIZED));
    start(false);
    assert_eq!(wait.recv_timeout(limit).unwrap(), Session::Found(SIZED));
    assert_eq!(
        *slow.stages.lock(),
        stages + 1,
        "only the asked session downloads"
    );
}
