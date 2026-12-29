use std::process::Command;
use std::time::{Duration, Instant};

pub(crate) fn group_gone_within(pgid: i32, within: Duration) -> bool {
    gone_within(within, || {
        (unsafe { libc::killpg(pgid, 0) }) != 0 || only_zombies_left(|_, group| group == pgid)
    })
}

pub(crate) fn pid_gone_within(pid: i32, within: Duration) -> bool {
    gone_within(within, || {
        (unsafe { libc::kill(pid, 0) }) != 0 || only_zombies_left(|process, _| process == pid)
    })
}

fn gone_within(within: Duration, gone: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if gone() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn only_zombies_left(belongs: impl Fn(i32, i32) -> bool) -> bool {
    let Ok(listing) = Command::new("ps")
        .args(["-A", "-o", "pid=,pgid=,stat="])
        .output()
    else {
        return false;
    };
    listing.status.success()
        && String::from_utf8_lossy(&listing.stdout).lines().all(|row| {
            let mut fields = row.split_whitespace();
            let pid = fields.next().and_then(|field| field.parse().ok());
            let pgid = fields.next().and_then(|field| field.parse().ok());
            let state = fields.next().unwrap_or_default();
            match (pid, pgid) {
                (Some(pid), Some(pgid)) if belongs(pid, pgid) => state.starts_with('Z'),
                _ => true,
            }
        })
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};
    use std::time::Duration;

    use super::{group_gone_within, pid_gone_within};

    const BRIEFLY: Duration = Duration::from_millis(300);
    const PATIENTLY: Duration = Duration::from_secs(5);

    fn sleeper_in_its_own_group() -> Child {
        Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .expect("sleep starts")
    }

    fn kill_without_reaping(child: &mut Child) {
        child.kill().expect("the kill is sent");
        let pid = child.id() as i32;
        assert!(
            super::gone_within(PATIENTLY, || super::only_zombies_left(|process, _| {
                process == pid
            })),
            "the unreaped child turns into a zombie"
        );
    }

    #[test]
    fn a_live_process_and_its_group_are_not_gone() {
        let mut child = sleeper_in_its_own_group();
        let pid = child.id() as i32;
        assert!(!pid_gone_within(pid, BRIEFLY));
        assert!(!group_gone_within(pid, BRIEFLY));
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn an_unreaped_zombie_and_a_group_of_only_zombies_are_gone() {
        let mut child = sleeper_in_its_own_group();
        let pid = child.id() as i32;
        kill_without_reaping(&mut child);
        assert!(pid_gone_within(pid, BRIEFLY));
        assert!(group_gone_within(pid, BRIEFLY));
        child.wait().unwrap();
    }

    #[test]
    fn a_group_with_one_live_member_beside_a_zombie_is_not_gone() {
        let mut leader = sleeper_in_its_own_group();
        let pgid = leader.id() as i32;
        let mut member = Command::new("sleep")
            .arg("30")
            .process_group(pgid)
            .spawn()
            .expect("sleep joins the group");
        kill_without_reaping(&mut leader);
        assert!(!group_gone_within(pgid, BRIEFLY));
        member.kill().unwrap();
        member.wait().unwrap();
        assert!(group_gone_within(pgid, PATIENTLY));
        leader.wait().unwrap();
    }
}
