use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::{
    alive, copies_a_runner, digest, is_really_at, launched_from_ardia, on_a_local_drive,
    pinned_image, resolve, token_of,
};
use crate::control_peer::{ControlPeer, PeerToken, Policy, Signer, Verdict};

struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn system(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").expect("the Windows folder");
    PathBuf::from(root).join("System32").join(name)
}

fn run_copy(of: &str, at: &Path, args: &[&str]) -> (Program, PeerToken) {
    std::fs::copy(system(of), at).unwrap();
    let mut command = Command::new(at);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    let child = crate::spawn::spawn(&mut command).unwrap();
    let token = token_of(child.id()).expect("a running program has a token");
    (Program(child), token)
}

const WAITING: &[&str] = &["waiting"];

fn seen(token: &PeerToken) -> ControlPeer {
    resolve(token, &|| false)
}

fn hash_of(path: &Path) -> String {
    digest(&mut std::fs::File::open(path).unwrap(), &|| false).unwrap()
}

#[test]
fn a_windows_program_is_keyed_by_the_hash_of_the_file_it_runs_and_rings_until_approved() {
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("agent.exe");
    let (_program, token) = run_copy("findstr.exe", &agent, WAITING);
    let peer = seen(&token);
    assert_eq!(peer.name(), "agent.exe");
    assert_eq!(peer.signer, Signer::Unchecked);
    assert_eq!(peer.cdhash, Some(hash_of(&agent)));
    let key = peer.approval_key().expect("a key");
    let policy = Policy::default();
    assert_eq!(
        policy.verdict(&peer, &[], 0.0),
        Verdict::Ask(Some(key.clone()))
    );
    let approval = peer.approval(&key, 0.0, None);
    assert_eq!(
        policy.verdict(&peer, &[approval], 0.0),
        Verdict::Approved(key)
    );
    assert!(!launched_from_ardia(&token));
}

#[test]
fn a_file_put_where_a_running_windows_program_was_never_lends_it_its_identity() {
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("agent.exe");
    let moved = dir.path().join("moved.exe");
    let (_program, token) = run_copy("findstr.exe", &agent, WAITING);
    let own_hash = hash_of(&agent);
    std::fs::rename(&agent, &moved).unwrap();
    std::fs::copy(system("where.exe"), &agent).unwrap();
    let stolen = hash_of(&agent);
    let peer = seen(&token);
    assert_ne!(peer.cdhash, Some(stolen));
    assert!(peer.cdhash.is_none_or(|hash| hash == own_hash));
}

fn link_folder(link: &Path, to: &Path) {
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, to])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

#[test]
fn a_file_reached_through_a_swapped_folder_never_stands_in_for_a_program() {
    let dir = tempfile::tempdir().unwrap();
    let folder = |name: &str| dir.path().join(name);
    let approved = folder("approved").join("agent.exe");
    std::fs::create_dir(folder("approved")).unwrap();
    std::fs::copy(system("where.exe"), &approved).unwrap();
    let file = std::fs::File::open(&approved).unwrap();
    assert!(is_really_at(&file, &approved));
    link_folder(&folder("swapped"), &folder("approved"));
    let through = folder("swapped").join("agent.exe");
    let file = std::fs::File::open(&through).unwrap();
    assert!(!is_really_at(&file, &through));

    let copy = folder("approved").join("running.exe");
    let (_program, _) = run_copy("findstr.exe", &copy, WAITING);
    let mut command = Command::new(folder("swapped").join("running.exe"));
    command
        .args(WAITING)
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    let started = Program(crate::spawn::spawn(&mut command).unwrap());
    let peer = seen(&token_of(started.0.id()).unwrap());
    assert_eq!(peer.cdhash, Some(hash_of(&copy)), "{peer:?}");
}

#[test]
fn a_program_file_cannot_be_moved_or_written_while_it_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("agent.exe");
    let (_program, token) = run_copy("findstr.exe", &agent, WAITING);
    let pinned = pinned_image(token.pid() as u32).expect("the image");
    assert!(std::fs::rename(&agent, dir.path().join("moved.exe")).is_err());
    drop(pinned);
    std::fs::rename(&agent, dir.path().join("moved.exe")).unwrap();
}

#[test]
fn a_renamed_copy_of_a_windows_shell_can_only_be_allowed_once() {
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("agent.exe");
    let (_program, token) = run_copy("cmd.exe", &agent, &["/k"]);
    let hash = hash_of(&agent);
    let size = std::fs::metadata(&agent).unwrap().len();
    let folders = || [system("")];
    assert!(copies_a_runner(folders(), size, &hash, &|| false).unwrap());
    assert!(!copies_a_runner(folders(), size, "c0ffee", &|| false).unwrap());
    let asked = std::cell::Cell::new(0);
    let leaves_after_three = || asked.replace(asked.get() + 1) >= 3;
    assert!(copies_a_runner(folders(), u64::MAX, &hash, &leaves_after_three).is_err());
    assert_eq!(asked.get(), 4, "the scan ends as soon as the program left");
    let peer = seen(&token);
    assert_eq!(peer.name(), "agent.exe");
    assert_eq!(peer.approval_key(), None);
}

#[test]
fn a_windows_program_that_ended_or_whose_pid_was_reused_is_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("agent.exe");
    let (program, token) = run_copy("findstr.exe", &agent, WAITING);
    assert!(alive(&token));
    let mut other = token;
    other.0[7] ^= 1;
    assert!(!alive(&other));
    assert_eq!(seen(&other), ControlPeer::unknown(token.pid()));
    drop(program);
    assert!(!alive(&token));
    assert_eq!(seen(&token), ControlPeer::unknown(token.pid()));
    assert_eq!(token_of(0), None);
}

#[test]
fn hashing_stops_when_the_caller_leaves_and_never_reads_a_network_drive() {
    let own = std::env::current_exe().unwrap();
    let mut file = std::fs::File::open(&own).unwrap();
    assert_eq!(digest(&mut file, &|| true), None);
    assert!(on_a_local_drive(&own));
    assert!(!on_a_local_drive(Path::new(r"\\server\share\agent.exe")));
    assert!(!on_a_local_drive(Path::new("agent.exe")));
    let me = token_of(std::process::id()).unwrap();
    assert!(launched_from_ardia(&me));
}
