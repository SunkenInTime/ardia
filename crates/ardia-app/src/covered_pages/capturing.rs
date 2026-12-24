use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;

use windows_sys::Wdk::Storage::FileSystem::{
    FileProcessIdsUsingFileInformation, NtQueryInformationFile,
};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES;
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

const LIBRARY: &str = r"System32\GraphicsCapture.dll";
const MOST_PROGRAMS: usize = 4096;

fn users_of(file: &std::fs::File) -> std::io::Result<Vec<usize>> {
    let mut answer = vec![0usize; MOST_PROGRAMS + 1];
    let mut status = IO_STATUS_BLOCK::default();
    let read = unsafe {
        NtQueryInformationFile(
            file.as_raw_handle() as HANDLE,
            &raw mut status,
            answer.as_mut_ptr().cast(),
            size_of_val(answer.as_slice()) as u32,
            FileProcessIdsUsingFileInformation,
        )
    };
    if read < 0 {
        return Err(std::io::Error::other(format!("status {read:#x}")));
    }
    let count = (answer[0] & 0xFFFF_FFFF).min(MOST_PROGRAMS);
    Ok(answer[1..=count].to_vec())
}

pub(super) fn another_program() -> std::io::Result<bool> {
    use std::os::windows::fs::OpenOptionsExt;

    let root = std::env::var_os("SYSTEMROOT").unwrap_or_else(|| r"C:\Windows".into());
    let library = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .open(PathBuf::from(root).join(LIBRARY));
    let library = match library {
        Ok(library) => library,
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(problem) => return Err(problem),
    };
    let own = std::process::id() as usize;
    Ok(users_of(&library)?.iter().any(|process| *process != own))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_names_a_program_while_it_uses_a_library() {
        let system = PathBuf::from(std::env::var_os("SYSTEMROOT").unwrap()).join("System32");
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("probe.exe");
        std::fs::copy(system.join("cmd.exe"), &program).unwrap();
        let file = std::fs::File::open(&program).unwrap();
        assert!(!another_user(&file));
        let mut running = std::process::Command::new(&program)
            .args(["/d", "/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(users_of(&file).unwrap().contains(&(running.id() as usize)));
        running.kill().unwrap();
        running.wait().unwrap();
        assert!(!another_user(&file));
        assert!(another_program().is_ok());
    }

    fn another_user(file: &std::fs::File) -> bool {
        let own = std::process::id() as usize;
        users_of(file)
            .unwrap()
            .iter()
            .any(|process| *process != own)
    }
}
