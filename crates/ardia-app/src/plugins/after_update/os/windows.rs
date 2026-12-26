use std::io::{Error, ErrorKind, Result};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation as win;
use windows_sys::Win32::System::Diagnostics::ToolHelp as toolhelp;
use windows_sys::Win32::System::JobObjects as job;
use windows_sys::Win32::System::Threading as threading;

pub const STOP_IS_GRACEFUL: bool = false;

pub fn prepare(command: &mut Command) {
    command.creation_flags(threading::CREATE_SUSPENDED | threading::CREATE_NO_WINDOW);
}

pub fn prepare_with_low_priority(command: &mut Command) {
    command.creation_flags(
        threading::CREATE_SUSPENDED
            | threading::CREATE_NO_WINDOW
            | threading::BELOW_NORMAL_PRIORITY_CLASS,
    );
}

pub struct Group {
    id: u32,
    job: OwnedHandle,
    leader: OwnedHandle,
}

impl Group {
    pub fn adopt(mut child: Child) -> Result<(Child, Group)> {
        match Group::contain(&child) {
            Ok(group) => Ok((child, group)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    fn contain(child: &Child) -> Result<Group> {
        let raw = unsafe { job::CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(Error::last_os_error());
        }
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        kill_on_close(&job)?;
        if unsafe { job::AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0
        {
            return Err(Error::last_os_error());
        }
        let leader = child.as_handle().try_clone_to_owned()?;
        Ok(Group {
            id: child.id(),
            job,
            leader,
        })
    }

    pub fn start(&self) -> Result<()> {
        resume_threads(self.id)
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn stop(&self, _hard: bool) {
        unsafe {
            job::TerminateJobObject(self.job.as_raw_handle(), 1);
        }
    }

    pub fn leader_exited(&self) -> bool {
        let waited = unsafe { threading::WaitForSingleObject(self.leader.as_raw_handle(), 0) };
        waited != win::WAIT_TIMEOUT
    }

    pub fn members_left(&self) -> usize {
        let mut info: job::JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let queried = unsafe {
            job::QueryInformationJobObject(
                self.job.as_raw_handle(),
                job::JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                std::mem::size_of_val(&info) as u32,
                null_mut(),
            )
        };
        if queried == 0 {
            return 0;
        }
        info.ActiveProcesses as usize
    }
}

fn kill_on_close(job: &OwnedHandle) -> Result<()> {
    let mut limits: job::JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = job::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let set = unsafe {
        job::SetInformationJobObject(
            job.as_raw_handle(),
            job::JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    };
    if set == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
pub fn kills_on_close(group: &Group) -> bool {
    let mut limits: job::JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    let queried = unsafe {
        job::QueryInformationJobObject(
            group.job.as_raw_handle(),
            job::JobObjectExtendedLimitInformation,
            (&raw mut limits).cast(),
            std::mem::size_of_val(&limits) as u32,
            null_mut(),
        )
    };
    queried != 0
        && limits.BasicLimitInformation.LimitFlags & job::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE != 0
}

fn resume_threads(pid: u32) -> Result<()> {
    let raw = unsafe { toolhelp::CreateToolhelp32Snapshot(toolhelp::TH32CS_SNAPTHREAD, 0) };
    if raw == win::INVALID_HANDLE_VALUE {
        return Err(Error::last_os_error());
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry: toolhelp::THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<toolhelp::THREADENTRY32>() as u32;
    let mut resumed = 0;
    let mut more = unsafe { toolhelp::Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            let thread = unsafe {
                threading::OpenThread(threading::THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID)
            };
            if !thread.is_null() {
                let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
                if unsafe { threading::ResumeThread(thread.as_raw_handle()) } != u32::MAX {
                    resumed += 1;
                }
            }
        }
        more = unsafe { toolhelp::Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    if resumed == 0 {
        return Err(Error::new(
            ErrorKind::NotFound,
            "the started step had no thread to resume",
        ));
    }
    Ok(())
}
