use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use ardia_fs::windows_identity::{Descriptor, current_user, owner_only, sid_string};
use windows_sys::Win32::Foundation::{
    ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_INBOUND,
    PIPE_ACCESS_OUTBOUND, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};

use super::super::{COMMAND_BUFFER_BYTES, EngineChannel};

const EVENT_BUFFER_BYTES: usize = 64 * 1024;
const BUSY_FOR_AT_MOST: Duration = Duration::from_secs(2);
const BUSY_RETRY: Duration = Duration::from_millis(5);

#[derive(Clone)]
pub(super) struct PipeName(String);

impl PipeName {
    fn random() -> Self {
        Self(format!(
            r"\\.\pipe\ardia-engine-{}",
            uuid::Uuid::new_v4().simple()
        ))
    }

    pub(super) fn given(name: String) -> Self {
        Self(name)
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    fn commands(&self) -> String {
        format!("{}-commands", self.0)
    }

    fn events(&self) -> String {
        format!("{}-events", self.0)
    }

    fn open_commands(&self) -> io::Result<File> {
        open(&self.commands(), OpenOptions::new().read(true))
    }

    fn open_events(&self) -> io::Result<File> {
        open(&self.events(), OpenOptions::new().write(true))
    }

    pub(super) fn engine_end(&self) -> io::Result<EngineChannel> {
        Ok(EngineChannel {
            reader: Box::new(once_free(|| self.open_commands())?),
            writer: Box::new(once_free(|| self.open_events())?),
        })
    }
}

fn open(name: &str, options: &mut OpenOptions) -> io::Result<File> {
    options
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(name)
}

fn is(error: &io::Error, code: u32) -> bool {
    error.raw_os_error() == i32::try_from(code).ok()
}

fn once_free(open: impl Fn() -> io::Result<File>) -> io::Result<File> {
    let began = Instant::now();
    loop {
        match open() {
            Err(error) if is(&error, ERROR_PIPE_BUSY) && began.elapsed() < BUSY_FOR_AT_MOST => {
                thread::sleep(BUSY_RETRY);
            }
            opened => return opened,
        }
    }
}

#[derive(Default)]
struct Gate {
    closed: AtomicBool,
    accepting: AtomicBool,
}

impl Gate {
    fn close(&self, connect: impl Fn() -> io::Result<File>) {
        self.closed.store(true, Ordering::SeqCst);
        while self.accepting.load(Ordering::SeqCst) {
            let _ = connect();
            thread::yield_now();
        }
    }
}

#[derive(Clone)]
pub(super) struct Gates {
    name: PipeName,
    commands: Arc<Gate>,
    events: Arc<Gate>,
}

impl Gates {
    pub(super) fn release_threads_waiting_for_the_engine(&self) {
        self.commands.close(|| self.name.open_commands());
        self.events.close(|| self.name.open_events());
    }
}

pub(super) struct ShellPipes {
    pub(super) name: PipeName,
    commands: File,
    events: File,
}

impl ShellPipes {
    pub(super) fn create() -> io::Result<Self> {
        let sid = current_user()
            .and_then(|user| sid_string(&user))
            .ok_or_else(|| io::Error::other("this Windows user's identity can't be read"))?;
        let user_only = owner_only(&sid)?;
        let name = PipeName::random();
        Ok(Self {
            commands: create(
                &name.commands(),
                PIPE_ACCESS_OUTBOUND,
                COMMAND_BUFFER_BYTES,
                &user_only,
            )?,
            events: create(
                &name.events(),
                PIPE_ACCESS_INBOUND,
                EVENT_BUFFER_BYTES,
                &user_only,
            )?,
            name,
        })
    }

