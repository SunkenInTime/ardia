use fs::durable::{self, Options, TEMP_PREFIX};
use state::{DataDir, PersistError};
use std::fs::{read, write};
use std::io::ErrorKind;
use std::time::Duration;

const OLD: &[u8] = b"{1}";
const NEW: &[u8] = b"{2}";

fn leftovers() -> impl Iterator<Item = Option<&'static [u8]>> {
    let interrupted = b"{3}";
    std::iter::once(None).chain((0..=interrupted.len()).map(move |n| Some(&interrupted[..n])))
}

fn durable_saves(pid: u32) {
    let mut seq = 0;
    let options = Options::keeping_backup(|bytes| bytes == OLD);
    for new in leftovers() {
        for backup in leftovers() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("settings.json");
            write(&target, OLD).unwrap();
            let mut kept = Vec::new();
            for (role, bytes) in [("new", new), ("bak", backup)] {
                let path = dir.path().join(format!("{TEMP_PREFIX}{pid}-{seq}-{role}"));
                seq += 1;
                if let Some(bytes) = bytes {
                    write(&path, bytes).unwrap();
                    kept.push((path, bytes));
                }
            }
            durable::replace_durably(&target, NEW, options).unwrap();
            assert_eq!(read(&target).unwrap(), NEW);
            assert_eq!(read(durable::backup_path(&target).unwrap()).unwrap(), OLD);
            seq += kept.len();
            for (path, bytes) in kept {
                assert_eq!(read(path).unwrap(), bytes);
            }
        }
    }

    for role in ["new", "bak"] {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.json");
        write(&target, OLD).unwrap();
        let first = seq + usize::from(role == "bak");
        let mut occupied = vec![format!("{TEMP_PREFIX}{pid}-{first}-{role}")];
        seq += 2;
        for _ in 0..16 {
            occupied.push(format!("{TEMP_PREFIX}{pid}-{seq}-retry"));
            seq += 1;
        }
        for name in &occupied {
            write(dir.path().join(name), b"busy").unwrap();
        }
        let error = durable::replace_durably(&target, NEW, options).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(read(target).unwrap(), OLD);
        assert_eq!(dir.path().read_dir().unwrap().count(), occupied.len() + 1);
        for name in occupied {
            assert_eq!(read(dir.path().join(name)).unwrap(), b"busy");
        }
    }
}

fn session_saves(pid: u32) {
    let mut seq = 0;
    for staged in leftovers() {
        for closed in [false, true] {
            for occupied in [false, true] {
                for role in ["", ".new", ".aside"] {
                    let dir = tempfile::tempdir().unwrap();
                    let data = DataDir::new(dir.path());
                    let name = "session.json";
                    let target = dir.path().join(name);
                    if occupied {
                        write(&target, OLD).unwrap();
                    }
                    let temp = dir.path().join(format!(".{name}{role}.{pid}.{seq}.tmp"));
                    if let Some(bytes) = staged {
                        write(&temp, bytes).unwrap();
                    }
                    if closed {
                        assert!(data.fence().close(Duration::ZERO));
                    }
                    let result = match role {
                        "" => data.write_atomic(name, NEW).map(|()| true),
                        ".new" => data.create_new(name, NEW),
                        _ => data.keep_aside(name, 42).map(|aside| {
                            assert_eq!(aside.is_some(), occupied);
                            if let Some(copy) = aside {
                                assert_eq!(read(dir.path().join(copy)).unwrap(), OLD);
                            }
                            false
                        }),
                    };
                    let stages = role != ".aside" || occupied;
                    seq += usize::from(stages);
                    let replaces = !closed && (role.is_empty() || role == ".new" && !occupied);
                    if closed && stages {
                        assert!(matches!(result, Err(PersistError::Fenced)), "{result:?}");
                    } else {
                        assert_eq!(result.unwrap(), replaces);
                    }
                    let expected = if replaces {
                        Some(NEW)
                    } else {
                        occupied.then_some(OLD)
                    };
                    assert_eq!(read(target).ok().as_deref(), expected);
                    assert_eq!(read(temp).ok().as_deref(), staged);
                    assert!(data.list(TEMP_PREFIX).is_empty());
                }
            }
        }
    }
}

#[test]
fn a_restart_with_the_same_process_id_never_owns_an_earlier_writers_temps() {
    let pid = std::process::id();
    durable_saves(pid);
    session_saves(pid);
}
