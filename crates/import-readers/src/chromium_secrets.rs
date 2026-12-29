use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::sqlite::Snapshot;
use super::{Credential, webkit_to_unix_ms};

#[cfg_attr(unix, path = "chromium_secrets/unix.rs")]
#[cfg_attr(windows, path = "chromium_secrets/windows.rs")]
mod platform;

use platform::dpapi_open;
#[cfg(windows)]
pub use platform::unlock;

const PREFIX: &[u8] = b"v10";
const KEYRING_PREFIX: &[u8] = b"v11";
const APP_BOUND_PREFIX: &[u8] = b"v20";
const PORTAL_PREFIX: &[u8] = b"v12";
const SALT: &[u8] = b"saltysalt";
const ROUNDS: u32 = 1003;
const IV: [u8; 16] = [0x20; 16];
const GCM_NONCE_BYTES: usize = 12;
const GCM_TAG_BYTES: usize = 16;
const DPAPI_HEADER: [u8; 8] = [0x01, 0x00, 0x00, 0x00, 0xd0, 0x8c, 0x9d, 0xdf];
const DPAPI_KEY_PREFIX: &[u8] = b"DPAPI";
pub const MAX_LOCAL_STATE_BYTES: u64 = 16 * 1024 * 1024;

pub const LINUX_BASIC_KEY: [u8; 16] = [
    0xfd, 0x62, 0x1f, 0xe5, 0xa2, 0xb4, 0x02, 0x53, 0x9d, 0xfa, 0x14, 0x7c, 0xa9, 0x27, 0x27, 0x78,
];
pub const LINUX_EMPTY_KEY: [u8; 16] = [
    0xd0, 0xd0, 0xec, 0x9c, 0x7d, 0x77, 0xd4, 0x3a, 0xc5, 0x41, 0x87, 0xfa, 0x48, 0x18, 0xd1, 0x7f,
];

pub enum Key {
    Keychain(Zeroizing<[u8; 16]>),
    Keyring(Option<Zeroizing<[u8; 16]>>),
    LocalState(Option<Zeroizing<[u8; 32]>>),
}

impl Key {
    pub fn root_bytes(&self) -> &[u8] {
        match self {
            Key::Keychain(key) => &key[..],
            Key::Keyring(Some(key)) => &key[..],
            Key::Keyring(None) => &[],
            Key::LocalState(Some(key)) => &key[..],
            Key::LocalState(None) => &[],
        }
    }
}

pub const CANCELLED: &str = "The import was cancelled";

fn pbkdf2_key(secret: &[u8], rounds: u32) -> Zeroizing<[u8; 16]> {
    let mut key = Zeroizing::new([0u8; 16]);
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(secret, SALT, rounds, key.as_mut());
    key
}

pub fn derive_key(secret: &[u8]) -> Key {
    Key::Keychain(pbkdf2_key(secret, ROUNDS))
}

pub fn keyring_key(secret: Option<&[u8]>) -> Key {
    Key::Keyring(secret.map(|secret| pbkdf2_key(secret, 1)))
}

pub fn local_state_key(raw: &[u8]) -> Option<Key> {
    let mut key = Zeroizing::new([0u8; 32]);
    (raw.len() == key.len()).then(|| {
        key.copy_from_slice(raw);
        Key::LocalState(Some(key))
    })
}

pub const MAX_SECRET_FIELD_BYTES: usize = 1024 * 1024;

pub fn is_encrypted(value: &[u8]) -> bool {
    value.len() > PREFIX.len() && value.starts_with(PREFIX)
}

fn is_dpapi_blob(value: &[u8]) -> bool {
    value.len() > DPAPI_HEADER.len() && value.starts_with(&DPAPI_HEADER)
}

fn tags(key: &Key) -> &'static [&'static [u8]] {
    match key {
        Key::Keychain(_) => &[],
        Key::Keyring(_) => &[PREFIX, KEYRING_PREFIX, PORTAL_PREFIX],
        Key::LocalState(_) => &[PREFIX, APP_BOUND_PREFIX],
    }
}

