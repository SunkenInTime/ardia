use super::{cmd, file_matches};
use crate::platform::plugin_fs::{stage_rewrite, transaction};
use crate::plugins::beneath::Folder;
use crate::plugins::os_fs::unique_tag;
use sha2::{Digest, Sha256};
use std::io;
use std::path::Path;

const LIMIT: usize = 1024 * 1024;
const IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/launcher.exe"));

fn matches(folder: &Folder, file: &str, name: &str) -> bool {
    let Ok(Some(bytes)) = folder.read_bounded(file, LIMIT) else {
        return false;
    };
    let receipt = format!(".{name}.launcher");
    folder
        .read_bounded(&receipt, 32)
        .is_ok_and(|saved| saved.as_deref() == Some(&Sha256::digest(bytes)[..]))
}

pub fn owned(bin: &Path, name: &str) -> bool {
    Folder::open(bin).is_ok_and(|folder| matches(&folder, &format!("{name}.exe"), name))
}

fn remove(bin: &Path, name: &str) -> bool {
    let Ok(folder) = Folder::open(bin) else {
        return false;
    };
    let file = format!("{name}.exe");
    if matches!(folder.metadata_at(&file), Ok(None)) {
        let receipt = format!(".{name}.launcher");
        if matches!(folder.read_bounded(&receipt, 32), Ok(Some(saved)) if saved.len() == 32) {
            return folder.delete_regular(&receipt).is_ok();
        }
        return true;
    }
    if !matches(&folder, &file, name) {
        return true;
    }
    let claimed = format!(".{name}.{}.old", unique_tag());
    if folder.move_entry(&file, &folder, &claimed, false).is_err() {
        return false;
    }
    if !matches(&folder, &claimed, name) {
        let _ = folder.move_entry(&claimed, &folder, &file, false);
        return false;
    }
    folder.remove(&claimed);
    folder.remove(&format!(".{name}.launcher"));
    true
}

pub fn sync_companion(bin: &Path, name: &str, target: Option<&[u8]>) -> bool {
    if !target.is_some_and(cmd::native) {
        return remove(bin, name);
    }
    Folder::open(bin)
        .and_then(|folder| publish(&folder, name))
        .unwrap_or(false)
}

fn publish(folder: &Folder, name: &str) -> io::Result<bool> {
    let file = format!("{name}.exe");
    let receipt = format!(".{name}.launcher");
    let digest = Sha256::digest(IMAGE);
    let recorded = folder.read_bounded(&receipt, 32)?;
    let installed = folder.read_bounded(&file, LIMIT)?;
    if let Some(bytes) = &installed {
        if recorded.as_deref() != Some(&Sha256::digest(bytes)[..]) {
            return Ok(false);
        }
        if bytes == IMAGE {
            return Ok(true);
        }
    }
    match recorded {
        None => folder.write_atomic(&receipt, &digest, false)?,
        Some(saved) if saved.len() != digest.len() => return Ok(false),
        Some(saved) if saved[..] != digest[..] => {
            let updated = transaction(|tx| {
                if !stage_rewrite(tx, folder, &receipt, &digest, |f| file_matches(f, &saved))? {
                    return Ok(false);
                }
                match &installed {
                    Some(bytes) => {
                        stage_rewrite(tx, folder, &file, IMAGE, |f| file_matches(f, bytes))
                    }
                    None => Ok(true),
                }
            })?;
            if !updated || installed.is_some() {
                return Ok(updated);
            }
        }
        Some(_) => {}
    }
    folder.write_atomic(&file, IMAGE, false)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_launcher_needs_no_visual_cpp_runtime_dll() {
        let lower = IMAGE.to_ascii_lowercase();
        assert!(!lower.windows(10).any(|part| part == b"vcruntime1"));
    }

    #[test]
    fn relinking_updates_an_owned_image_or_repairs_its_missing_copy() {
        for present in [true, false] {
            let scratch = crate::test_folders::tempdir().unwrap();
            let bin = std::fs::canonicalize(scratch.path()).unwrap();
            let exe = bin.join("kit.exe");
            let receipt = bin.join(".kit.launcher");
            let previous = b"earlier image";
            std::fs::write(&receipt, Sha256::digest(previous)).unwrap();
            if present {
                std::fs::write(&exe, previous).unwrap();
            }
            assert!(sync_companion(&bin, "kit", Some(b"kit.exe")));
            assert!(owned(&bin, "kit"));
            assert_eq!(std::fs::read(&exe).unwrap(), IMAGE);
            std::fs::remove_file(&exe).unwrap();
            assert!(sync_companion(&bin, "kit", None));
            assert!(!receipt.exists());
        }
    }

    #[test]
    fn failed_upgrade_keeps_the_old_receipt_and_executable() {
        let scratch = crate::test_folders::tempdir().unwrap();
        let bin = std::fs::canonicalize(scratch.path()).unwrap();
        let exe = bin.join("kit.exe");
        let old = b"previous";
        std::fs::write(&exe, old).unwrap();
        std::fs::write(bin.join(".kit.launcher"), Sha256::digest(old)).unwrap();
        std::fs::hard_link(&exe, bin.join("other.exe")).unwrap();
        assert!(!sync_companion(&bin, "kit", Some(b"kit.exe")));
        assert_eq!(std::fs::read(exe).unwrap(), old);
        assert!(owned(&bin, "kit"));
    }

    #[test]
    fn replacing_the_program_beside_the_batch_file_revokes_ownership() {
        let scratch = crate::test_folders::tempdir().unwrap();
        let bin = std::fs::canonicalize(scratch.path()).unwrap();
        let exe = bin.join("kit.exe");
        let publish = || sync_companion(&bin, "kit", Some(b"bin/kit.exe"));
        assert!(publish());
        assert!(owned(&bin, "kit"));
        std::fs::write(&exe, b"another installer").unwrap();
        assert!(!owned(&bin, "kit"));
        assert!(!publish());
        assert!(sync_companion(&bin, "kit", None));
        assert_eq!(std::fs::read(&exe).unwrap(), b"another installer");
    }
}
