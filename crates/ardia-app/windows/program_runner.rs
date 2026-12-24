use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[used]
static MARK: [u8; 24] = *b"ARDIA-PROGRAM-RUNNER-v1;";

const LAUNCHER_LIMIT: u64 = 8192;
const POINTER: &str = "@set /p ARDIA_VERSION=<\"%~dp0";
const PROGRAM: &str = "@\"%~dp0";
const VERSION: &str = "%ARDIA_VERSION%";
const RECORD: &str = "@set \"ARDIA_LAUNCHER=";

type Handle = *mut core::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
    fn CreateJobObjectW(security: Handle, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, class: i32, limits: *const u64, size: u32) -> i32;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
}

const EXTENDED_LIMITS: i32 = 9;
const ENDS_WITH_ITS_RUNNER: u64 = 0x2000;
const ITS_CHILDREN_LIVE_ON: u64 = 0x1000;

#[derive(Debug, PartialEq)]
pub struct Launcher {
    pub record: String,
    pub pointer: String,
    pub program: String,
}

pub fn parse(text: &str) -> Option<Launcher> {
    let after = |start: &str, end: &str| {
        text.lines()
            .find_map(|line| line.trim_end().strip_prefix(start)?.strip_suffix(end))
            .map(str::to_owned)
    };
    let launcher = Launcher {
        record: after(RECORD, "\"")?,
        pointer: after(POINTER, "\"")?,
        program: after(PROGRAM, "\" %*")?,
    };
    launcher.program.contains(VERSION).then_some(launcher)
}

pub fn is_version(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

pub fn after_program_name(line: &[u16]) -> &[u16] {
    let quote = u16::from(b'"');
    let mut quoted = false;
    let end = line
        .iter()
        .position(|c| {
            if *c == quote {
                quoted = !quoted;
            }
            !quoted && matches!(*c, 0x20 | 0x09)
        })
        .unwrap_or(line.len());
    let rest = &line[end..];
    let start = rest
        .iter()
        .position(|c| !matches!(*c, 0x20 | 0x09))
        .unwrap_or(rest.len());
    &rest[start..]
}

fn arguments() -> OsString {
    let line = unsafe {
        let start = GetCommandLineW();
        let mut length = 0;
        while *start.add(length) != 0 {
            length += 1;
        }
        std::slice::from_raw_parts(start, length)
    };
    OsString::from_wide(after_program_name(line))
}

fn target(own: &Path) -> Option<(PathBuf, String, String)> {
    let folder = own.parent()?;
    let record = own.with_extension("cmd");
    if std::fs::metadata(&record).ok()?.len() > LAUNCHER_LIMIT {
        return None;
    }
    let launcher = parse(&std::fs::read_to_string(&record).ok()?)?;
    let pointed = std::fs::read_to_string(folder.join(&launcher.pointer)).ok()?;
    let version = pointed.lines().next()?.to_owned();
    if !is_version(&version) {
        return None;
    }
    let program = folder.join(launcher.program.replace(VERSION, &version));
    Some((program, launcher.record, version))
}

unsafe extern "system" fn leave_it_to_the_program(_: u32) -> i32 {
    1
}

fn end_together(process: Handle) {
    let mut limits = [0u64; 18];
    limits[2] = ENDS_WITH_ITS_RUNNER | ITS_CHILDREN_LIVE_ON;
    unsafe {
        let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
        if !job.is_null()
            && SetInformationJobObject(
                job,
                EXTENDED_LIMITS,
                limits.as_ptr(),
                size_of_val(&limits) as u32,
            ) != 0
        {
            AssignProcessToJobObject(job, process);
        }
    }
}

fn run(own: &Path) -> Result<i32, String> {
    let (program, record, version) = target(own).ok_or_else(|| {
        "this command isn't installed any more; turn it on in Ardia's Settings › Plugins".to_owned()
    })?;
    let program = std::fs::canonicalize(&program)
        .map(|real| {
            let text: Vec<u16> = real.as_os_str().encode_wide().collect();
            let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
            let drive = text.get(5) == Some(&u16::from(b':'));
            match text.strip_prefix(verbatim.as_slice()) {
                Some(plain) if drive => PathBuf::from(OsString::from_wide(plain)),
                _ => real,
            }
        })
        .map_err(|problem| format!("{} can't be found: {problem}", program.display()))?;
    unsafe { SetConsoleCtrlHandler(Some(leave_it_to_the_program), 1) };
    let mut child = Command::new(&program)
        .raw_arg(arguments())
        .env("ARDIA_LAUNCHER", record)
        .env("ARDIA_VERSION", version)
        .spawn()
        .map_err(|problem| format!("{} didn't start: {problem}", program.display()))?;
    end_together(child.as_raw_handle());
    let status = child
        .wait()
        .map_err(|problem| format!("{} can't be followed: {problem}", program.display()))?;
    Ok(status.code().unwrap_or(1))
}

fn main() {
    std::hint::black_box(&MARK);
    let own = std::env::current_exe().unwrap_or_default();
    match run(&own) {
        Ok(code) => std::process::exit(code),
        Err(problem) => {
            let name = own
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            eprintln!("{name}: {problem}");
            std::process::exit(1);
        }
    }
}