fn sealed_for(value: &[u8], key: &Key) -> bool {
    match key {
        Key::Keychain(_) => is_encrypted(value),
        Key::LocalState(_) if is_dpapi_blob(value) => true,
        _ => tags(key).iter().any(|tag| value.starts_with(tag)),
    }
}

fn cbc_open(body: &[u8], key: &[u8; 16]) -> Option<Zeroizing<Vec<u8>>> {
    if body.is_empty() || !body.len().is_multiple_of(16) {
        return None;
    }
    let mut buffer = Zeroizing::new(body.to_vec());
    let decryptor = cbc::Decryptor::<aes::Aes128>::new(key.into(), (&IV).into());
    let length = decryptor
        .decrypt_padded_mut::<Pkcs7>(buffer.as_mut_slice())
        .ok()?
        .len();
    buffer.truncate(length);
    Some(buffer)
}

fn gcm_open(body: &[u8], key: &[u8; 32]) -> Option<Zeroizing<Vec<u8>>> {
    use aes_gcm::aead::{Aead, KeyInit};
    if body.len() < GCM_NONCE_BYTES + GCM_TAG_BYTES {
        return None;
    }
    let (nonce, sealed) = body.split_at(GCM_NONCE_BYTES);
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    cipher
        .decrypt(aes_gcm::Nonce::from_slice(nonce), sealed)
        .ok()
        .map(Zeroizing::new)
}

fn opened_by_each_key<'a>(
    value: &'a [u8],
    key: &'a Key,
) -> Box<dyn Iterator<Item = Zeroizing<Vec<u8>>> + 'a> {
    if !sealed_for(value, key) || value.len() > MAX_SECRET_FIELD_BYTES {
        return Box::new(std::iter::empty());
    }
    if matches!(key, Key::LocalState(_)) && is_dpapi_blob(value) {
        return Box::new(dpapi_open(value).into_iter());
    }
    let (prefix, body) = value.split_at(PREFIX.len().min(value.len()));
    let candidates: Vec<&'a [u8; 16]> = match key {
        Key::Keychain(key) if prefix == PREFIX => vec![key],
        Key::Keyring(_) if prefix == PREFIX => vec![&LINUX_BASIC_KEY, &LINUX_EMPTY_KEY],
        Key::Keyring(Some(keyring)) if prefix == KEYRING_PREFIX => vec![keyring, &LINUX_EMPTY_KEY],
        Key::Keyring(None) if prefix == KEYRING_PREFIX => vec![&LINUX_EMPTY_KEY],
        Key::LocalState(Some(key)) if prefix == PREFIX => {
            return Box::new(gcm_open(body, key).into_iter());
        }
        _ => Vec::new(),
    };
    Box::new(
        candidates
            .into_iter()
            .filter_map(move |candidate| cbc_open(body, candidate)),
    )
}

pub fn decrypt_bytes(value: &[u8], key: &Key) -> Option<Zeroizing<Vec<u8>>> {
    opened_by_each_key(value, key).next()
}

pub fn decrypt(value: &[u8], key: &Key) -> Option<Zeroizing<String>> {
    if !sealed_for(value, key) {
        return String::from_utf8(value.to_vec()).ok().map(Zeroizing::new);
    }
    decrypt_secret(value, key, None)
}

fn checked_text(plain: &[u8], host_key: Option<&str>) -> Option<Zeroizing<String>> {
    let start = match host_key {
        Some(host) => {
            let hash = Sha256::digest(host.as_bytes());
            if plain.len() < hash.len() || plain[..hash.len()] != hash[..] {
                return None;
            }
            hash.len()
        }
        None => 0,
    };
    std::str::from_utf8(&plain[start..])
        .ok()
        .map(|s| Zeroizing::new(s.to_owned()))
}

pub fn decrypt_secret(
    value: &[u8],
    key: &Key,
    host_key: Option<&str>,
) -> Option<Zeroizing<String>> {
    opened_by_each_key(value, key).find_map(|plain| checked_text(&plain, host_key))
}

