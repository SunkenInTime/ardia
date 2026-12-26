pub(crate) fn end_process(code: i32) -> ! {
    unsafe { libc::_exit(code) }
}

pub(crate) fn end_child(pid: u32) -> bool {
    libc::pid_t::try_from(pid).is_ok_and(|pid| unsafe { libc::kill(pid, libc::SIGKILL) } == 0)
}
