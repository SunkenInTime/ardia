use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ::fs::windows_identity::{Descriptor, owner_only};
use serde_json::Value;
use state::persistence::DataDir;
use uuid::Uuid;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};

use super::ControlError;
pub use super::wire::{
    ANSWER_TIMEOUT, APPLY_TIMEOUT, MAX_LINE, answer_line, answer_line_from, answer_wire_line,
};
use super::wire::{REQUESTS, answer_wire_line_with, read_line, reply};
use crate::coordinator::AppCoordinator;

pub const MAX_CONNECTIONS: usize = 8;
const PIPE_INSTANCES: usize = MAX_CONNECTIONS + 1;
const PIPE_DIRECTORY: &str = "ardia.pipes";
const PIPE_ID_LENGTH: usize = 32;
const PIPE_BUFFER: u32 = 64 * 1024;
const RETRY_PAUSE: Duration = Duration::from_millis(50);
const REFUSAL_CHECK: Duration = Duration::from_millis(10);

#[path = "ipc_pipe_io.rs"]
mod io_pipe;
pub(crate) use io_pipe::Pipe;
use io_pipe::ReaderWait;

#[derive(Default)]
struct OpenPipes {
    slots: HashMap<usize, Pipe>,
    peers: HashSet<u64>,
    admitting: HashSet<u64>,
}

struct PipeServer {
    stop: AtomicBool,
    alive: AtomicUsize,
    clients: AtomicUsize,
    streams: parking_lot::Mutex<OpenPipes>,
    settled: parking_lot::Condvar,
    user: Vec<u8>,
    coordinator: Weak<AppCoordinator>,
    reader_wait: ReaderWait,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub mod identity {
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };
    use windows_sys::Win32::System::Pipes::{
        GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };

    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub use ::fs::windows_identity::{current_user, process_user, sid_string};

    pub fn process_image(pid: u32) -> Option<std::path::PathBuf> {
        if pid == 0 {
            return None;
        }
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        let process = Owned(process);
        let mut buffer = vec![0u16; 32 * 1024];
        let mut length = buffer.len() as u32;
        let named = unsafe {
            QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut length,
            )
        };
        if named == 0 || length == 0 || length as usize > buffer.len() {
            return None;
        }
        String::from_utf16(&buffer[..length as usize])
            .ok()
            .map(std::path::PathBuf::from)
    }

    fn file_id(file: &std::fs::File) -> Option<(u64, [u8; 16])> {
        let mut info = FILE_ID_INFO::default();
        let read = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                (&mut info as *mut FILE_ID_INFO).cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            )
        };
        (read != 0).then_some((info.VolumeSerialNumber, info.FileId.Identifier))
    }

    pub fn same_image(left: &std::path::Path, right: &std::path::Path) -> bool {
        let (Ok(left), Ok(right)) = (std::fs::File::open(left), std::fs::File::open(right)) else {
            return false;
        };
        matches!((file_id(&left), file_id(&right)), (Some(a), Some(b)) if a == b)
    }

    pub fn client_is(pipe: &impl AsRawHandle, user: &[u8]) -> bool {
        let mut pid = 0u32;
        (unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) }) != 0
            && process_user(pid).is_some_and(|peer| peer == user)
    }

    pub fn server_is(pipe: &impl AsRawHandle, user: &[u8], owner: u32) -> bool {
        let mut pid = 0u32;
        (unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) }) != 0
            && pid == owner
            && process_user(pid).is_some_and(|peer| peer == user)
    }
}

pub fn pipe_name(socket: &Path, user_sid: &str) -> Option<String> {
    let sid_ok = user_sid.len() <= 184
        && user_sid.starts_with("S-")
        && user_sid
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'-' || b == b'S');
    if !sid_ok {
        return None;
    }
    let key = crate::adopt::data_dir_key(socket.parent().unwrap_or(socket));
    Some(format!(r"\\.\pipe\ardia-control-{user_sid}-{key}"))
}

pub fn own_pipe_name(socket: &Path) -> Option<String> {
    let user = identity::current_user()?;
    pipe_name(socket, &identity::sid_string(&user)?)
}

fn create_instance(name: &str, first: bool, descriptor: &Descriptor) -> io::Result<Pipe> {
    let name = wide(name);
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.as_ptr(),
        bInheritHandle: 0,
    };
    let open_mode = PIPE_ACCESS_DUPLEX
        | FILE_FLAG_OVERLAPPED
        | if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            PIPE_BUFFER,
            PIPE_BUFFER,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Pipe::from(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

fn pipe_slot_name(primary: &str, slot: Uuid) -> String {
    format!("{primary}-{}", slot.simple())
}

pub(crate) fn pipe_names(data: &Path, primary: &str) -> Vec<String> {
    let slots = DataDir::new(data)
        .read(PIPE_DIRECTORY, MAX_CONNECTIONS * (PIPE_ID_LENGTH + 1))
        .ok()
        .flatten()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    std::iter::once(primary.to_owned())
        .chain(
            slots
                .lines()
                .take(MAX_CONNECTIONS)
                .filter(|id| id.len() == PIPE_ID_LENGTH)
                .filter_map(|id| Uuid::try_parse(id).ok())
                .map(|slot| pipe_slot_name(primary, slot)),
        )
        .collect()
}

fn pipe_exists(name: &str) -> bool {
    let wide_name = wide(name);
    if unsafe { WaitNamedPipeW(wide_name.as_ptr(), 1) } != 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() != Some(ERROR_FILE_NOT_FOUND as i32)
}

fn taken_when_busy(problem: io::Error) -> io::Error {
    if problem.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) {
        return io::Error::new(
            io::ErrorKind::AddrInUse,
            "another Ardia is serving this control pipe",
        );
    }
    problem
}

fn publish_slots(data: &Path, slots: &[u8]) -> io::Result<()> {
    let staged = data.join(format!(".{PIPE_DIRECTORY}.{}.tmp", Uuid::new_v4().simple()));
    let published = std::fs::File::create_new(&staged)
        .and_then(|mut file| file.write_all(slots))
        .and_then(|()| std::fs::rename(&staged, data.join(PIPE_DIRECTORY)));
    if published.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    published
}

fn create_pool(data: &Path, name: &str, descriptor: &Descriptor) -> io::Result<Vec<Pipe>> {
    let mut instances = Vec::with_capacity(PIPE_INSTANCES);
    let first = super::platform::claim_first_instance(
        || create_instance(name, true, descriptor).map_err(taken_when_busy),
        || pipe_exists(name),
    )
    .inspect_err(|problem| {
        if problem.kind() == io::ErrorKind::AddrInUse {
            telemetry::counts::count("cli_socket_lock_refusals");
        }
    })?;
    instances.push(first);
    let mut directory = String::new();
    for _ in 0..MAX_CONNECTIONS {
        use std::fmt::Write as _;

        let slot = Uuid::new_v4();
        instances.push(create_instance(
            &pipe_slot_name(name, slot),
            true,
            descriptor,
        )?);
        writeln!(directory, "{}", slot.simple()).expect("writing a pipe id to a string");
    }
    if let Err(problem) = publish_slots(data, directory.as_bytes()) {
        log::warn!("extra control pipe slots aren't available: {problem}");
        instances.truncate(1);
    }
    Ok(instances)
}

fn wait_for_client(pipe: &Pipe) -> bool {
    pipe.run(|overlapped, _| unsafe { ConnectNamedPipe(pipe.as_raw_handle(), overlapped) })
        .map_or_else(
            |problem| problem.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32),
            |_| true,
        )
}

