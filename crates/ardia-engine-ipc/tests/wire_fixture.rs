use ardia_engine_ipc::epoch::{EngineEpoch, Stamped};
use ardia_engine_ipc::frame::{HEADER_LEN, decode_frame};
use ardia_engine_ipc::message::{Command, EngineMessage, ShellMessage};
use ardia_engine_ipc::surface::SurfaceHandle;

const FIXTURE: &str = include_str!("fixtures/wire-v1.tsv");
const EPOCH: EngineEpoch = EngineEpoch(0x0102_0304_0506_0708);

fn bytes(hex: &str) -> Vec<u8> {
    assert!(
        hex.len().is_multiple_of(2) && hex.bytes().all(|digit| digit.is_ascii_hexdigit()),
        "malformed hex: {hex}"
    );
    (0..hex.len())
        .step_by(2)
        .filter_map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
        .collect()
}

fn rows(side: &str) -> Vec<(&'static str, Vec<u8>)> {
    FIXTURE
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let (row_side, name, hex) = (fields.next()?, fields.next()?, fields.next()?);
            (row_side == side).then(|| (name, bytes(hex)))
        })
        .collect()
}

fn navigate(seq: u64, url: &str) -> ShellMessage {
    ShellMessage::Command {
        seq,
        command: Command::Navigate {
            tab: 3,
            url: url.into(),
        },
    }
}

fn surface(handle: SurfaceHandle) -> EngineMessage {
    EngineMessage::Surface {
        tab: 3,
        frame_seq: 9,
        handle,
    }
}

#[test]
fn every_shell_message_encodes_to_its_fixture_bytes() {
    let messages = [
        (
            "heartbeat",
            ShellMessage::Heartbeat {
                nonce: 0x1122_3344_5566_7788,
            },
        ),
        ("navigate", navigate(7, "https://ardia.dev/")),
        ("navigate-empty", navigate(8, "")),
        (
            "navigate-unicode",
            navigate(9, "https://é.example/\u{ffff}😀"),
        ),
        (
            "resize",
            ShellMessage::Command {
                seq: 10,
                command: Command::Resize {
                    tab: 3,
                    width: 1280,
                    height: 800,
                    scale_bits: 2.0f32.to_bits(),
                },
            },
        ),
        (
            "close",
            ShellMessage::Command {
                seq: u64::MAX,
                command: Command::Close { tab: 3 },
            },
        ),
        ("shutdown", ShellMessage::Shutdown),
    ];
    let encoded: Vec<_> = messages
        .iter()
        .map(|(name, message)| (*name, message.to_frame().unwrap_or_default()))
        .collect();
    assert_eq!(encoded, rows("shell"));
}

#[test]
fn every_engine_fixture_decodes_and_encodes_back_to_the_same_bytes() {
    let messages = [
        ("ready", EngineMessage::Ready),
        (
            "heartbeat-ack",
            EngineMessage::HeartbeatAck {
                nonce: 0x1122_3344_5566_7788,
            },
        ),
        ("command-ack", EngineMessage::CommandAck { seq: 7 }),
        (
            "navigation-committed",
            EngineMessage::NavigationCommitted {
                tab: 3,
                url: "about:blank".into(),
            },
        ),
        (
            "surface-mac",
            surface(SurfaceHandle::MacOsCaContext {
                context_id: 1,
                width: 2,
                height: 3,
                scale_bits: 4,
            }),
        ),
        (
            "surface-windows",
            surface(SurfaceHandle::WindowsDxgiHandle {
                shared_handle: (1 << 40) + 5,
                adapter_luid: (1 << 33) + 6,
                width: 2,
                height: 3,
                scale_bits: 4,
            }),
        ),
        (
            "surface-linux",
            surface(SurfaceHandle::LinuxDmaBuf {
                fourcc: u32::from_le_bytes(*b"AR24"),
                modifier: (1 << 56) + 1,
                width: 2,
                height: 3,
                stride: 8,
                offset: 16,
                scale_bits: 4,
            }),
        ),
    ];
    let fixtures = rows("engine");
    assert_eq!(fixtures.len(), messages.len());
    for ((name, message), (fixture, frame)) in messages.into_iter().zip(fixtures) {
        assert_eq!(name, fixture);
        assert_eq!(message.to_frame(EPOCH), Ok(frame.clone()), "{name}");
        let decoded = decode_frame(&frame)
            .ok()
            .flatten()
            .and_then(|(framed, _)| EngineMessage::decode(framed.kind, framed.payload).ok());
        assert_eq!(
            decoded,
            Some(Stamped {
                epoch: EPOCH,
                value: message
            }),
            "{name}"
        );
    }
}

#[test]
fn every_fixture_row_is_in_a_group_the_tests_read() {
    let read: usize = ["shell", "engine", "refused-header", "refused-message"]
        .iter()
        .map(|side| rows(side).len())
        .sum();
    assert_eq!(read, FIXTURE.lines().count());
}

#[test]
fn every_refused_fixture_is_refused() {
    let headers = rows("refused-header");
    assert_eq!(headers.len(), 4);
    for (name, frame) in headers {
        assert!(decode_frame(&frame[..HEADER_LEN]).is_err(), "{name}");
    }
    let messages = rows("refused-message");
    assert_eq!(messages.len(), 13);
    for (name, frame) in messages {
        let refused = match decode_frame(&frame) {
            Ok(Some((framed, used))) if used == frame.len() => {
                ShellMessage::decode(framed.kind, framed.payload).is_err()
            }
            _ => false,
        };
        assert!(refused, "{name}");
    }
}