pub fn local_state_file(profile: &Path) -> Option<std::path::PathBuf> {
    [Some(profile), profile.parent()]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("Local State"))
        .find(|file| file.is_file())
}

pub fn encrypted_key_in(local_state: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    use base64::Engine as _;
    let state: serde_json::Value = serde_json::from_slice(local_state)
        .map_err(|_| "The browser's Local State can't be read".to_owned())?;
    let encoded = state
        .get("os_crypt")
        .and_then(|crypt| crypt.get("encrypted_key"))
        .and_then(serde_json::Value::as_str)
        .ok_or("The browser has no encryption key in its Local State")?;
    let decoded = Zeroizing::new(
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| "The browser's encryption key isn't readable".to_owned())?,
    );
    decoded
        .strip_prefix(DPAPI_KEY_PREFIX)
        .map(|sealed| Zeroizing::new(sealed.to_vec()))
        .ok_or_else(|| "The browser's encryption key isn't sealed for this Windows user".to_owned())
}

#[derive(Debug)]
pub struct Outcome<T> {
    pub items: Vec<T>,
    pub undecryptable: usize,
}

impl<T> Default for Outcome<T> {
    fn default() -> Self {
        Outcome {
            items: Vec::new(),
            undecryptable: 0,
        }
    }
}

fn logins_in(
    database: &Path,
    key: &Key,
    cancel: &AtomicBool,
) -> Result<Outcome<Credential>, String> {
    let db = Snapshot::copying(database)?;
    if !db.table_exists("logins") {
        return Err("Login Data has no logins table".into());
    }
    let mut out = Outcome::default();
    let mut stopped = false;
    db.query("SELECT * FROM logins", |row| {
        if cancel.load(Ordering::Acquire) {
            stopped = true;
            return false;
        }
        if row.int("blacklisted_by_user").unwrap_or(0) != 0 {
            return true;
        }
        if row
            .byte_len("password_value")
            .is_some_and(|length| length > MAX_SECRET_FIELD_BYTES)
        {
            out.undecryptable += 1;
            return true;
        }
        let Some(blob) = row.blob("password_value").filter(|b| !b.is_empty()) else {
            return true;
        };
        let Some(password) = decrypt(&blob, key) else {
            out.undecryptable += 1;
            return true;
        };
        if password.is_empty() {
            return true;
        }
        let origin = row.text("origin_url").unwrap_or_default();
        let realm = row.text("signon_realm");
        out.items.push(Credential {
            url: if origin.is_empty() {
                realm.clone().unwrap_or_default()
            } else {
                origin
            },
            username: row.text("username_value").unwrap_or_default(),
            password,
            realm,
        });
        true
    })?;
    if stopped {
        return Err(CANCELLED.into());
    }
    Ok(out)
}

pub fn logins(
    profile: &Path,
    key: &Key,
    cancel: &AtomicBool,
) -> Result<Outcome<Credential>, String> {
    let files: Vec<_> = ["Login Data", "Login Data For Account"]
        .iter()
        .map(|name| profile.join(name))
        .filter(|file| file.is_file())
        .collect();
    if files.is_empty() {
        return Err("No saved passwords in this profile".into());
    }
    let mut out = Outcome::default();
    let mut seen = HashSet::new();
    for file in files {
        let found = logins_in(&file, key, cancel)?;
        out.undecryptable += found.undecryptable;
        for credential in found.items {
            let identity = format!(
                "{}\u{0}{}",
                credential.realm.as_deref().unwrap_or(&credential.url),
                credential.username
            );
            if seen.insert(identity) {
                out.items.push(credential);
            }
        }
    }
    Ok(out)
}

#[derive(Clone)]
pub struct Cookie {
    pub domain: String,
    pub name: String,
    pub value: Zeroizing<String>,
    pub path: String,
    pub created: Option<f64>,
    pub expires: Option<f64>,
    pub last_access: Option<f64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: &'static str,
    pub priority: &'static str,
    pub source_scheme: &'static str,
    pub source_port: i64,
    pub partition: Option<(String, bool)>,
}