pub(crate) fn hang_up(pipe: &Pipe) {
    pipe.cancel();
}

fn write_refusal(mut pipe: Pipe, line: impl std::fmt::Display) {
    pipe.set_deadline(Instant::now() + Duration::from_millis(250));
    let _ = writeln!(pipe, "{line}");
}

pub struct ControlServer {
    path: PathBuf,
    name: String,
    scope: crate::control_scope::ControlScope,
    shared: Arc<PipeServer>,
    instances: Vec<Pipe>,
    threads: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for ControlServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControlServer")
            .field("path", &self.path)
            .field("pipe", &self.name)
            .finish()
    }
}

impl ControlServer {
    pub fn start(path: PathBuf, coordinator: &Arc<AppCoordinator>) -> io::Result<Self> {
        let user = identity::current_user()
            .ok_or_else(|| io::Error::other("this Windows user's identity can't be read"))?;
        let sid = identity::sid_string(&user)
            .ok_or_else(|| io::Error::other("this Windows user's identity can't be read"))?;
        let name = pipe_name(&path, &sid)
            .ok_or_else(|| io::Error::other("this Windows user's identity isn't usable"))?;
        let descriptor = owner_only(&sid)?;
        let data = path
            .parent()
            .ok_or_else(|| io::Error::other("the control pipe has no data folder"))?;
        let instances = create_pool(data, &name, &descriptor).map_err(|problem| {
            io::Error::new(
                problem.kind(),
                format!("Ardia can't reserve the control pipe instances ({problem})"),
            )
        })?;
        crate::control_events::record_launch(&coordinator.store().snapshot());
        let mut server = Self {
            path,
            name,
            scope: crate::control_scope::ControlScope::current(),
            shared: Arc::new(PipeServer {
                stop: AtomicBool::new(false),
                alive: AtomicUsize::new(0),
                clients: AtomicUsize::new(0),
                streams: parking_lot::Mutex::default(),
                settled: parking_lot::Condvar::new(),
                user,
                coordinator: Arc::downgrade(coordinator),
                reader_wait: ReaderWait::default(),
            }),
            instances,
            threads: Vec::new(),
        };
        for (index, slot) in server.instances.iter().cloned().enumerate() {
            let shared = server.shared.clone();
            let scope = crate::control_scope::ControlScope::current();
            server.shared.alive.fetch_add(1, Ordering::AcqRel);
            let spawned = std::thread::Builder::new()
                .name("ardia-control-pipe".into())
                .spawn(move || {
                    let _alive = SlotAlive(&shared);
                    scope.run(|| run_slot(index, slot, &shared))
                });
            match spawned {
                Ok(thread) => server.threads.push(thread),
                Err(problem) => {
                    server.shared.alive.fetch_sub(1, Ordering::AcqRel);
                    return Err(problem);
                }
            }
        }
        log::info!("control pipe at {}", server.name);
        Ok(server)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn pipe(&self) -> &str {
        &self.name
    }

    pub fn healthy(&self) -> bool {
        !self.shared.stop.load(Ordering::Acquire)
            && self.shared.alive.load(Ordering::Acquire) == self.threads.len()
    }

    pub fn stop_accepting(&self) {
        self.shared.reader_wait.stop();
        self.shared.stop.store(true, Ordering::Release);
        let streams = self.shared.streams.lock();
        streams.slots.values().for_each(Pipe::cancel_without_a_peer);
        drop(streams);
        if let Some(coordinator) = self.shared.coordinator.upgrade() {
            coordinator.end_control_asks();
        }
    }

    fn let_refusals_out(&self) {
        let stopped = Instant::now();
        let mut streams = self.shared.streams.lock();
        while !streams.admitting.is_empty() && !self.shared.reader_wait.over(stopped) {
            self.shared.settled.wait_for(&mut streams, REFUSAL_CHECK);
        }
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        let _own_scope = self.scope.enter();
        #[cfg(test)]
        super::TEARDOWNS.with(|count| *count += 1);
        self.stop_accepting();
        crate::control_events::stop_all();
        crate::control_decide::stop_responders();
        crate::control_tabs::release_all_holds();
        self.let_refusals_out();
        let open = std::mem::take(&mut *self.shared.streams.lock());
        open.slots.values().for_each(Pipe::cancel);
        crate::control_ops::devtools::close_served(&open.peers.into_iter().collect::<Vec<_>>());
        for thread in self.threads.drain(..) {
            super::join_unless_current(thread);
        }
    }
}

struct SlotAlive<'a>(&'a PipeServer);

impl Drop for SlotAlive<'_> {
    fn drop(&mut self) {
        self.0.alive.fetch_sub(1, Ordering::AcqRel);
    }
}

fn run_slot(index: usize, slot: Pipe, shared: &PipeServer) {
    while !shared.stop.load(Ordering::Acquire) {
        let pipe = slot.new_connection();
        {
            let mut streams = shared.streams.lock();
            if shared.stop.load(Ordering::Acquire) {
                break;
            }
            streams.slots.insert(index, pipe.clone());
        }
        let connected = wait_for_client(&pipe);
        if connected && !shared.stop.load(Ordering::Acquire) {
            if identity::client_is(&pipe, &shared.user) {
                admit(pipe.clone(), shared);
            } else {
                telemetry::counts::count("cli_socket_other_users_refused");
            }
        }
        pipe.cancel_and_drain();
        let ended = Instant::now();
        slot.disconnect_once_read(|| shared.reader_wait.over(ended));
        shared.streams.lock().slots.remove(&index);
        if !connected
            && !shared.stop.load(Ordering::Acquire)
            && futures::executor::block_on(crate::counted::sleep_under(
                "Windows control pipe retry",
                RETRY_PAUSE,
            ))
            .is_err()
        {
            break;
        }
    }
}

fn admit(pipe: Pipe, shared: &PipeServer) {
    if shared.clients.fetch_add(1, Ordering::AcqRel) < MAX_CONNECTIONS {
        serve(pipe, shared);
    } else {
        write_refusal(
            pipe,
            crate::control_doorbell::refusal_line(crate::control_doorbell::Outcome::Full),
        );
    }
    shared.clients.fetch_sub(1, Ordering::AcqRel);
}

fn serve(pipe: Pipe, shared: &PipeServer) {
    static CONNECTIONS: AtomicU64 = AtomicU64::new(1);
    let connection = CONNECTIONS.fetch_add(1, Ordering::Relaxed);
    let closer = pipe.clone();
    {
        let mut streams = shared.streams.lock();
        streams.peers.insert(connection);
        streams.admitting.insert(connection);
    }
    let settled = || {
        shared.streams.lock().admitting.remove(&connection);
        shared.settled.notify_all();
    };
    let admitted = match (
        shared.stop.load(Ordering::Acquire),
        shared.coordinator.upgrade(),
    ) {
        (false, Some(coordinator)) => {
            coordinator.admit_control_peer(connection, &pipe, &shared.stop)
        }
        _ => Err(None),
    };
    if let Err(refused) = admitted {
        if let Some(refused) = refused {
            log::info!(
                "control: refused pipe connection {connection}: {:?}",
                refused.outcome
            );
            write_refusal(pipe, refused.line());
        }
        shared.streams.lock().peers.remove(&connection);
        return settled();
    }
    settled();
    let owner = crate::control_ops::devtools::owner_of(connection);
    serve_connection(connection, pipe, &shared.coordinator, &shared.stop);
    crate::control_events::closed(connection);
    closer.cancel();
    shared.streams.lock().peers.remove(&connection);
    super::wire::connection_ended(connection, &shared.coordinator, owner);
}

