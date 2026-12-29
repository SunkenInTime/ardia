use std::io;
use std::path::{Path, PathBuf};

const RUNNER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/program-runner.exe"));
const MARK: &[u8] = b"ARDIA-PROGRAM-RUNNER-v";
const LARGEST: u64 = 2 * 1024 * 1024;

fn read(path: &Path) -> Option<Vec<u8>> {
    crate::opened_file::read_regular(path, LARGEST, crate::opened_file::Links::Refuse)
}

pub fn is_runner(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe") || extension == "old")
        && read(path).is_some_and(|bytes| bytes.windows(MARK.len()).any(|at| at == MARK))
}

fn put_aside(path: &Path) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let aside = path.with_file_name(format!(
        ".{name}.{}.old",
        crate::plugins::os_fs::unique_tag()
    ));
    std::fs::rename(path, &aside)?;
    let _ = std::fs::remove_file(&aside);
    Ok(())
}

fn put_in_place(path: &Path) -> io::Result<()> {
    if read(path).is_some_and(|bytes| bytes == RUNNER) {
        return Ok(());
    }
    if path.exists() {
        put_aside(path)?;
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|s| s.to_str()))
    else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    crate::plugins::beneath::Folder::open(folder)?.write_atomic(name, RUNNER, false)
}

pub fn settle(bin: &Path, wanted: &[String]) {
    let runners: Vec<PathBuf> = std::fs::read_dir(bin)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| is_runner(path))
                .collect()
        })
        .unwrap_or_default();
    let keeps = |path: &Path| {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
            && path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| wanted.iter().any(|name| name == stem))
    };
    for path in runners.iter().filter(|path| !keeps(path)) {
        let left = path.extension().is_some_and(|extension| extension == "old");
        if std::fs::remove_file(path).is_err() && !left {
            let _ = put_aside(path);
        }
    }
    for name in wanted {
        let path = bin.join(format!("{name}.exe"));
        if path.exists() && !is_runner(&path) {
            continue;
        }
        if let Err(problem) = put_in_place(&path) {
            log::warn!(
                "{} can't be put in place, so some shells may not find it: {problem}",
                path.display()
            );
        }
    }
}

#[cfg(test)]
#[path = "../../../../windows/program_runner.rs"]
#[allow(dead_code)]
mod program;

#[cfg(test)]
mod tests {
    use std::process::{Command, Output, Stdio};

    use super::*;

    fn run(program: &Path, args: &[&str]) -> Output {
        crate::spawn::spawn(
            Command::new(program)
                .args(args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        )
        .unwrap()
        .wait_with_output()
        .unwrap()
    }

    fn installed(dir: &Path) -> PathBuf {
        let bin = dir.join("bin");
        let version = dir.join("Programs").join("kit").join("1.0.0-a");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&version).unwrap();
        let system = std::env::var("SYSTEMROOT").unwrap();
        std::fs::copy(
            Path::new(&system).join("System32").join("cmd.exe"),
            version.join("kit.exe"),
        )
        .unwrap();
        std::fs::write(dir.join("Programs").join("kit").join("current"), "1.0.0-a").unwrap();
        let text = super::super::cmd::text("kit", "current", "kit.exe", "..\\Programs\\").unwrap();
        std::fs::write(bin.join("kit.cmd"), text).unwrap();
        bin
    }

    #[test]
    fn a_program_gets_its_arguments_untouched_and_its_exit_code_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let bin = installed(dir.path());
        settle(&bin, &["kit".to_owned()]);
        let said = run(
            &bin.join("kit.exe"),
            &["/d", "/c", "echo", "p=^>p.title()", "%ARDIA_LAUNCHER%"],
        );
        assert_eq!(
            String::from_utf8_lossy(&said.stdout).trim(),
            "p=>p.title() kit/current/kit.exe",
            "{said:?}"
        );
        let left = run(&bin.join("kit.exe"), &["/d", "/c", "exit", "7"]);
        assert_eq!(left.status.code(), Some(7));

        std::fs::write(
            dir.path().join("Programs").join("kit").join("current"),
            "..",
        )
        .unwrap();
        let refused = run(&bin.join("kit.exe"), &[]);
        assert_eq!(refused.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&refused.stderr).contains("isn't installed any more"));
    }

    #[test]
    fn runners_come_and_go_with_their_launchers_and_other_programs_stay() {
        let dir = tempfile::tempdir().unwrap();
        let bin = installed(dir.path());
        let runner = bin.join("kit.exe");
        std::fs::write(bin.join("theirs.exe"), b"MZ someone else's").unwrap();
        settle(&bin, &["kit".to_owned(), "theirs".to_owned()]);
        assert!(is_runner(&runner));
        assert_eq!(
            std::fs::read(bin.join("theirs.exe")).unwrap(),
            b"MZ someone else's"
        );

        let mut older = RUNNER.to_vec();
        older.extend_from_slice(b"older");
        std::fs::write(&runner, &older).unwrap();
        let mut busy = crate::spawn::spawn(Command::new(&runner).args([
            "/d",
            "/c",
            "ping -n 30 127.0.0.1 >nul",
        ]))
        .unwrap();
        settle(&bin, &["kit".to_owned()]);
        assert_eq!(std::fs::read(&runner).unwrap(), RUNNER);
        busy.kill().unwrap();
        busy.wait().unwrap();

        settle(&bin, &[]);
        let mut left: Vec<String> = std::fs::read_dir(&bin)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["kit.cmd", "theirs.exe"]);
    }

    #[test]
    fn a_command_line_loses_only_the_name_it_was_started_by() {
        let tail = |line: &str| {
            let wide: Vec<u16> = line.encode_utf16().collect();
            String::from_utf16(program::after_program_name(&wide)).unwrap()
        };
        assert_eq!(
            tail(r#""C:\a b\ardia.exe" tabs "x y"  z "#),
            r#"tabs "x y"  z "#
        );
        assert_eq!(tail("ardia\ttabs"), "tabs");
        assert_eq!(tail(r#"C:\"a b"\ardia -e "p=>q""#), r#"-e "p=>q""#);
        assert_eq!(tail("ardia"), "");
        for (version, fine) in [
            ("1.0-a", true),
            ("..", false),
            ("", false),
            ("1\\..", false),
        ] {
            assert_eq!(program::is_version(version), fine, "{version}");
        }
    }
}