    pub(super) fn for_engine(self, engine: u32) -> (EngineChannel, Gates) {
        let gates = Gates {
            name: self.name,
            commands: Arc::default(),
            events: Arc::default(),
        };
        let channel = EngineChannel {
            reader: Box::new(ShellEnd::awaiting(self.events, engine, &gates.events)),
            writer: Box::new(ShellEnd::awaiting(self.commands, engine, &gates.commands)),
        };
        (channel, gates)
    }
}

fn create(
    name: &str,
    direction: FILE_FLAGS_AND_ATTRIBUTES,
    buffer: usize,
    user_only: &Descriptor,
) -> io::Result<File> {
    let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let buffer = u32::try_from(buffer).map_err(io::Error::other)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>())
            .map_err(io::Error::other)?,
        lpSecurityDescriptor: user_only.as_ptr(),
        bInheritHandle: 0,
    };
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            direction | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            buffer,
            buffer,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(File::from(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

struct ShellEnd {
    pipe: File,
    awaited: Option<u32>,
    gate: Arc<Gate>,
}

impl ShellEnd {
    fn awaiting(pipe: File, engine: u32, gate: &Arc<Gate>) -> Self {
        Self {
            pipe,
            awaited: Some(engine),
            gate: Arc::clone(gate),
        }
    }

    fn connected(&mut self) -> io::Result<&mut File> {
        if let Some(engine) = self.awaited {
            self.gate.accepting.store(true, Ordering::SeqCst);
            let accepted = self.accept(engine);
            self.gate.accepting.store(false, Ordering::SeqCst);
            accepted?;
            self.awaited = None;
        }
        Ok(&mut self.pipe)
    }

    fn accept(&self, engine: u32) -> io::Result<()> {
        let pipe = self.pipe.as_raw_handle();
        while !self.gate.closed.load(Ordering::SeqCst) {
            if unsafe { ConnectNamedPipe(pipe, null_mut()) } == 0 {
                let error = io::Error::last_os_error();
                if !is(&error, ERROR_PIPE_CONNECTED) && !is(&error, ERROR_NO_DATA) {
                    return Err(error);
                }
            }
            let mut peer = 0;
            let known = unsafe { GetNamedPipeClientProcessId(pipe, &mut peer) } != 0;
            if known && peer == engine {
                return Ok(());
            }
            if unsafe { DisconnectNamedPipe(pipe) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

impl Read for ShellEnd {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.connected()?.read(bytes)
    }
}

impl Write for ShellEnd {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.connected()?.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.connected()?.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(engine: u32) -> (PipeName, EngineChannel) {
        let pipes = ShellPipes::create();
        assert!(pipes.is_ok(), "{:?}", pipes.as_ref().err());
        let Ok(pipes) = pipes else {
            unreachable!("checked above")
        };
        let (channel, gates) = pipes.for_engine(engine);
        (gates.name, channel)
    }

    #[test]
    fn the_expected_engine_talks_both_ways_and_its_end_reads_as_closed() {
        let (name, mut shell) = ends(std::process::id());
        let engine = name.engine_end();
        assert!(engine.is_ok(), "{:?}", engine.as_ref().err());
        let Ok(mut engine) = engine else { return };
        let mut heard = [0; 4];
        assert!(engine.writer.write_all(b"pong").is_ok());
        assert!(shell.reader.read_exact(&mut heard).is_ok());
        assert_eq!(&heard, b"pong");
        assert!(shell.writer.write_all(b"ping").is_ok());
        assert!(engine.reader.read_exact(&mut heard).is_ok());
        assert_eq!(&heard, b"ping");
        drop(engine);
        assert!(matches!(shell.reader.read(&mut heard), Ok(0)));
    }

    const STRANGER_PIPE: &str = "ARDIA_ENGINE_IPC_TEST_STRANGER_PIPE";
    const STRANGER_TEST: &str = "process::platform::pipes::tests::stranger_child";
    const STRANGER_IS_IN: &str = "the stranger holds both pipes";

    #[test]
    fn stranger_child() {
        let Ok(name) = std::env::var(STRANGER_PIPE) else {
            return;
        };
        let held = PipeName::given(name).engine_end();
        assert!(held.is_ok(), "{:?}", held.as_ref().err());
        let Ok(mut held) = held else { return };
        assert!(held.writer.write_all(b"fake").is_ok());
        eprintln!("{STRANGER_IS_IN}");
        thread::sleep(Duration::from_secs(60));
        std::process::exit(3);
    }

    #[test]
    fn a_stranger_that_connects_first_is_disconnected_unread_and_the_engine_still_gets_in() {
        let (name, mut shell) = ends(std::process::id());
        let exe = std::env::current_exe();
        assert!(exe.is_ok(), "{:?}", exe.as_ref().err());
        let stranger = std::process::Command::new(exe.unwrap_or_default())
            .args(["--exact", STRANGER_TEST, "--nocapture", "--test-threads=1"])
            .env(STRANGER_PIPE, name.as_str())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn();
        assert!(stranger.is_ok(), "{:?}", stranger.as_ref().err());
        let Ok(mut stranger) = stranger else { return };
        let is_in = stranger.stderr.take().is_some_and(|stderr| {
            io::BufRead::lines(io::BufReader::new(stderr))
                .map_while(Result::ok)
                .any(|line| line.contains(STRANGER_IS_IN))
        });

        let engine = thread::spawn(move || {
            let mut engine = name.engine_end()?;
            let mut heard = [0; 4];
            engine.writer.write_all(b"pong")?;
            engine.reader.read_exact(&mut heard)?;
            io::Result::Ok(heard)
        });
        let mut writer = shell.writer;
        let told = thread::spawn(move || writer.flush().and_then(|()| writer.write_all(b"ping")));
        let mut heard = [0; 4];
        let read = shell.reader.read_exact(&mut heard);
        let engine = engine.join();
        let told = told.join();
        let killed = stranger.kill().and_then(|()| stranger.wait());

        assert!(is_in, "the stranger never got hold of the pipes");
        assert!(read.is_ok(), "{read:?}");
        assert_eq!(&heard, b"pong", "the shell read what the stranger wrote");
        assert!(matches!(told, Ok(Ok(()))), "{told:?}");
        assert!(matches!(engine, Ok(Ok(heard)) if &heard == b"ping"));
        assert!(killed.is_ok(), "{killed:?}");
    }

    #[derive(Clone, Copy, Debug)]
    enum Peer {
        NeverConnected,
        ClosedBeforeTeardown,
        ClosedAfterTeardown,
        Stranger,
    }

    #[test]
    fn teardown_frees_both_shell_threads_in_every_order_of_connect_wait_and_close() {
        let peers = [
            Peer::NeverConnected,
            Peer::ClosedBeforeTeardown,
            Peer::ClosedAfterTeardown,
            Peer::Stranger,
        ];
        for on_commands in peers {
            for on_events in peers {
                for shell_waits_first in [false, true] {
                    teardown_frees_the_shell(on_commands, on_events, shell_waits_first);
                }
            }
        }
    }

    fn teardown_frees_the_shell(on_commands: Peer, on_events: Peer, shell_waits_first: bool) {
        let case = format!("{on_commands:?} {on_events:?} {shell_waits_first}");
        let own = std::process::id();
        let expected = |peer| match peer {
            Peer::ClosedBeforeTeardown | Peer::ClosedAfterTeardown => own,
            Peer::NeverConnected | Peer::Stranger => own.wrapping_add(1),
        };
        let pipes = ShellPipes::create();
        assert!(pipes.is_ok(), "{case}: {:?}", pipes.as_ref().err());
        let Ok(pipes) = pipes else { return };
        let name = pipes.name.clone();
        let gates = Gates {
            name: name.clone(),
            commands: Arc::default(),
            events: Arc::default(),
        };
        let mut writer = ShellEnd::awaiting(pipes.commands, expected(on_commands), &gates.commands);
        let mut reader = ShellEnd::awaiting(pipes.events, expected(on_events), &gates.events);
        let (freed, waiting) = std::sync::mpsc::channel();
        let reader_freed = freed.clone();
        let shell_threads = move || {
            std::thread::spawn(move || {
                while writer.write_all(&[0; 1024]).is_ok() {}
                let _ = freed.send("writer");
            });
            std::thread::spawn(move || {
                while reader.read(&mut [0; 1024]).is_ok_and(|read| read > 0) {}
                let _ = reader_freed.send("reader");
            });
        };
        let mut shell_threads = Some(shell_threads);
        if shell_waits_first && let Some(start) = shell_threads.take() {
            start();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let connect = |peer, name: String, options: &mut OpenOptions| match peer {
            Peer::NeverConnected => None,
            Peer::ClosedBeforeTeardown | Peer::ClosedAfterTeardown | Peer::Stranger => {
                let end = open(&name, options);
                assert!(end.is_ok(), "{case}: {:?}", end.as_ref().err());
                end.ok()
            }
        };
        let mut ends = [
            connect(on_commands, name.commands(), OpenOptions::new().read(true)),
            connect(on_events, name.events(), OpenOptions::new().write(true)),
        ];
        for (end, peer) in ends.iter_mut().zip([on_commands, on_events]) {
            if matches!(peer, Peer::ClosedBeforeTeardown) {
                end.take();
            }
        }
        gates.release_threads_waiting_for_the_engine();
        drop(ends);
        if let Some(start) = shell_threads.take() {
            start();
        }
        for _ in 0..2 {
            let ended = waiting.recv_timeout(std::time::Duration::from_secs(10));
            assert!(ended.is_ok(), "{case}: a shell thread is still blocked");
        }
    }

    #[test]
    fn each_launch_gets_a_new_name_that_nobody_else_can_serve() {
        let (first, _first_shell) = ends(1);
        let (second, _second_shell) = ends(1);
        assert_ne!(first.as_str(), second.as_str());
        let sid = current_user().and_then(|user| sid_string(&user));
        assert!(sid.is_some());
        let user_only = owner_only(&sid.unwrap_or_default());
        assert!(user_only.is_ok());
        let Ok(user_only) = user_only else { return };
        let squatter = create(&first.events(), PIPE_ACCESS_INBOUND, 64, &user_only);
        assert!(squatter.is_err());
    }
}
