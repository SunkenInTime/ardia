use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod cmd;
#[cfg_attr(not(test), expect(dead_code))]
#[path = "../../os_fs"]
mod os_fs {
    pub mod busy;
    pub mod version_file;
}

fn read(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let mut file = os_fs::busy::once_free(|| std::fs::File::open(path), std::thread::sleep).ok()?;
    let mut bytes = vec![0; limit + 1];
    let len = file.read(&mut bytes).ok()?;
    if len > limit || file.metadata().ok()?.len() != len as u64 {
        return None;
    }
    bytes.truncate(len);
    Some(bytes)
}

fn target(exe: &Path) -> Option<PathBuf> {
    let text = String::from_utf8(read(&exe.with_extension("cmd"), 8192)?).ok()?;
    let (owner, rest) = cmd::marker_of(&text)?.split_once("/current/")?;
    if !cmd::native(rest.as_bytes()) {
        return None;
    }
    let bin = exe.parent()?;
    let normalized = |path: &Path| path.to_string_lossy().replace('\\', "/");
    let here = normalized(bin);
    let store = bin.ancestors().find_map(|root| {
        ["Programs", "ProgramsV3"].into_iter().find_map(|name| {
            let store = root.join(name);
            let climb = cmd::climb(&here, &normalized(&store))?;
            (cmd::text(owner, "current", rest, &climb)? == text).then_some(store)
        })
    })?;
    let plugin = store.join(owner);
    let pointer = plugin.join("current");
    let version = os_fs::version_file::read_whole(|| read(&pointer, 4096), std::thread::sleep)?;
    cmd::is_version(&version).then(|| plugin.join(version).join(rest))
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
}

extern "system" fn wait_for_child(event: u32) -> i32 {
    const CTRL_C_EVENT: u32 = 0;
    const CTRL_BREAK_EVENT: u32 = 1;
    i32::from(matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT))
}

fn main() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let program = target(&exe).ok_or_else(|| {
        io::Error::other(
            "Ardia couldn't find the linked program. Try linking it again in Settings.",
        )
    })?;
    if unsafe { SetConsoleCtrlHandler(wait_for_child, 1) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let status = Command::new(program)
        .args(std::env::args_os().skip(1))
        .status()?;
    std::process::exit(status.code().unwrap_or(1))
}