impl std::fmt::Debug for Cookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cookie")
            .field("domain", &self.domain)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Cookie {
    pub fn wire(&self) -> serde_json::Value {
        let mut out = serde_json::json!({
            "domain": self.domain,
            "name": self.name,
            "value": self.value.as_str(),
            "path": self.path,
            "secure": self.secure,
            "httpOnly": self.http_only,
            "sameSite": self.same_site,
            "priority": self.priority,
            "sourceScheme": self.source_scheme,
            "sourcePort": self.source_port,
        });
        for (key, value) in [
            ("created", self.created),
            ("expires", self.expires),
            ("lastAccess", self.last_access),
        ] {
            if let Some(value) = value {
                out[key] = serde_json::json!(value);
            }
        }
        if let Some((site, cross)) = &self.partition {
            out["partitionKey"] = serde_json::json!({ "topLevelSite": site, "crossSite": cross });
        }
        out
    }
}

fn same_site(value: Option<i64>) -> &'static str {
    match value {
        Some(0) => "none",
        Some(1) => "lax",
        Some(2) => "strict",
        _ => "unspecified",
    }
}

fn priority(value: Option<i64>) -> &'static str {
    match value {
        Some(0) => "low",
        Some(2) => "high",
        _ => "medium",
    }
}

fn source_scheme(value: Option<i64>) -> &'static str {
    match value {
        Some(1) => "nonSecure",
        Some(2) => "secure",
        _ => "unset",
    }
}

