use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub const MAX_SEALED_BYTES: u64 = 256 * 1024;
pub const MAX_ACCOUNT_BYTES: usize = 1024;
const MAX_HEX_NAME_BYTES: usize = 96;
const MAX_EARLIER_ACCOUNT_BYTES: usize = 64;

pub trait Sealer: Send + Sync {
    fn seal(&self, plain: &[u8], entropy: &str) -> Result<Vec<u8>, String>;
    fn open(&self, sealed: &[u8], entropy: &str) -> Option<Zeroizing<Vec<u8>>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub folder: &'static str,
    pub stem: &'static str,
    pub purpose: &'static str,
    pub earlier_names: bool,
}

pub const SYNC_KEYS: Layout = Layout {
    folder: "Sync",
    stem: "sync-key-",
    purpose: "ardia-sync-key/v1",
    earlier_names: true,
};

pub const CONNECTED_ACCOUNTS: Layout = Layout {
    folder: "Secrets",
    stem: "account-",
    purpose: "ardia-connected-account/v1",
    earlier_names: false,
};

fn lower_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn shaped_like_hex_name(account: &str) -> bool {
    account
        .as_bytes()
        .split_first()
        .is_some_and(|(first, rest)| {
            matches!(first.to_ascii_lowercase(), b'x' | b'h')
                && !rest.is_empty()
                && rest.iter().all(u8::is_ascii_hexdigit)
        })
}

pub struct SealedFolder {
    dir: PathBuf,
    layout: Layout,
    test_instance: bool,
    sealer: Box<dyn Sealer>,
}

impl SealedFolder {
    pub fn new(
        data_dir: &Path,
        layout: Layout,
        test_instance: bool,
        sealer: Box<dyn Sealer>,
    ) -> SealedFolder {
        SealedFolder {
            dir: data_dir.join(layout.folder),
            layout,
            test_instance,
            sealer,
        }
    }

    pub fn file_name(&self, account: &str) -> Option<String> {
        if account.is_empty() || account.len() > MAX_ACCOUNT_BYTES {
            return None;
        }
        Some(if account.len() <= MAX_HEX_NAME_BYTES {
            format!(
                "{}x{}.dpapi",
                self.layout.stem,
                lower_hex(account.as_bytes())
            )
        } else {
            format!(
                "{}h{}.dpapi",
                self.layout.stem,
                lower_hex(&Sha256::digest(account.as_bytes()))
            )
        })
    }

    pub fn entropy(&self, account: &str) -> String {
        format!(
            "{}{}/{account}",
            self.layout.purpose,
            if self.test_instance {
                "/test-instance"
            } else {
                ""
            }
        )
    }

    fn path(&self, account: &str) -> Result<PathBuf, String> {
        self.file_name(account)
            .map(|name| self.dir.join(name))
            .ok_or_else(|| "That secret's name isn't one Ardia can keep.".to_owned())
    }

    pub fn earlier_file_name(&self, account: &str) -> Option<String> {
        let plain = !account.is_empty()
            && account.len() <= MAX_EARLIER_ACCOUNT_BYTES
            && account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        (self.layout.earlier_names && plain && !shaped_like_hex_name(account))
            .then(|| format!("{}{account}.dpapi", self.layout.stem))
    }

    pub fn load(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let path = self.path(account)?;
        self.read_sealed(&path, account)
    }

    pub fn load_earlier(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        match self.earlier_file_name(account) {
            Some(name) => self.read_sealed(&self.dir.join(name), account),
            None => Ok(None),
        }
    }

    fn read_sealed(
        &self,
        path: &Path,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("The saved secret can't be read: {error}")),
        };
        if !file.metadata().map(|m| m.is_file()).unwrap_or(false) {
            return Err("The saved secret isn't a file.".into());
        }
        let mut sealed = Vec::new();
        file.take(MAX_SEALED_BYTES + 1)
            .read_to_end(&mut sealed)
            .map_err(|error| format!("The saved secret can't be read: {error}"))?;
        if sealed.len() as u64 > MAX_SEALED_BYTES {
            return Err("The saved secret is too large to be one of Ardia's.".into());
        }
        self.sealer
            .open(&sealed, &self.entropy(account))
            .map(Some)
            .ok_or_else(|| "The saved secret can't be opened by this Windows user.".to_owned())
    }

    pub fn save(&self, account: &str, secret: &[u8]) -> Result<(), String> {
        let sealed = self.sealer.seal(secret, &self.entropy(account))?;
        if sealed.len() as u64 > MAX_SEALED_BYTES {
            return Err("The secret is too large to keep.".into());
        }
        let name = self
            .file_name(account)
            .ok_or_else(|| "That secret's name isn't one Ardia can keep.".to_owned())?;
        crate::sync_engine::store::durable::write_atomic(
            &crate::sync_engine::store::durable::RealFs,
            &self.dir,
            &name,
            &sealed,
        )
        .map_err(|error| format!("The secret couldn't be saved: {error}"))?;
        Ok(())
    }

    pub fn delete(&self, account: &str) -> Result<(), String> {
        remove_sealed(&self.path(account)?)
    }

    pub fn delete_earlier(&self, account: &str) -> Result<(), String> {
        match self.earlier_file_name(account) {
            Some(name) => remove_sealed(&self.dir.join(name)),
            None => Ok(()),
        }
    }
}

fn remove_sealed(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("The saved secret couldn't be removed: {error}")),
    }
}

