use std::io;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command, Stdio};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};

use super::EngineChannel;

#[path = "windows/handles.rs"]
pub mod handles;
#[path = "windows/pipes.rs"]
mod pipes;

const PIPE_ENV: &str = "ARDIA_ENGINE_PIPE";

pub(super) struct Tree {
    job: Job,
    gates: pipes::Gates,
}

pub(super) fn spawn(mut command: Command) -> io::Result<(Child, Tree, EngineChannel)> {
    let pipes = pipes::ShellPipes::create()?;
    command
        .env(PIPE_ENV, pipes.name.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::inherit());
    let job = Job::new()?;
    let mut child = command.spawn()?;
    if let Err(error) = job.assign(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let (channel, gates) = pipes.for_engine(child.id());
    Ok((child, Tree { job, gates }, channel))
}

pub fn engine_side_channel() -> io::Result<EngineChannel> {
    let name = std::env::var(PIPE_ENV)
        .map_err(|_| io::Error::other(format!("{PIPE_ENV} must name the shell's pipe")))?;
    pipes::PipeName::given(name).engine_end()
}

impl Tree {
    pub(super) fn signal(&self, child: &mut Child, _reaped: bool) -> io::Result<()> {
        let ended = if self.job.terminate() {
            Ok(())
        } else {
            child.kill()
        };
        self.gates.release_threads_waiting_for_the_engine();
        ended
    }

    pub(super) fn is_empty(&self, _leader: &Child) -> io::Result<bool> {
        Ok(self.job.running()? == 0)
    }
}

struct Job {
    handle: HANDLE,
}

unsafe impl Send for Job {}

impl Job {
    fn new() -> io::Result<Self> {
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Job { handle };
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(io::Error::other)?;
        let ok = unsafe {
            SetInformationJobObject(
                job.handle,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn assign(&self, child: &Child) -> io::Result<()> {
        let ok = unsafe { AssignProcessToJobObject(self.handle, child.as_raw_handle() as HANDLE) };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn terminate(&self) -> bool {
        unsafe { TerminateJobObject(self.handle, 1) != 0 }
    }

    fn running(&self) -> io::Result<u32> {
        let mut counts = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let size = u32::try_from(std::mem::size_of_val(&counts)).map_err(io::Error::other)?;
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle,
                JobObjectBasicAccountingInformation,
                (&raw mut counts).cast(),
                size,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(counts.ActiveProcesses)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}