pub fn cookies(
    profile: &Path,
    key: &Key,
    now_ms: f64,
    cancel: &AtomicBool,
) -> Result<Outcome<Cookie>, String> {
    let file = [profile.join("Network/Cookies"), profile.join("Cookies")]
        .into_iter()
        .find(|file| file.is_file())
        .ok_or("No cookies in this profile")?;
    let db = Snapshot::copying(&file)?;
    if !db.table_exists("cookies") {
        return Err("Cookies has no cookies table".into());
    }
    let mut version = 0;
    if db.table_exists("meta") {
        let _ = db.query(
            "SELECT CAST(value AS INTEGER) AS version FROM meta WHERE key='version'",
            |row| {
                version = row.int("version").unwrap_or(0);
                false
            },
        );
    }
    let host_hashed = version >= 24;
    let mut out = Outcome::default();
    let mut stopped = false;
    db.query("SELECT * FROM cookies", |row| {
        if cancel.load(Ordering::Acquire) {
            stopped = true;
            return false;
        }
        let (Some(host), Some(name)) = (row.text("host_key"), row.text("name")) else {
            return true;
        };
        let flag = |names: &[&str]| names.iter().find_map(|n| row.int(n)).map(|v| v != 0);
        let persistent = flag(&["has_expires", "is_persistent", "persistent"]).unwrap_or(true);
        let expires = if persistent {
            row.int("expires_utc").and_then(webkit_to_unix_ms)
        } else {
            None
        };
        if expires.is_some_and(|at| at < now_ms) {
            return true;
        }
        let oversized = ["value", "encrypted_value"].iter().any(|field| {
            row.byte_len(field)
                .is_some_and(|n| n > MAX_SECRET_FIELD_BYTES)
        });
        if oversized {
            out.undecryptable += 1;
            return true;
        }
        let plain = row.blob("value").unwrap_or_default();
        let encrypted = row.blob("encrypted_value").unwrap_or_default();
        let value = match (plain.is_empty(), encrypted.is_empty()) {
            (false, false) => {
                out.undecryptable += 1;
                return true;
            }
            (false, true) => Zeroizing::new(String::from_utf8_lossy(&plain).into_owned()),
            (true, false) => {
                match decrypt_secret(&encrypted, key, host_hashed.then_some(host.as_str())) {
                    Some(value) => value,
                    None => {
                        out.undecryptable += 1;
                        return true;
                    }
                }
            }
            (true, true) => Zeroizing::new(String::new()),
        };
        let top_frame = row.text("top_frame_site_key").unwrap_or_default();
        let port = row.int("source_port").unwrap_or(-1);
        out.items.push(Cookie {
            domain: host,
            name,
            value,
            path: row
                .text("path")
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| "/".into()),
            created: row.int("creation_utc").and_then(webkit_to_unix_ms),
            expires,
            last_access: row.int("last_access_utc").and_then(webkit_to_unix_ms),
            secure: flag(&["is_secure", "secure"]).unwrap_or(false),
            http_only: flag(&["is_httponly", "httponly"]).unwrap_or(false),
            same_site: same_site(row.int("samesite").or_else(|| row.int("firstpartyonly"))),
            priority: priority(row.int("priority")),
            source_scheme: source_scheme(row.int("source_scheme")),
            source_port: if (0..=65535).contains(&port) {
                port
            } else {
                -1
            },
            partition: (!top_frame.is_empty()).then(|| {
                (
                    top_frame,
                    row.int("has_cross_site_ancestor").unwrap_or(0) != 0,
                )
            }),
        });
        true
    })?;
    if stopped {
        return Err(CANCELLED.into());
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fixture;

    fn fixture_key() -> Key {
        let secrets: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture("secrets.json")).unwrap()).unwrap();
        derive_key(
            secrets["chromiumSafeStorageSecret"]
                .as_str()
                .unwrap()
                .as_bytes(),
        )
    }

    fn chrome() -> std::path::PathBuf {
        fixture("home/Library/Application Support/Google/Chrome/Default")
    }

    #[test]
    fn the_key_derives_like_chromium() {
        let secrets: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture("secrets.json")).unwrap()).unwrap();
        let hex: String = fixture_key()
            .root_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, secrets["chromiumKeyHex"].as_str().unwrap());
    }

    #[test]
    fn wrong_keys_fail_and_legacy_plaintext_passes() {
        let wrong = derive_key(b"nope");
        let mut value = b"v10".to_vec();
        value.extend([1u8; 16]);
        assert!(decrypt(&value, &wrong).is_none());
        assert_eq!(
            decrypt(b"plain", &wrong).as_deref().map(String::as_str),
            Some("plain")
        );
    }

    #[test]
    fn logins_decrypt_and_dedupe_across_the_account_store() {
        let outcome = logins(&chrome(), &fixture_key(), &AtomicBool::new(false)).unwrap();
        let pairs: Vec<String> = outcome
            .items
            .iter()
            .map(|c| format!("{}@{}={}", c.username, c.url, c.password.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                "alex@example.com@https://accounts.example.com/login=correct horse",
                "alex@https://shop.example/=pässwörd 🔑",
                "alex@android://hash@com.example.app/=from-android",
                "old@https://legacy.example/=plain-legacy",
                "sam@https://account-only.example/=only-in-account",
            ]
        );
        assert_eq!(outcome.undecryptable, 1);
        assert_eq!(
            outcome.items[0].realm.as_deref(),
            Some("https://accounts.example.com/")
        );
    }

    #[test]
    fn cookies_decrypt_with_the_profile_key() {
        let outcome = cookies(&chrome(), &fixture_key(), 0.0, &AtomicBool::new(false)).unwrap();
        assert!(!outcome.items.is_empty());
        assert!(
            outcome
                .items
                .iter()
                .all(|c| !c.domain.is_empty() && c.path.starts_with('/'))
        );
    }

    #[test]
    fn a_cancelled_import_stops_reading_secrets_at_once() {
        let stop = AtomicBool::new(true);
        assert_eq!(
            logins(&chrome(), &fixture_key(), &stop).err().as_deref(),
            Some(CANCELLED)
        );
        assert_eq!(
            cookies(&chrome(), &fixture_key(), 0.0, &stop)
                .err()
                .as_deref(),
            Some(CANCELLED)
        );
    }

    fn sealed(key: &Key, plain: &[u8]) -> String {
        use aes::cipher::BlockEncryptMut;
        let mut buffer = plain.to_vec();
        buffer.resize(plain.len() + 16, 0);
        let Key::Keychain(key) = key else {
            panic!("the fixtures seal with a keychain key")
        };
        let length = cbc::Encryptor::<aes::Aes128>::new(key.as_ref().into(), (&IV).into())
            .encrypt_padded_mut::<Pkcs7>(&mut buffer, plain.len())
            .unwrap()
            .len();
        buffer.truncate(length);
        let mut sealed = PREFIX.to_vec();
        sealed.extend(buffer);
        sealed.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn cookie_store(version: i64, rows: &[(&str, &str, String)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let mut sql = format!(
            "CREATE TABLE meta(key TEXT, value TEXT);\
             INSERT INTO meta VALUES ('version', '{version}');\
             CREATE TABLE cookies(host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB, path TEXT, has_expires INTEGER);"
        );
        for (host, name, hex) in rows {
            sql.push_str(&format!(
                "INSERT INTO cookies VALUES ('{host}', '{name}', '', X'{hex}', '/', 0);"
            ));
        }
        super::super::sqlite::write_database(&dir.path().join("Cookies"), &sql);
        dir
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn cookie_values_need_the_cipher_prefix_and_a_matching_host_digest() {
        let key = fixture_key();
        let host = ".example.com";
        let with_digest = |for_host: &str, value: &[u8]| {
            let mut plain = Sha256::digest(for_host.as_bytes()).to_vec();
            plain.extend_from_slice(value);
            sealed(&key, &plain)
        };
        let mut unsupported = b"v11".to_vec();
        unsupported.extend([7u8; 32]);
        let rows = [
            (host, "good", with_digest(host, b"secret")),
            (
                host,
                "no_digest",
                sealed(&key, b"secret-without-digest-padding"),
            ),
            (host, "other_host", with_digest(".evil.example", b"secret")),
            (host, "v11", hex(&unsupported)),
            (host, "plaintext", hex(b"session=stolen")),
        ];
        let store = cookie_store(24, &rows);
        let outcome = cookies(store.path(), &key, 0.0, &AtomicBool::new(false)).unwrap();
        let landed: Vec<(String, String)> = outcome
            .items
            .iter()
            .map(|c| (c.name.clone(), c.value.as_str().to_owned()))
            .collect();
        assert_eq!(landed, vec![("good".to_owned(), "secret".to_owned())]);
        assert_eq!(outcome.undecryptable, 4);

        let older = cookie_store(
            23,
            &[
                (host, "plain_v10", sealed(&key, b"older")),
                (host, "plaintext", hex(b"session=stolen")),
                (host, "v11", hex(&unsupported)),
            ],
        );
        let outcome = cookies(older.path(), &key, 0.0, &AtomicBool::new(false)).unwrap();
        let landed: Vec<&str> = outcome.items.iter().map(|c| c.value.as_str()).collect();
        assert_eq!(landed, vec!["older"]);
        assert_eq!(outcome.undecryptable, 2);
    }

    pub(crate) fn cbc_sealed(prefix: &[u8], key: &[u8; 16], plain: &[u8]) -> Vec<u8> {
        use aes::cipher::BlockEncryptMut;
        let mut buffer = plain.to_vec();
        buffer.resize(plain.len() + 16, 0);
        let length = cbc::Encryptor::<aes::Aes128>::new(key.into(), (&IV).into())
            .encrypt_padded_mut::<Pkcs7>(&mut buffer, plain.len())
            .unwrap()
            .len();
        buffer.truncate(length);
        [prefix, &buffer].concat()
    }

    fn gcm_sealed(prefix: &[u8], key: &[u8; 32], nonce: [u8; 12], plain: &[u8]) -> Vec<u8> {
        use aes_gcm::aead::{Aead, KeyInit};
        let sealed = aes_gcm::Aes256Gcm::new_from_slice(key)
            .unwrap()
            .encrypt(aes_gcm::Nonce::from_slice(&nonce), plain)
            .unwrap();
        [prefix, &nonce, &sealed].concat()
    }

    #[test]
    fn linux_keys_derive_like_chromium_and_open_v10_and_v11() {
        assert_eq!(*pbkdf2_key(b"peanuts", 1), LINUX_BASIC_KEY);
        assert_eq!(*pbkdf2_key(b"", 1), LINUX_EMPTY_KEY);
        let keyring = keyring_key(Some(b"keyring-password"));
        let Key::Keyring(Some(keyring_bytes)) = &keyring else {
            panic!("a keyring key")
        };
        let basic = cbc_sealed(PREFIX, &LINUX_BASIC_KEY, b"basic");
        let empty = cbc_sealed(PREFIX, &LINUX_EMPTY_KEY, b"empty");
        let v11 = cbc_sealed(KEYRING_PREFIX, keyring_bytes, b"keyring");
        assert_eq!(decrypt(&basic, &keyring).unwrap().as_str(), "basic");
        assert_eq!(decrypt(&empty, &keyring).unwrap().as_str(), "empty");
        assert_eq!(decrypt(&v11, &keyring).unwrap().as_str(), "keyring");
        let without = keyring_key(None);
        assert_eq!(decrypt(&basic, &without).unwrap().as_str(), "basic");
        assert!(decrypt(&v11, &without).is_none());
        assert!(decrypt(&v11, &fixture_key()).is_none());
        assert!(decrypt(b"v12portal-data!!", &keyring).is_none());
        assert!(decrypt(b"v10", &keyring).is_none());
        let empty_v11 = cbc_sealed(KEYRING_PREFIX, &LINUX_EMPTY_KEY, b"old empty key");
        assert_eq!(
            decrypt(&empty_v11, &without).unwrap().as_str(),
            "old empty key"
        );
        let keyring_v10 = cbc_sealed(PREFIX, keyring_bytes, b"not chromium's");
        assert_ne!(
            decrypt(&keyring_v10, &keyring)
                .as_deref()
                .map(String::as_str),
            Some("not chromium's")
        );
    }

    #[test]
    fn a_wrong_key_that_pads_cleanly_falls_through_to_the_key_that_checks_out() {
        let keyring = keyring_key(None);
        let host = Sha256::digest(b".example.com");
        let plain = [&host[..], b"cookie-value"].concat();
        let (sealed, real) = (0u32..)
            .map(|n| {
                let real = [plain.as_slice(), n.to_string().as_bytes()].concat();
                let sealed = cbc_sealed(PREFIX, &LINUX_EMPTY_KEY, &real);
                (sealed, real)
            })
            .find(|(sealed, _)| cbc_open(&sealed[3..], &LINUX_BASIC_KEY).is_some())
            .unwrap();
        assert!(decrypt_bytes(&sealed, &keyring).is_some_and(|first| first.as_slice() != real));
        let opened = decrypt_secret(&sealed, &keyring, Some(".example.com"))
            .expect("the empty key opens it once the built-in key fails the host check");
        assert!(opened.starts_with("cookie-value"));
    }

    #[test]
    fn mac_keeps_reading_plaintext_that_only_looks_like_another_platforms_tag() {
        for plain in ["v11password", "v12password", "v20password", "v10"] {
            assert_eq!(
                decrypt(plain.as_bytes(), &fixture_key()).unwrap().as_str(),
                plain
            );
        }
    }

    #[test]
    fn windows_keys_come_from_local_state_and_open_aes_gcm() {
        use base64::Engine as _;
        let raw = [0x42u8; 32];
        let key = local_state_key(&raw).unwrap();
        assert!(local_state_key(&raw[..31]).is_none());
        let sealed = gcm_sealed(PREFIX, &raw, [7; 12], b"hunter2");
        assert_eq!(decrypt(&sealed, &key).unwrap().as_str(), "hunter2");
        let mut tampered = sealed;
        *tampered.last_mut().unwrap() ^= 1;
        assert!(decrypt(&tampered, &key).is_none());
        let app_bound = gcm_sealed(APP_BOUND_PREFIX, &raw, [7; 12], b"hunter2");
        assert!(decrypt(&app_bound, &key).is_none());
        let host = Sha256::digest(b".example.com");
        let cookie = gcm_sealed(PREFIX, &raw, [9; 12], &[&host[..], b"value"].concat());
        assert_eq!(
            decrypt_secret(&cookie, &key, Some(".example.com"))
                .unwrap()
                .as_str(),
            "value"
        );
        assert!(decrypt_secret(&cookie, &key, Some(".other.com")).is_none());
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"DPAPIsealed-bytes");
        let state = serde_json::json!({ "os_crypt": { "encrypted_key": encoded } }).to_string();
        assert_eq!(
            encrypted_key_in(state.as_bytes()).unwrap().as_slice(),
            b"sealed-bytes"
        );
    }

    #[test]
    fn hostile_ciphertexts_and_local_states_are_refused_without_panicking() {
        let keys = [
            fixture_key(),
            keyring_key(Some(b"k")),
            keyring_key(None),
            local_state_key(&[1u8; 32]).unwrap(),
        ];
        let long = [b"v10".as_slice(), &[0u8; 4096]].concat();
        let refused: [&[u8]; 10] = [
            b"",
            b"v",
            b"v10",
            b"v11",
            b"v20",
            b"v10\x00",
            b"v11abcdefghijklmno",
            b"v10123456789012",
            &DPAPI_HEADER,
            &[0x01, 0x00, 0x00, 0x00, 0xd0, 0x8c, 0x9d, 0xdf, 0xff],
        ];
        for key in &keys {
            for blob in refused {
                assert!(decrypt_bytes(blob, key).is_none(), "{blob:?}");
                assert!(
                    decrypt_secret(blob, key, Some("host")).is_none(),
                    "{blob:?}"
                );
                let _ = decrypt(blob, key);
            }
            for blob in [b"v10abcdefghijklmnop".as_slice(), &long] {
                let _ = decrypt(blob, key);
                let _ = decrypt_secret(blob, key, Some("host"));
            }
        }
        for state in [
            "",
            "null",
            "[]",
            "{}",
            r#"{"os_crypt":null}"#,
            r#"{"os_crypt":{"encrypted_key":5}}"#,
            r#"{"os_crypt":{"encrypted_key":"%%%"}}"#,
            r#"{"os_crypt":{"encrypted_key":"c2VjcmV0"}}"#,
            r#"{"os_crypt":{"encrypted_key":"RFBBUE"}}"#,
        ] {
            assert!(encrypted_key_in(state.as_bytes()).is_err(), "{state}");
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(local_state_file(dir.path()), None);
        std::fs::create_dir(dir.path().join("Default")).unwrap();
        std::fs::write(dir.path().join("Local State"), "{}").unwrap();
        assert_eq!(
            local_state_file(&dir.path().join("Default")),
            Some(dir.path().join("Local State"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_unlock_opens_a_dpapi_sealed_local_state_key() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let raw = [0x24u8; 32];
        let sealed = crate::dpapi::protect(&raw, None, "Chromium test").unwrap();
        let encoded = base64::engine::general_purpose::STANDARD
            .encode([b"DPAPI".as_slice(), &sealed].concat());
        std::fs::create_dir(dir.path().join("Default")).unwrap();
        std::fs::write(
            dir.path().join("Local State"),
            serde_json::json!({ "os_crypt": { "encrypted_key": encoded } }).to_string(),
        )
        .unwrap();
        let key = unlock("chrome", Some(&dir.path().join("Default"))).unwrap();
        assert_eq!(key.root_bytes(), &raw);
        let password = gcm_sealed(PREFIX, &raw, [3; 12], b"from windows");
        assert_eq!(decrypt(&password, &key).unwrap().as_str(), "from windows");
        let legacy = crate::dpapi::protect(b"legacy", None, "Chromium test").unwrap();
        assert_eq!(decrypt(&legacy, &key).unwrap().as_str(), "legacy");
        let keyless = unlock("chrome", Some(&dir.path().join("Missing").join("Default"))).unwrap();
        assert!(matches!(keyless, Key::LocalState(None)));
        assert_eq!(decrypt(&legacy, &keyless).unwrap().as_str(), "legacy");
        assert!(decrypt(&password, &keyless).is_none());
    }
}