#[cfg(test)]
pub struct MixingSealer;

#[cfg(test)]
impl Sealer for MixingSealer {
    fn seal(&self, plain: &[u8], entropy: &str) -> Result<Vec<u8>, String> {
        let pad = Sha256::digest(entropy.as_bytes());
        let mut out: Vec<u8> = plain
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ pad[i % pad.len()])
            .collect();
        out.extend(
            Sha256::new()
                .chain_update(entropy)
                .chain_update(plain)
                .finalize(),
        );
        Ok(out)
    }

    fn open(&self, sealed: &[u8], entropy: &str) -> Option<Zeroizing<Vec<u8>>> {
        let body = sealed.get(..sealed.len().checked_sub(32)?)?;
        let pad = Sha256::digest(entropy.as_bytes());
        let plain = Zeroizing::new(
            body.iter()
                .enumerate()
                .map(|(i, b)| b ^ pad[i % pad.len()])
                .collect::<Vec<u8>>(),
        );
        (self.seal(&plain, entropy).ok()?.as_slice() == sealed).then_some(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(dir: &Path, test_instance: bool) -> SealedFolder {
        SealedFolder::new(
            dir,
            CONNECTED_ACCOUNTS,
            test_instance,
            Box::new(MixingSealer),
        )
    }

    #[test]
    fn names_and_entropy_match_the_windows_web_ui_layout() {
        let dir = tempfile::tempdir().unwrap();
        let real = folder(dir.path(), false);
        assert_eq!(real.file_name("Ab").as_deref(), Some("account-x4162.dpapi"));
        assert_eq!(real.entropy("Ab"), "ardia-connected-account/v1/Ab");
        let scratch = folder(dir.path(), true);
        assert_eq!(
            scratch.entropy("Ab"),
            "ardia-connected-account/v1/test-instance/Ab"
        );
        let sync = SealedFolder::new(dir.path(), SYNC_KEYS, false, Box::new(MixingSealer));
        assert_eq!(
            sync.file_name("D1").as_deref(),
            Some("sync-key-x4431.dpapi")
        );
        assert_eq!(sync.entropy("D1"), "ardia-sync-key/v1/D1");
        let long = "p".repeat(200);
        let name = real.file_name(&long).unwrap();
        assert!(name.starts_with("account-h") && name.len() < 100);
        assert_eq!(real.file_name(""), None);
        assert_eq!(real.file_name(&"x".repeat(MAX_ACCOUNT_BYTES + 1)), None);
    }

    #[test]
    fn earlier_windows_key_names_are_plain_and_never_a_new_file_name() {
        let dir = tempfile::tempdir().unwrap();
        let sync = SealedFolder::new(dir.path(), SYNC_KEYS, false, Box::new(MixingSealer));
        let name = |account: &str| sync.earlier_file_name(account);
        assert_eq!(name("D1").as_deref(), Some("sync-key-D1.dpapi"));
        assert_eq!(name("a_b-9").as_deref(), Some("sync-key-a_b-9.dpapi"));
        assert_eq!(
            name("xylophone").as_deref(),
            Some("sync-key-xylophone.dpapi")
        );
        assert_eq!(name(&"p".repeat(64)).map(|n| n.len()), Some(9 + 64 + 6));
        assert_eq!(name(&"p".repeat(65)), None);
        assert_eq!(name(""), None);
        assert_eq!(name("../D1"), None);
        assert_eq!(name("D1.dpapi"), None);
        assert_eq!(name("x4431"), None);
        assert_eq!(name("X4431"), None);
        assert_eq!(name(&format!("h{}", "ab".repeat(16))), None);
        let accounts = SealedFolder::new(
            dir.path(),
            CONNECTED_ACCOUNTS,
            false,
            Box::new(MixingSealer),
        );
        assert_eq!(accounts.earlier_file_name("D1"), None);
        assert!(accounts.load_earlier("D1").unwrap().is_none());
        accounts.delete_earlier("D1").unwrap();
    }

    #[test]
    fn a_sealed_secret_round_trips_and_leaves_no_staging_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = folder(dir.path(), false);
        assert_eq!(store.load("github").unwrap(), None);
        store.save("github", b"one").unwrap();
        store.save("github", b"two").unwrap();
        assert_eq!(store.load("github").unwrap().unwrap().as_slice(), b"two");
        let names: Vec<String> = std::fs::read_dir(dir.path().join("Secrets"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["account-x676974687562.dpapi"]);
        let on_disk = std::fs::read(dir.path().join("Secrets").join(&names[0])).unwrap();
        assert!(!on_disk.windows(3).any(|w| w == b"two"));
        store.delete("github").unwrap();
        store.delete("github").unwrap();
        assert_eq!(store.load("github").unwrap(), None);
    }

    #[test]
    fn a_secret_from_another_instance_or_oversized_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        folder(dir.path(), false).save("a", b"real").unwrap();
        assert!(folder(dir.path(), true).load("a").is_err());
        let path = dir.path().join("Secrets").join("account-x62.dpapi");
        std::fs::write(&path, vec![0u8; MAX_SEALED_BYTES as usize + 1]).unwrap();
        assert!(folder(dir.path(), false).load("b").is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(folder(dir.path(), false).load("b").is_err());
        let huge = vec![b'x'; MAX_SEALED_BYTES as usize];
        assert!(folder(dir.path(), false).save("c", &huge).is_err());
        assert!(folder(dir.path(), false).load("c").unwrap().is_none());
    }
}