fn serve_connection(
    connection: u64,
    pipe: Pipe,
    coordinator: &Weak<AppCoordinator>,
    stop: &AtomicBool,
) {
    let closer = pipe.clone();
    let writer: crate::control_events::Writer =
        Arc::new(parking_lot::Mutex::new(Box::new(pipe.clone())));
    let permit: crate::control_events::Permit = {
        let coordinator = coordinator.clone();
        Arc::new(move || {
            let live = coordinator
                .upgrade()
                .is_some_and(|c| c.control_connection_live(connection));
            if !live {
                hang_up(&closer);
            }
            live
        })
    };
    crate::control_events::connected_with(connection, writer.clone(), permit.clone());
    let leased = coordinator.clone();
    pipe.lease(move || leased.upgrade()?.control_time_left(connection));
    let may_run = || {
        coordinator
            .upgrade()
            .is_some_and(|coordinator| coordinator.control_may_run(connection))
    };
    let mut reader = BufReader::new(pipe);
    let mut line = zeroize::Zeroizing::new(Vec::new());
    loop {
        if stop.load(Ordering::Acquire) {
            return;
        }
        zeroize::Zeroize::zeroize(&mut *line);
        if line.capacity() > PIPE_BUFFER as usize {
            line.shrink_to(PIPE_BUFFER as usize);
        }
        match read_line(&mut reader, &mut line) {
            Ok(true) if !may_run() => return,
            Ok(true) => {}
            Ok(false) => return,
            Err(problem) => {
                if problem.kind() == io::ErrorKind::InvalidData {
                    let answer = reply(
                        Value::Null,
                        Err(ControlError::new("bad_request", problem.to_string())),
                    );
                    reader
                        .get_ref()
                        .set_deadline(Instant::now() + Duration::from_millis(250));
                    let answer = answer.to_string();
                    crate::control_events::write_permitted(&writer, &*permit, &answer);
                }
                return;
            }
        }
        let answer = {
            let trimmed = line.trim_ascii();
            if trimmed.is_empty() {
                continue;
            }
            let _counting = crate::counted::carried().enter();
            let request = REQUESTS.fetch_add(1, Ordering::Relaxed);
            let peer_state = || {
                if reader.get_ref().peer_left() {
                    super::wire::Peer::Gone
                } else {
                    super::wire::Peer::Here
                }
            };
            let answer =
                answer_wire_line_with(connection, request, trimmed, coordinator, Some(&peer_state));
            (request, answer)
        };
        zeroize::Zeroize::zeroize(&mut *line);
        let (request, answer) = answer;
        let live = coordinator
            .upgrade()
            .is_some_and(|c| c.control_connection_live(connection));
        if !live || !crate::control_events::write_permitted(&writer, &*permit, &answer) {
            return;
        }
        crate::control_events::after_reply(connection, request);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows_sys::Win32::System::Pipes::{DisconnectNamedPipe, PeekNamedPipe};

    pub(crate) fn connected_pair() -> (Pipe, Pipe) {
        let sid = identity::sid_string(&identity::current_user().unwrap()).unwrap();
        let name = pipe_slot_name(r"\\.\pipe\ardia-test", Uuid::new_v4());
        let ours = create_instance(&name, true, &owner_only(&sid).unwrap()).unwrap();
        let theirs = Pipe::open(&name).unwrap();
        assert!(wait_for_client(&ours));
        (ours, theirs)
    }

    #[test]
    fn the_pipe_is_named_for_this_user_and_data_folder_and_refuses_odd_identities() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let name = pipe_name(&socket, "S-1-5-21-1-2-3-1001").unwrap();
        assert!(name.starts_with(r"\\.\pipe\ardia-control-S-1-5-21-1-2-3-1001-"));
        assert_eq!(name, pipe_name(&socket, "S-1-5-21-1-2-3-1001").unwrap());
        let other = tempfile::tempdir().unwrap();
        assert_ne!(
            name,
            pipe_name(
                &other.path().join(crate::control_protocol::SOCKET_NAME),
                "S-1-5-21-1-2-3-1001"
            )
            .unwrap()
        );
        assert_ne!(name, pipe_name(&socket, "S-1-5-21-1-2-3-1002").unwrap());
        for odd in ["", "x", r"S-1\..\evil", "S-1-5 21", &"S-1".repeat(100)] {
            assert_eq!(pipe_name(&socket, odd), None, "{odd:?}");
        }
        assert_eq!(
            ::fs::windows_identity::owner_only_sddl("S-1-5-21-9"),
            "D:P(A;;GA;;;S-1-5-21-9)"
        );
    }

    #[test]
    fn a_new_slot_list_replaces_the_last_one_and_leaves_no_staged_file() {
        let dir = tempfile::tempdir().unwrap();
        let slot = Uuid::new_v4();
        publish_slots(dir.path(), b"left over from the last launch\n").unwrap();
        publish_slots(dir.path(), format!("{}\n", slot.simple()).as_bytes()).unwrap();
        assert_eq!(
            pipe_names(dir.path(), "primary"),
            ["primary".to_owned(), pipe_slot_name("primary", slot)]
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn this_process_knows_its_own_user() {
        let user = identity::current_user().expect("a token user");
        let sid = identity::sid_string(&user).expect("a string SID");
        assert!(sid.starts_with("S-1-"));
        assert_eq!(
            identity::process_user(std::process::id()).as_deref(),
            Some(user.as_slice())
        );
        assert_eq!(identity::process_user(0), None);
        let own = std::env::current_exe().unwrap();
        let image = identity::process_image(std::process::id()).expect("this process's image");
        assert!(identity::same_image(&image, &own));
        assert!(!identity::same_image(
            &image,
            std::path::Path::new(r"C:\Windows\notepad.exe")
        ));
        assert_eq!(identity::process_image(0), None);
        assert_eq!(identity::sid_string(&[]), None);
        assert_eq!(identity::sid_string(&[9, 9, 9]), None);
        for end in 0..user.len() {
            assert_eq!(identity::sid_string(&user[..end]), None);
        }
    }

    #[test]
    fn image_identity_follows_the_file_across_names() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.exe");
        let alias = dir.path().join("alias.exe");
        let copy = dir.path().join("copy.exe");
        std::fs::write(&first, b"image").unwrap();
        std::fs::hard_link(&first, &alias).unwrap();
        std::fs::copy(&first, &copy).unwrap();
        assert!(identity::same_image(&first, &alias));
        assert!(!identity::same_image(&first, &copy));
    }

    fn app_with_control() -> (Arc<AppCoordinator>, Arc<engine::MockBrowserEngine>) {
        let store = Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("pipe"),
        ));
        let engine = Arc::new(engine::MockBrowserEngine::started());
        let app = AppCoordinator::new(store, engine.clone(), crate::CoordinatorConfig::default());
        app.dispatch_action(state::Action::UpdateSettings {
            patch: state::settings::SettingsPatch::new().set("cliControl", true),
            from_sync: false,
        })
        .unwrap();
        app.set_control_policy(crate::control_peer::Policy {
            same_user_is_enough: true,
            ..crate::control_peer::Policy::default()
        });
        (app, engine)
    }

    fn app_that_asks() -> Arc<AppCoordinator> {
        let (app, _) = app_with_control();
        app.set_control_policy(crate::control_peer::Policy::default());
        app
    }

    fn read_json_line(reader: &mut impl io::BufRead) -> Value {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        serde_json::from_str(&line).unwrap()
    }

    fn powershell_client(pipe: &str) -> std::process::Child {
        let name = pipe.strip_prefix(r"\\.\pipe\").unwrap();
        let script = format!(
            "$p = [IO.Pipes.NamedPipeClientStream]::new('.', '{name}', 'InOut'); \
             $p.Connect(20000); \
             $w = [IO.StreamWriter]::new($p); \
             $w.WriteLine('{{\"id\":7,\"method\":\"status\"}}'); $w.Flush(); \
             [Console]::Out.WriteLine([IO.StreamReader]::new($p).ReadLine())"
        );
        let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let mut command = std::process::Command::new(shell);
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdout(std::process::Stdio::piped());
        crate::spawn::spawn(&mut command).unwrap()
    }

    fn next_question(app: &AppCoordinator) -> crate::control_doorbell::Question {
        let mut asked = None;
        eventually("the program never rang the doorbell", || {
            app.pump();
            asked = app
                .take_effects()
                .into_iter()
                .find_map(|effect| match effect {
                    crate::coordinator::ShellEffect::AskControlPeer { question, .. } => {
                        Some(question)
                    }
                    _ => None,
                });
            asked.is_some()
        });
        asked.unwrap()
    }

    #[test]
    fn another_program_of_this_user_gets_nothing_until_the_doorbell_is_answered() {
        use crate::control_doorbell::PromptResult;

        let _scope = crate::control_scope::ControlScope::isolated();
        let app = app_that_asks();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = ControlServer::start(path, &app).unwrap();
        for (choice, allowed) in [(1, false), (0, true)] {
            let client = powershell_client(server.pipe());
            let question = next_question(&app);
            assert_eq!(question.name, "powershell.exe");
            assert!(!question.remember, "a shell is only ever let in once");
            let waiting: Vec<u64> = server.shared.streams.lock().peers.iter().copied().collect();
            assert_eq!(waiting.len(), 1);
            assert!(!app.control_connection_live(waiting[0]));
            app.answer_control_peer(question.ask, PromptResult::Chose(Some(choice)));
            let reading = std::thread::spawn(move || client.wait_with_output().unwrap());
            eventually("the program never got its answer", || {
                app.pump();
                reading.is_finished()
            });
            let output = reading.join().unwrap().stdout;
            let answer: Value = serde_json::from_slice(output.trim_ascii()).unwrap();
            assert_eq!(answer.get("result").is_some(), allowed, "{answer}");
            assert_eq!(answer["error"]["code"] == "refused", !allowed, "{answer}");
            eventually("the connection never ended", || {
                server.shared.streams.lock().peers.is_empty()
            });
        }
    }

    struct Served {
        app: Arc<AppCoordinator>,
        client: Pipe,
        posted: std::sync::mpsc::Receiver<()>,
        serving: Option<JoinHandle<()>>,
        _ours: Pipe,
        _live: Box<dyn std::any::Any>,
        _scope: crate::control_scope::Entered,
    }

    impl Served {
        fn until(until: f64, first: &str) -> Self {
            let scope = crate::control_scope::ControlScope::isolated();
            let (app, _) = app_with_control();
            let gate = app.control_gate();
            let live = crate::control_doorbell::tests::live_with(&gate, 71, "agent", until);
            let (ours, mut client) = connected_pair();
            let kept = ours.clone();
            client.write_all(first.as_bytes()).unwrap();
            app.pump();
            let (post, posted) = std::sync::mpsc::channel();
            app.set_waker(move || {
                let _ = post.send(());
            });
            while posted.try_recv().is_ok() {}
            let coordinator = Arc::downgrade(&app);
            let scoped = crate::control_scope::ControlScope::current();
            let serving = std::thread::spawn(move || {
                scoped.run(|| {
                    serve_connection(71, ours, &coordinator, &AtomicBool::new(false));
                    crate::control_events::closed(71);
                });
            });
            Self {
                app,
                client,
                posted,
                serving: Some(serving),
                _ours: kept,
                _live: Box::new(live),
                _scope: scope,
            }
        }

        fn ends(&mut self) {
            let serving = self.serving.take().unwrap();
            eventually("the connection outlived its approval", || {
                serving.is_finished()
            });
            serving.join().unwrap();
        }
    }

    const LINE: &str = "{\"id\":7,\"method\":\"windows\"}\n";

    #[test]
    fn a_line_that_arrives_after_the_approval_ended_is_not_run() {
        let now = crate::control_doorbell::now_seconds();
        let mut late = Served::until(now - 1.0, LINE);
        late.ends();
        assert!(late.posted.try_recv().is_err(), "the late line was run");
        assert_eq!(lines_waiting(&late.client), 0);

        let mut timely = Served::until(now + 600.0, LINE);
        timely
            .posted
            .recv_timeout(PATIENT)
            .expect("a line sent in time is run");
        eventually("the line never got its answer", || {
            timely.app.pump();
            lines_waiting(&timely.client) == 1
        });
        timely.app.retire_control_programs();
        timely.client.write_all(LINE.as_bytes()).unwrap();
        timely.ends();
        assert_eq!(
            lines_waiting(&timely.client),
            1,
            "nothing runs once retired"
        );
    }

    fn renewed_on_second_look(
        renew: impl Fn() + Send + Sync + 'static,
    ) -> impl Fn() -> Option<Duration> + Send + Sync + 'static {
        let looks = AtomicUsize::new(0);
        move || {
            if looks.fetch_add(1, Ordering::AcqRel) == 0 {
                return Some(Duration::from_millis(1));
            }
            renew();
            None
        }
    }

    fn ends_on_second_look() -> impl Fn() -> Option<Duration> + Send + Sync + 'static {
        let looks = AtomicUsize::new(0);
        move || {
            let first = looks.fetch_add(1, Ordering::AcqRel) == 0;
            Some(Duration::from_millis(u64::from(first)))
        }
    }

    #[test]
    fn an_idle_read_ends_with_its_approval_unless_it_was_renewed() {
        let now = crate::control_doorbell::now_seconds();
        Served::until(now - 1.0, "").ends();

        let mut line = Vec::new();
        let (ours, _client) = connected_pair();
        ours.lease(ends_on_second_look());
        let ended = read_line(&mut BufReader::new(ours), &mut line);
        assert_eq!(ended.unwrap_err().kind(), io::ErrorKind::TimedOut);

        let (ours, client) = connected_pair();
        ours.lease(renewed_on_second_look(move || {
            client.clone().write_all(LINE.as_bytes()).unwrap();
        }));
        assert!(read_line(&mut BufReader::new(ours), &mut line).unwrap());
        assert_eq!(line, LINE.as_bytes());
    }

    #[test]
    fn a_reply_in_flight_ends_with_the_approval_unless_it_was_renewed() {
        use std::io::Read as _;

        let reply = vec![b'x'; 8 * PIPE_BUFFER as usize];
        let (mut ours, _client) = connected_pair();
        ours.lease(ends_on_second_look());
        let ended = ours.write(&reply);
        assert_eq!(ended.unwrap_err().kind(), io::ErrorKind::TimedOut);

        let (mut ours, mut client) = connected_pair();
        let (renew, renewed) = std::sync::mpsc::channel();
        ours.lease(renewed_on_second_look(move || {
            let _ = renew.send(());
        }));
        let length = reply.len();
        let reading = std::thread::spawn(move || {
            renewed.recv_timeout(PATIENT).unwrap();
            client.set_deadline(Instant::now() + PATIENT);
            let mut got = vec![0; length];
            client.read_exact(&mut got).map(|()| got)
        });
        ours.write_all(&reply).unwrap();
        assert!(reading.join().unwrap().unwrap() == reply);
    }

    #[test]
    fn a_second_launch_can_open_links_and_do_nothing_else() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let app = app_that_asks();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = ControlServer::start(path, &app).unwrap();
        let answer_to = |line: &str| {
            let mut client = Pipe::open(server.pipe()).unwrap();
            client.set_deadline(Instant::now() + PATIENT);
            client.write_all(line.as_bytes()).unwrap();
            let reading = std::thread::spawn(move || read_json_line(&mut BufReader::new(client)));
            eventually("the launch never got its answer", || {
                app.pump();
                reading.is_finished()
            });
            let answer = reading.join().unwrap();
            eventually("the launch never ended", || {
                server.shared.streams.lock().peers.is_empty()
            });
            answer
        };
        for method in ["status", "windows", "control.devtoolsEndpoint", "subscribe"] {
            let answer = answer_to(&format!("{{\"id\":1,\"method\":\"{method}\"}}\n"));
            assert_eq!(answer["error"]["code"], "refused", "{method}: {answer}");
        }
        let link =
            "{\"id\":1,\"method\":\"open_url\",\"params\":{\"url\":\"https://example.com/\"}}\n";
        assert!(answer_to(link).get("result").is_some());
    }

    #[test]
    fn the_quit_waits_for_every_program_still_being_let_in_or_refused() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = ControlServer::start(path, &app).unwrap();
        server.shared.reader_wait.set(NEVER, NEVER);
        server.shared.streams.lock().admitting.insert(71);
        let shared = server.shared.clone();
        let left = leave(server);
        assert!(left.recv_timeout(Duration::from_millis(100)).is_err());
        shared.streams.lock().admitting.clear();
        shared.settled.notify_all();
        left.recv_timeout(PATIENT).expect("the listener stopped");
    }

    #[test]
    fn a_waiting_program_hears_that_ardia_stopped_and_never_holds_up_the_quit() {
        use crate::control_doorbell::{Outcome, refusal};

        let _scope = crate::control_scope::ControlScope::isolated();
        let app = app_that_asks();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = ControlServer::start(path, &app).unwrap();
        server.shared.reader_wait.set(NEVER, PATIENT);
        let client = powershell_client(server.pipe());
        let _question = next_question(&app);
        let left = leave(server);
        let output = client.wait_with_output().unwrap().stdout;
        left.recv_timeout(PATIENT).expect("the listener stopped");
        let answer: Value = serde_json::from_slice(output.trim_ascii()).unwrap();
        assert_eq!(answer["error"]["message"], refusal(Outcome::Stopped));
        let (_, open) = crate::control_doorbell::tests::open_questions(&app);
        assert!(open.is_empty());
    }

    #[test]
    fn a_second_server_on_a_served_pipe_is_a_retryable_conflict_and_teardown_keeps_its_scope() {
        let owner = crate::control_scope::ControlScope::fresh();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = owner
            .run(|| ControlServer::start(socket.clone(), &app))
            .unwrap();
        assert!(server.healthy());
        let second = ControlServer::start(socket, &app);
        assert!(
            second
                .as_ref()
                .is_err_and(|problem| problem.kind() == io::ErrorKind::AddrInUse),
            "{second:?}"
        );
        let other = crate::control_scope::ControlScope::fresh();
        other.run(|| drop(server));
        assert_eq!(
            owner.run(|| super::super::TEARDOWNS.with(|count| *count)),
            1
        );
        assert_eq!(
            other.run(|| super::super::TEARDOWNS.with(|count| *count)),
            0
        );
    }

    #[test]
    fn a_pipe_told_to_stop_accepting_serves_nobody_before_it_is_taken_down() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let server =
            ControlServer::start(dir.path().join(crate::control_protocol::SOCKET_NAME), &app)
                .unwrap();
        let until = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !done() {
                assert!(Instant::now() < deadline, "{what}");
                std::thread::yield_now();
            }
        };
        until("every pipe waits for a client", &|| {
            server.shared.streams.lock().slots.len() == server.threads.len()
        });
        server.stop_accepting();
        until("no pipe waits any more", &|| {
            server.shared.alive.load(Ordering::Acquire) == 0
        });
        assert!(Pipe::open(server.pipe()).is_err());
        assert!(!server.healthy());
    }

    #[test]
    fn an_idle_subscriber_receives_events_and_shutdown_wakes_its_reader() {
        use serde_json::json;
        use std::io::Read as _;

        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let server =
            ControlServer::start(dir.path().join(crate::control_protocol::SOCKET_NAME), &app)
                .unwrap();
        let mut client = Pipe::open(server.pipe()).unwrap();
        let wait = Duration::from_secs(3);
        client.set_deadline(Instant::now() + wait);
        writeln!(
            client,
            "{}",
            json!({"id":1,"method":"subscribe","params":{"events":["app.activated"]}})
        )
        .unwrap();

        let (sent, subscribed) = std::sync::mpsc::channel();
        let reading = std::thread::spawn({
            let client = client.clone();
            move || {
                let mut reader = BufReader::new(client);
                sent.send(read_json_line(&mut reader)).unwrap();
                read_json_line(&mut reader)
            }
        });
        let deadline = Instant::now() + wait;
        let answer = loop {
            app.pump();
            match subscribed.recv_timeout(Duration::from_millis(5)) {
                Ok(answer) => break answer,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                Err(problem) => panic!("subscribe did not answer: {problem}"),
            }
        };
        assert!(answer.get("result").is_some());
        assert!(!reading.is_finished());
        crate::control_events::emit("app.activated", json!({"test": true}));
        assert_eq!(reading.join().unwrap()["event"], "app.activated");

        client.set_deadline(Instant::now() + wait);
        let (stopped, left) = std::sync::mpsc::channel();
        let scope = crate::control_scope::ControlScope::current();
        std::thread::spawn(move || {
            scope.run(|| drop(server));
            let _ = stopped.send(());
        });
        left.recv_timeout(Duration::from_secs(1))
            .expect("the listener stopped");
        assert_eq!(client.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn closing_a_pipe_during_a_request_retires_its_grant_promptly() {
        use crate::control_methods::{DEVTOOLS_ENDPOINT_CALL, DEVTOOLS_REVOKE_CALL};
        use serde_json::json;

        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, engine) = app_with_control();
        let (issued, grant) = std::sync::mpsc::channel();
        engine.set_service_handler(DEVTOOLS_ENDPOINT_CALL, move |_, args| {
            let id = args["grant"].as_str().unwrap();
            issued.send(id.to_owned()).unwrap();
            Ok(json!({"grant": id, "port": 9222, "generation": 1, "token": "test-token-for-a-pipe"}))
        });
        let (revoked, revocations) = std::sync::mpsc::channel();
        engine.set_service_handler(DEVTOOLS_REVOKE_CALL, move |_, args| {
            let id = args["grant"].as_str().unwrap();
            if id == "c0" {
                return Ok(json!({"revoked": false, "closed": 0}));
            }
            revoked.send(id.to_owned()).unwrap();
            Ok(json!({"revoked": true, "closed": 0}))
        });
        let dir = tempfile::tempdir().unwrap();
        let server =
            ControlServer::start(dir.path().join(crate::control_protocol::SOCKET_NAME), &app)
                .unwrap();
        let mut client = Pipe::open(server.pipe()).unwrap();
        let wait = Duration::from_secs(3);
        client.set_deadline(Instant::now() + wait);
        writeln!(
            client,
            "{}",
            json!({"id":1,"method":"control.devtoolsEndpoint"})
        )
        .unwrap();
        let reading = std::thread::spawn({
            let client = client.clone();
            move || read_json_line(&mut BufReader::new(client))
        });
        let deadline = Instant::now() + wait;
        while !reading.is_finished() && Instant::now() < deadline {
            app.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            reading.join().unwrap()["result"]["token"],
            "test-token-for-a-pipe"
        );
        let id = grant.try_recv().unwrap();
        let connection = id.strip_prefix('c').unwrap().parse().unwrap();
        assert!(app.control_connection_live(connection));

        let (woken, queued) = std::sync::mpsc::channel();
        app.set_waker(move || {
            let _ = woken.send(());
        });
        while queued.try_recv().is_ok() {}
        writeln!(client, "{}", json!({"id":2,"method":"windows"})).unwrap();
        queued
            .recv_timeout(wait)
            .expect("the second request is pending");
        writeln!(client, "{}", json!({"id":3,"method":"status"})).unwrap();
        drop(client);

        let deadline = Instant::now() + Duration::from_secs(1);
        while app.control_connection_live(connection) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!app.control_connection_live(connection));
        let deadline = Instant::now() + wait;
        let revoked = loop {
            app.pump();
            match revocations.recv_timeout(Duration::from_millis(5)) {
                Ok(revoked) => break revoked,
                Err(_) => assert!(Instant::now() < deadline, "the grant is still live"),
            }
        };
        assert_eq!(revoked, id);
    }

    const PATIENT: Duration = Duration::from_secs(30);
    const NEVER: Duration = Duration::from_secs(3600);

    fn within(limit: Duration) -> impl Fn() -> bool {
        let by = Instant::now() + limit;
        move || Instant::now() >= by
    }

    fn instance() -> (tempfile::TempDir, String, Pipe) {
        let dir = tempfile::tempdir().unwrap();
        let name = own_pipe_name(&dir.path().join(crate::control_protocol::SOCKET_NAME)).unwrap();
        let sid = identity::sid_string(&identity::current_user().unwrap()).unwrap();
        let slot = create_instance(&name, true, &owner_only(&sid).unwrap()).unwrap();
        (dir, name, slot)
    }

    fn lines_waiting(client: &Pipe) -> usize {
        let mut waiting = vec![0; PIPE_BUFFER as usize];
        let mut length = 0;
        let looked = unsafe {
            PeekNamedPipe(
                client.as_raw_handle(),
                waiting.as_mut_ptr().cast(),
                PIPE_BUFFER,
                &mut length,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_ne!(looked, 0, "{}", io::Error::last_os_error());
        waiting[..length as usize]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
    }

    fn eventually(what: &str, mut met: impl FnMut() -> bool) {
        let over = within(PATIENT);
        while !met() {
            assert!(!over(), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn listener_with_five_unread_events(server: &ControlServer, app: &AppCoordinator) -> Pipe {
        let mut client = Pipe::open(server.pipe()).unwrap();
        client.set_deadline(Instant::now() + PATIENT);
        let ask =
            serde_json::json!({"id":1,"method":"subscribe","params":{"events":["app.activated"]}});
        writeln!(client, "{ask}").unwrap();
        let reading = std::thread::spawn({
            let client = client.clone();
            move || read_json_line(&mut BufReader::new(client))
        });
        eventually("subscribe never answered", || {
            app.pump();
            reading.is_finished()
        });
        assert!(reading.join().unwrap().get("result").is_some());
        for n in 0..5 {
            crate::control_events::emit("app.activated", serde_json::json!({ "n": n }));
        }
        eventually("the events never arrived", || lines_waiting(&client) == 5);
        client
    }

    fn end_connection(server: &ControlServer, client: &Pipe) {
        client.clone().write_all(&vec![b'x'; MAX_LINE + 1]).unwrap();
        eventually("the connection never ended", || {
            server.shared.streams.lock().peers.is_empty()
        });
        std::thread::sleep(Duration::from_millis(300));
    }

    fn leave(server: ControlServer) -> std::sync::mpsc::Receiver<()> {
        let (stopped, left) = std::sync::mpsc::channel();
        let scope = crate::control_scope::ControlScope::current();
        std::thread::spawn(move || {
            scope.run(|| drop(server));
            let _ = stopped.send(());
        });
        left
    }

    fn status_of(app: &AppCoordinator, name: &str) -> Value {
        let mut client = None;
        eventually("the name never served again", || {
            client = Pipe::open(name).ok();
            client.is_some()
        });
        let mut client = client.unwrap();
        client.set_deadline(Instant::now() + PATIENT);
        writeln!(client, "{}", serde_json::json!({"id":7,"method":"status"})).unwrap();
        let reading = std::thread::spawn(move || read_json_line(&mut BufReader::new(client)));
        eventually("status never answered", || {
            app.pump();
            reading.is_finished()
        });
        reading.join().unwrap()
    }

    fn five_events(reader: &mut impl io::BufRead) {
        for n in 0..5 {
            assert_eq!(read_json_line(reader)["data"]["n"], n);
        }
    }

    #[test]
    fn events_unread_when_ardia_quits_can_still_be_read() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = ControlServer::start(path, &app).unwrap();
        server.shared.reader_wait.set(NEVER, NEVER);
        let client = listener_with_five_unread_events(&server, &app);
        let left = leave(server);
        let early = left.recv_timeout(Duration::from_millis(300));
        five_events(&mut BufReader::new(client));
        assert!(early.is_err(), "Ardia left before its events were read");
        left.recv_timeout(PATIENT)
            .expect("Ardia leaves once they are read");
    }

    #[test]
    fn events_unread_when_one_connection_ends_can_be_read_and_the_slot_serves_again() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = ControlServer::start(path, &app).unwrap();
        server.shared.reader_wait.set(NEVER, NEVER);
        let client = listener_with_five_unread_events(&server, &app);
        end_connection(&server, &client);
        let mut reader = BufReader::new(client);
        five_events(&mut reader);
        assert_eq!(read_json_line(&mut reader)["error"]["code"], "bad_request");
        assert_eq!(status_of(&app, server.pipe())["id"], 7);
    }

    #[test]
    fn a_paused_reader_holds_up_neither_another_program_nor_the_quit() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = ControlServer::start(path, &app).unwrap();
        server
            .shared
            .reader_wait
            .set(NEVER, Duration::from_millis(250));
        let paused = listener_with_five_unread_events(&server, &app);
        end_connection(&server, &paused);
        assert!(
            Pipe::open(server.pipe()).is_err(),
            "the slot still waits for its paused reader"
        );
        let names = pipe_names(dir.path(), server.pipe());
        assert_eq!(status_of(&app, &names[1])["id"], 7);
        let primary = server.pipe().to_owned();
        leave(server)
            .recv_timeout(PATIENT)
            .expect("the quit doesn't wait for the paused reader's own limit");
        let sid = identity::sid_string(&identity::current_user().unwrap()).unwrap();
        assert!(
            create_instance(&primary, true, &owner_only(&sid).unwrap()).is_ok(),
            "the next Ardia can take the name while the paused program lives"
        );
        drop(paused);
    }

    #[test]
    fn a_program_blocked_in_a_read_with_nothing_waiting_is_not_waited_for() {
        use std::io::Read as _;
        let (_dir, name, slot) = instance();
        let mut client = Pipe::open(&name).unwrap();
        assert!(wait_for_client(&slot.new_connection()));
        let reading = std::thread::spawn(move || client.read(&mut [0; 4096]));
        std::thread::sleep(Duration::from_millis(200));
        let gave_up = std::cell::Cell::new(false);
        let over = within(PATIENT);
        assert!(slot.disconnect_once_read(|| {
            gave_up.set(over());
            gave_up.get()
        }));
        assert!(!gave_up.get());
        assert_eq!(reading.join().unwrap().unwrap(), 0);
    }

    #[test]
    fn a_reader_that_leaves_ends_the_wait() {
        let (_dir, name, slot) = instance();
        let client = Pipe::open(&name).unwrap();
        assert!(wait_for_client(&slot.new_connection()));
        slot.clone().write_all(b"unread\n").unwrap();
        let leaving = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(client);
        });
        let over = within(PATIENT);
        slot.disconnect_once_read(&over);
        assert!(!over());
        leaving.join().unwrap();
    }

    #[test]
    fn peer_state_reports_a_close_with_unread_pipe_data() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let user = identity::current_user().unwrap();
        let sid = identity::sid_string(&user).unwrap();
        let name = own_pipe_name(&socket).unwrap();
        let server = create_instance(&name, true, &owner_only(&sid).unwrap()).unwrap();
        let mut client = Pipe::open(&name).unwrap();
        assert!(wait_for_client(&server));
        client.write_all(b"unread trailing bytes").unwrap();
        assert!(!server.peer_left());
        drop(client);
        assert!(server.peer_left());
    }

    #[test]
    fn an_old_connection_cannot_cancel_io_on_a_reused_slot() {
        use std::io::Read as _;
        use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let user = identity::current_user().unwrap();
        let sid = identity::sid_string(&user).unwrap();
        let name = own_pipe_name(&socket).unwrap();
        let slot = create_instance(&name, true, &owner_only(&sid).unwrap()).unwrap();
        let first = slot.new_connection();
        let client = Pipe::open(&name).unwrap();
        assert!(wait_for_client(&first));
        first.cancel_and_drain();
        assert_ne!(unsafe { DisconnectNamedPipe(slot.as_raw_handle()) }, 0);
        drop(client);

        let mut second = slot.new_connection();
        let (started, connected) = std::sync::mpsc::channel();
        let (finished, read) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            second.set_deadline(Instant::now() + Duration::from_secs(3));
            assert!(wait_for_client(&second));
            started.send(()).unwrap();
            let mut byte = [0];
            second.set_deadline(Instant::now() + Duration::from_secs(3));
            let result = second.read_exact(&mut byte).map(|()| byte);
            finished.send(result).unwrap();
        });
        assert_ne!(unsafe { WaitNamedPipeW(wide(&name).as_ptr(), 3_000) }, 0);
        let mut client = Pipe::open(&name).unwrap();
        connected.recv_timeout(Duration::from_secs(3)).unwrap();
        first.cancel();
        client.write_all(b"x").unwrap();
        assert_eq!(
            read.recv_timeout(Duration::from_secs(3)).unwrap().unwrap(),
            *b"x"
        );
        reader.join().unwrap();
    }

    #[test]
    fn a_running_server_publishes_all_of_its_independent_slots() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let server = ControlServer::start(socket, &app).unwrap();
        let names: HashSet<_> = pipe_names(dir.path(), server.pipe()).into_iter().collect();
        assert_eq!(names.len(), PIPE_INSTANCES);
        assert!(names.contains(server.pipe()));
        let sid = identity::sid_string(&identity::current_user().unwrap()).unwrap();
        let descriptor = owner_only(&sid).unwrap();
        for name in names {
            assert!(create_instance(&name, false, &descriptor).is_err());
        }
    }

    #[test]
    fn the_primary_pipe_serves_when_the_slot_list_cannot_be_published() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(PIPE_DIRECTORY)).unwrap();
        let server =
            ControlServer::start(dir.path().join(crate::control_protocol::SOCKET_NAME), &app)
                .unwrap();
        assert_eq!(server.instances.len(), 1);
        let client = Pipe::open(server.pipe()).unwrap();
        let user = identity::current_user().unwrap();
        assert!(identity::server_is(&client, &user, std::process::id()));
    }

    #[test]
    fn launch_handoff_retries_after_an_unread_capacity_refusal_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let sid = identity::sid_string(&identity::current_user().unwrap()).unwrap();
        let name = own_pipe_name(&socket).unwrap();
        let descriptor = owner_only(&sid).unwrap();
        let slot = create_instance(&name, true, &descriptor).unwrap();
        let mut first_client = Some(Pipe::open(&name).unwrap());
        let refused = slot.new_connection();
        assert!(wait_for_client(&refused));
        write_refusal(
            refused.clone(),
            crate::control_doorbell::refusal_line(crate::control_doorbell::Outcome::Full),
        );
        refused.cancel_and_drain();
        assert_ne!(unsafe { DisconnectNamedPipe(slot.as_raw_handle()) }, 0);

        let url = "https://handed.example/";
        let next = pipe_slot_name(&name, Uuid::new_v4());
        let mut accepted = create_instance(&next, true, &descriptor).unwrap();
        let server = std::thread::spawn(move || {
            accepted.set_deadline(Instant::now() + Duration::from_secs(3));
            if !wait_for_client(&accepted) {
                return None;
            }
            let request = read_json_line(&mut BufReader::new(accepted.clone()));
            writeln!(
                accepted,
                "{}",
                serde_json::json!({ "id": request["id"], "result": { "opened": true } })
            )
            .unwrap();
            Some(request)
        });

        let mut deliveries = [crate::instance::LinkDelivery::Pending];
        crate::instance::forward_pipe_links(
            &[url.into()],
            &mut deliveries,
            Duration::from_secs(3),
            |_| first_client.take().map_or_else(|| Pipe::open(&next), Ok),
        )
        .unwrap();
        let request = server
            .join()
            .unwrap()
            .expect("the launch retried after the disconnect");
        assert_eq!(request["params"]["url"], url);
        assert_eq!(deliveries, [crate::instance::LinkDelivery::Opened]);
    }

    #[test]
    fn a_written_link_is_not_resent_if_its_acknowledgment_is_lost() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let sid = identity::sid_string(&identity::current_user().unwrap()).unwrap();
        let name = own_pipe_name(&socket).unwrap();
        let first = create_instance(&name, true, &owner_only(&sid).unwrap()).unwrap();
        let server = std::thread::spawn(move || {
            assert!(wait_for_client(&first));
            first.set_deadline(Instant::now() + Duration::from_secs(3));
            read_json_line(&mut BufReader::new(first))
        });

        let url = "https://handed.example/";
        let mut deliveries = [crate::instance::LinkDelivery::Pending];
        let mut connections = 0;
        crate::instance::forward_pipe_links(
            &[url.into()],
            &mut deliveries,
            Duration::from_secs(3),
            |_| {
                connections += 1;
                Pipe::open(&name)
            },
        )
        .unwrap();
        assert_eq!(server.join().unwrap()["params"]["url"], url);
        assert_eq!(connections, 1);
        assert_eq!(deliveries, [crate::instance::LinkDelivery::Written]);
    }

    #[test]
    fn launch_handoff_retries_a_full_pipe_until_a_slot_frees() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let crate::instance::Claim::Ours(_lock) = crate::instance::claim(dir.path()).unwrap()
        else {
            panic!("the test owns the data folder");
        };
        let sid = identity::sid_string(&identity::current_user().unwrap()).unwrap();
        let name = own_pipe_name(&socket).unwrap();
        let slot = create_instance(&name, true, &owner_only(&sid).unwrap()).unwrap();
        let url = "https://handed.example/";
        let server = std::thread::spawn(move || {
            let refused = slot.new_connection();
            refused.set_deadline(Instant::now() + Duration::from_secs(3));
            assert!(wait_for_client(&refused));
            let request = read_json_line(&mut BufReader::new(refused.clone()));
            assert_eq!(request["params"]["url"], url);
            write_refusal(
                refused.clone(),
                crate::control_doorbell::refusal_line(crate::control_doorbell::Outcome::Full),
            );
            refused.cancel_and_drain();
            assert!(slot.disconnect_once_read(within(NEVER)));

            let mut accepted = slot.new_connection();
            accepted.set_deadline(Instant::now() + Duration::from_secs(3));
            if !wait_for_client(&accepted) {
                return None;
            }
            let request = read_json_line(&mut BufReader::new(accepted.clone()));
            writeln!(
                accepted,
                "{}",
                serde_json::json!({ "id": request["id"], "result": { "opened": true } })
            )
            .unwrap();
            Some(request)
        });
        let opened = crate::instance::forward(&socket, &[url.into()], Duration::from_secs(3));
        let retried = server
            .join()
            .unwrap()
            .expect("the launch retried the full pipe");
        assert_eq!(retried["params"]["url"], url);
        assert_eq!(opened.unwrap(), 1);
    }

    #[test]
    fn takeover_keeps_only_unwritten_links_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let crate::instance::Claim::Ours(lock) = crate::instance::claim(dir.path()).unwrap() else {
            panic!("the test owns the data folder");
        };
        let sid = identity::sid_string(&identity::current_user().unwrap()).unwrap();
        let name = own_pipe_name(&socket).unwrap();
        let mut first = create_instance(&name, true, &owner_only(&sid).unwrap()).unwrap();
        let server = std::thread::spawn(move || {
            first.set_deadline(Instant::now() + Duration::from_secs(3));
            assert!(wait_for_client(&first));
            let mut reader = BufReader::new(first.clone());
            let request = read_json_line(&mut reader);
            assert_eq!(request["params"]["url"], "https://example.com/a");
            writeln!(
                first,
                "{}",
                serde_json::json!({ "id": request["id"], "result": { "opened": true } })
            )
            .unwrap();
            let request = read_json_line(&mut reader);
            assert_eq!(request["params"]["url"], "https://example.com/b");
            drop(lock);
        });

        let parsed = crate::cli::parse(
            [
                "ardia".into(),
                "--data-dir".into(),
                dir.path().as_os_str().to_owned(),
                "https://example.com/a".into(),
                "https://example.com/b".into(),
                "https://example.com/a".into(),
            ],
            &|_| None,
        );
        let crate::cli::CliOutcome::Run(mut config) = parsed else {
            panic!("no launch config");
        };
        assert!(matches!(
            crate::instance::claim(dir.path()).unwrap(),
            crate::instance::Claim::Taken { .. }
        ));
        assert_eq!(
            crate::instance::hand_off_with(&mut config, None, Duration::from_secs(3), None),
            1
        );
        server.join().unwrap();
        let crate::instance::Claim::Ours(_new_owner) = crate::instance::claim(dir.path()).unwrap()
        else {
            panic!("the relaunch took over the data folder");
        };
        assert_eq!(config.open_urls, ["https://example.com/a"]);
    }

    #[test]
    fn launch_handoff_retries_until_the_lock_owner_pid_is_current() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = app_with_control();
        let dir = tempfile::tempdir().unwrap();
        let crate::instance::Claim::Ours(lock) = crate::instance::claim(dir.path()).unwrap() else {
            panic!("the test owns the data folder");
        };
        let owner_file = lock.path().with_extension("pid");
        std::fs::write(&owner_file, "0").unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let _server = ControlServer::start(socket.clone(), &app).unwrap();
        let wait = Duration::from_secs(3);
        let forwarding = std::thread::spawn(move || {
            crate::instance::forward(&socket, &["https://handed.example/".into()], wait)
        });

        std::thread::sleep(Duration::from_millis(250));
        assert!(!forwarding.is_finished());
        std::fs::write(&owner_file, std::process::id().to_string()).unwrap();

        let deadline = Instant::now() + wait;
        while !forwarding.is_finished() && Instant::now() < deadline {
            app.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(forwarding.join().unwrap().unwrap(), 1);
    }

    #[test]
    fn a_refusal_survives_until_the_client_reads_it() {
        use std::io::BufRead as _;

        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let name = own_pipe_name(&socket).unwrap();
        let user = identity::current_user().unwrap();
        let sid = identity::sid_string(&user).unwrap();
        let slot = create_instance(&name, true, &owner_only(&sid).unwrap()).unwrap();
        let server = slot.new_connection();
        let client = Pipe::open(&name).unwrap();
        client.set_deadline(Instant::now() + PATIENT);
        assert!(wait_for_client(&server));
        let writer = std::thread::spawn(move || {
            write_refusal(server.clone(), "refused");
            server.cancel_and_drain();
            assert!(slot.disconnect_once_read(within(NEVER)));
        });
        std::thread::sleep(Duration::from_millis(50));
        let mut line = String::new();
        BufReader::new(client).read_line(&mut line).unwrap();
        assert_eq!(line, "refused\n");
        writer.join().unwrap();
    }

    #[test]
    fn a_second_launch_hands_its_links_to_the_running_pipe() {
        use std::io::BufRead;

        let user = identity::current_user().unwrap();
        let sid = identity::sid_string(&user).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join(crate::control_protocol::SOCKET_NAME);
        let crate::instance::Claim::Ours(_lock) = crate::instance::claim(dir.path()).unwrap()
        else {
            panic!("the test owns the data folder");
        };
        let name = own_pipe_name(&socket).unwrap();
        let descriptor = owner_only(&sid).unwrap();
        let first = create_instance(&name, true, &descriptor).unwrap();
        let server = std::thread::spawn(move || {
            assert!(wait_for_client(&first));
            let mut reader = BufReader::new(first.clone());
            let mut writer = first;
            let mut asked = Vec::new();
            for _ in 0..2 {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                asked.push(request["params"]["url"].as_str().unwrap().to_owned());
                writeln!(
                    writer,
                    "{}",
                    serde_json::json!({ "id": request["id"], "result": {"opened": true} })
                )
                .unwrap();
            }
            asked
        });
        let urls = vec![
            "https://a.example/".to_owned(),
            "https://b.example/".to_owned(),
        ];
        let opened = crate::instance::forward(&socket, &urls, Duration::from_secs(5)).unwrap();
        assert_eq!(opened, 2);
        assert_eq!(server.join().unwrap(), urls);
        let elsewhere = tempfile::tempdir().unwrap();
        assert!(
            crate::instance::forward(
                &elsewhere.path().join(crate::control_protocol::SOCKET_NAME),
                &urls,
                Duration::from_millis(300)
            )
            .is_err()
        );
    }

    #[test]
    fn a_pipe_name_can_be_taken_only_once_and_only_by_this_user() {
        let user = identity::current_user().unwrap();
        let sid = identity::sid_string(&user).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let name = pipe_name(&dir.path().join("ArdiaControl.sock"), &sid).unwrap();
        let descriptor = owner_only(&sid).unwrap();
        let first = create_instance(&name, true, &descriptor).unwrap();
        assert!(create_instance(&name, true, &descriptor).is_err());
        let duplicate = create_instance(&name, false, &descriptor);
        assert!(duplicate.is_err());
        let client = std::thread::spawn(move || Pipe::open(&name).unwrap());
        assert!(wait_for_client(&first));
        let client = client.join().unwrap();
        assert!(identity::client_is(&first, &user));
        assert!(identity::server_is(&client, &user, std::process::id()));
        assert!(!identity::server_is(&client, &user, 0));
        assert!(!identity::client_is(&first, &[1, 2, 3]));
        let token = crate::control_peer::peer_token(&first).unwrap();
        assert!(crate::control_peer::launched_from_ardia(&token));
    }
}
