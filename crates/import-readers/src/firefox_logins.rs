use std::path::Path;

use base64::Engine;
use serde_json::Value;
use sha1::{Digest, Sha1};
use zeroize::Zeroizing;

use super::Credential;
use super::sqlite::Snapshot;

const OID_PBES2: &str = "1.2.840.113549.1.5.13";
const OID_PBKDF2: &str = "1.2.840.113549.1.5.12";
const OID_SHA1_3DES: &str = "1.2.840.113549.1.12.5.1.3";
const OID_AES256_CBC: &str = "2.16.840.1.101.3.4.1.42";
const OID_3DES_CBC: &str = "1.2.840.113549.3.7";
const CKA_ID: [u8; 16] = [0xF8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01];
const LOGINS_DATABASE_LABEL: &[u8] = b"as-logins-key";
pub const WRONG_PASSWORD: &str = "Wrong Firefox primary password";
const MAX_PBKDF2_ITERATIONS: u64 = 1_000_000;

type Bytes = Zeroizing<Vec<u8>>;

#[derive(Clone, Copy)]
enum Cipher {
    Aes,
    TripleDes,
}

fn cbc_decrypt(cipher: Cipher, key: &[u8], iv: &[u8], data: &[u8]) -> Option<Bytes> {
    use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::NoPadding};
    let (key_len, block) = match cipher {
        Cipher::Aes => (32usize, 16usize),
        Cipher::TripleDes => (24usize, 8usize),
    };
    if key.len() < key_len
        || iv.len() != block
        || data.is_empty()
        || !data.len().is_multiple_of(block)
    {
        return None;
    }
    let key = &key[..key_len];
    let mut out = Zeroizing::new(data.to_vec());
    match cipher {
        Cipher::Aes => {
            cbc::Decryptor::<aes::Aes256>::new_from_slices(key, iv)
                .ok()?
                .decrypt_padded_mut::<NoPadding>(&mut out)
                .ok()?;
        }
        Cipher::TripleDes => {
            cbc::Decryptor::<des::TdesEde3>::new_from_slices(key, iv)
                .ok()?
                .decrypt_padded_mut::<NoPadding>(&mut out)
                .ok()?;
        }
    }
    Some(unpad_leniently(out, block))
}

fn unpad_leniently(mut data: Bytes, block: usize) -> Bytes {
    if let Some(&last) = data.last() {
        let n = last as usize;
        if n > 0
            && n <= block
            && n <= data.len()
            && data[data.len() - n..].iter().all(|b| *b == last)
        {
            let keep = data.len() - n;
            data.truncate(keep);
        }
    }
    data
}

struct Node {
    tag: u8,
    content: Vec<u8>,
    children: Vec<Node>,
}

impl Node {
    fn oid(&self) -> Option<String> {
        if self.tag != 0x06 {
            return None;
        }
        let first = *self.content.first()?;
        let mut parts = vec![(first / 40) as u64, (first % 40) as u64];
        let mut value = 0u64;
        for byte in &self.content[1..] {
            value = (value << 7) | u64::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                parts.push(value);
                value = 0;
            }
        }
        Some(
            parts
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join("."),
        )
    }

    fn integer(&self) -> u64 {
        self.content
            .iter()
            .fold(0u64, |acc, b| acc.wrapping_shl(8) | u64::from(*b))
    }

    fn child(&self, index: usize) -> Option<&Node> {
        self.children.get(index)
    }
}

fn der(data: &[u8]) -> Option<Node> {
    let mut i = 0;
    read_der(data, &mut i, 0)
}

fn read_der(data: &[u8], i: &mut usize, depth: usize) -> Option<Node> {
    if depth >= 16 || *i + 2 > data.len() {
        return None;
    }
    let tag = data[*i];
    let mut length = data[*i + 1] as usize;
    *i += 2;
    if length & 0x80 != 0 {
        let n = length & 0x7F;
        if n == 0 || n > 4 || *i + n > data.len() {
            return None;
        }
        length = data[*i..*i + n]
            .iter()
            .fold(0usize, |acc, b| (acc << 8) | *b as usize);
        *i += n;
    }
    let end = i.checked_add(length).filter(|end| *end <= data.len())?;
    let content = data[*i..end].to_vec();
    let mut children = Vec::new();
    if tag & 0x20 != 0 {
        let mut j = 0;
        while j < content.len() {
            children.push(read_der(&content, &mut j, depth + 1)?);
        }
    }
    *i = end;
    Some(Node {
        tag,
        content,
        children,
    })
}

fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    let mut hasher = Sha1::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..20].copy_from_slice(&sha1(&[key]));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner_pad: Vec<u8> = block.iter().map(|b| b ^ 0x36).collect();
    let outer_pad: Vec<u8> = block.iter().map(|b| b ^ 0x5C).collect();
    let inner = sha1(&[&inner_pad, message]);
    sha1(&[&outer_pad, &inner])
}

fn legacy_3des_key(global_salt: &[u8], password: &[u8], entry_salt: &[u8]) -> (Bytes, Vec<u8>) {
    let hp = sha1(&[global_salt, password]);
    let mut pes = entry_salt.to_vec();
    pes.resize(entry_salt.len().max(20), 0);
    let chp = sha1(&[&hp, entry_salt]);
    let k1 = hmac_sha1(&chp, &[pes.as_slice(), entry_salt].concat());
    let tk = hmac_sha1(&chp, &pes);
    let k2 = hmac_sha1(&chp, &[&tk[..], entry_salt].concat());
    let k = [k1, k2].concat();
    (Zeroizing::new(k[..24].to_vec()), k[k.len() - 8..].to_vec())
}

fn decrypt_pbe(node: &Node, global_salt: &[u8], password: &[u8]) -> Result<Bytes, String> {
    let unexpected = || "Unexpected PBE structure".to_owned();
    let algorithm = node.child(0).ok_or_else(unexpected)?;
    let oid = algorithm
        .child(0)
        .and_then(Node::oid)
        .ok_or_else(unexpected)?;
    let params = algorithm.child(1).ok_or_else(unexpected)?;
    let cipher = &node.child(1).ok_or_else(unexpected)?.content;
    match oid.as_str() {
        OID_PBES2 => {
            let bad = || "Unexpected PBES2 parameters".to_owned();
            let kdf_box = params.child(0).ok_or_else(bad)?;
            if kdf_box.child(0).and_then(Node::oid).as_deref() != Some(OID_PBKDF2) {
                return Err(bad());
            }
            let kdf = kdf_box
                .child(1)
                .filter(|k| k.children.len() >= 3)
                .ok_or_else(bad)?;
            let salt = &kdf.children[0].content;
            let iterations = kdf.children[1].integer();
            let key_length = kdf.children[2].integer();
            let iv_tail = &params
                .child(1)
                .and_then(|p| p.child(1))
                .ok_or_else(bad)?
                .content;
            if iterations == 0 || iterations > MAX_PBKDF2_ITERATIONS || key_length != 32 {
                return Err("Unsupported PBES2 key size".into());
            }
            let k = sha1(&[global_salt, password]);
            let mut key = Zeroizing::new([0u8; 32]);
            pbkdf2::pbkdf2_hmac::<sha2::Sha256>(&k, salt, iterations as u32, key.as_mut());
            let iv = [&[0x04, 0x0E][..], iv_tail].concat();
            cbc_decrypt(Cipher::Aes, key.as_ref(), &iv, cipher)
                .ok_or_else(|| "PBES2 decryption failed".to_owned())
        }
        OID_SHA1_3DES => {
            let salt = &params
                .child(0)
                .ok_or("Unexpected 3DES PBE parameters")?
                .content;
            let (key, iv) = legacy_3des_key(global_salt, password, salt);
            cbc_decrypt(Cipher::TripleDes, &key, &iv, cipher)
                .ok_or_else(|| "3DES PBE decryption failed".to_owned())
        }
        other => Err(format!("Unsupported PBE algorithm {other}")),
    }
}

pub fn master_key_for(
    key4: &Path,
    primary_password: &str,
    label: Option<&[u8]>,
) -> Result<Bytes, String> {
    let db = Snapshot::copying(key4)?;
    if !db.table_exists("metaData") || !db.table_exists("nssPrivate") {
        return Err("key4.db has an unexpected layout".into());
    }
    let mut meta = None;
    db.query(
        "SELECT item1, item2 FROM metaData WHERE id = 'password'",
        |row| {
            meta = row.blob("item1").zip(row.blob("item2"));
            false
        },
    )?;
    let (global_salt, check) = meta.ok_or("key4.db has no password entry")?;
    let password = primary_password.as_bytes();
    let clear = der(&check)
        .ok_or_else(|| WRONG_PASSWORD.to_owned())
        .and_then(|node| decrypt_pbe(&node, &global_salt, password));
    if !clear.is_ok_and(|clear| clear.starts_with(b"password-check")) {
        return Err(WRONG_PASSWORD.into());
    }
    let mut encrypted: Option<Vec<u8>> = None;
    db.query("SELECT a11, a102, a3 FROM nssPrivate", |row| {
        let Some(a11) = row.blob("a11") else {
            return true;
        };
        if let Some(label) = label {
            if row.blob("a3").as_deref() == Some(label) {
                encrypted = Some(a11);
            }
            return encrypted.is_none();
        }
        if row.blob("a3").as_deref() == Some(LOGINS_DATABASE_LABEL) {
            return true;
        }
        let is_login_key = row.blob("a102").as_deref() == Some(&CKA_ID[..]);
        if encrypted.is_none() || is_login_key {
            encrypted = Some(a11);
        }
        !is_login_key
    })?;
    let encrypted = encrypted.ok_or(if label.is_some() {
        "key4.db has no key for logins.db"
    } else {
        "key4.db holds no login key"
    })?;
    let node = der(&encrypted).ok_or("key4.db login key is malformed")?;
    let key = decrypt_pbe(&node, &global_salt, password)?;
    if key.len() < if label.is_some() { 32 } else { 24 } {
        return Err("key4.db login key is malformed".into());
    }
    Ok(key)
}

fn decrypt_field(text: &str, key: &[u8]) -> Option<Zeroizing<String>> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(text)
        .ok()?;
    let node = der(&raw)?;
    let algorithm = node.child(1)?;
    let oid = algorithm.child(0)?.oid()?;
    let iv = &algorithm.child(1)?.content;
    let cipher = &node.child(2)?.content;
    let plain = match oid.as_str() {
        OID_3DES_CBC => cbc_decrypt(Cipher::TripleDes, &key[..24.min(key.len())], iv, cipher),
        OID_AES256_CBC => cbc_decrypt(Cipher::Aes, key, iv, cipher),
        _ => None,
    }?;
    String::from_utf8(plain.to_vec()).ok().map(Zeroizing::new)
}

fn base64_url(text: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .ok()
}

pub fn decrypt_jwe(compact: &str, key: &[u8]) -> Option<Bytes> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    let parts: Vec<&str> = compact.split('.').collect();
    if parts.len() != 5 || !parts[1].is_empty() || key.len() < 32 {
        return None;
    }
    let header: Value = serde_json::from_slice(&base64_url(parts[0])?).ok()?;
    if header.get("alg").and_then(Value::as_str) != Some("dir")
        || header.get("enc").and_then(Value::as_str) != Some("A256GCM")
    {
        return None;
    }
    let iv = base64_url(parts[2])?;
    let mut sealed = base64_url(parts[3])?;
    sealed.extend(base64_url(parts[4])?);
    if iv.len() != 12 {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&key[..32]).ok()?;
    cipher
        .decrypt(
            aes_gcm::Nonce::from_slice(&iv),
            Payload {
                msg: &sealed,
                aad: parts[0].as_bytes(),
            },
        )
        .ok()
        .map(Zeroizing::new)
}

pub struct StoredLogins {
    pub credentials: Vec<Credential>,
    pub guids: std::collections::HashSet<String>,
}

pub fn logins_database(
    database: &Path,
    key: impl FnOnce() -> Result<Bytes, String>,
) -> Result<StoredLogins, String> {
    let db = Snapshot::copying(database)?;
    if !db
        .try_table_exists("loginsL")
        .map_err(|problem| format!("logins.db couldn't be read: {problem}"))?
    {
        return Ok(StoredLogins {
            credentials: Vec::new(),
            guids: std::collections::HashSet::new(),
        });
    }
    let mut guids = std::collections::HashSet::new();
    for table in ["loginsL", "loginsM"] {
        if db.table_exists(table) {
            db.query(&format!("SELECT guid FROM {table}"), |row| {
                if let Some(guid) = row.text("guid") {
                    guids.insert(guid);
                }
                true
            })?;
        }
    }
    let columns =
        "origin, httpRealm, formActionOrigin, timesUsed, timeCreated, timeLastUsed, secFields";
    let mirror = if db.table_exists("loginsM") {
        format!(
            " UNION ALL SELECT {columns} FROM loginsM WHERE is_overridden = 0 AND guid NOT IN (SELECT guid FROM loginsL)"
        )
    } else {
        String::new()
    };
    let mut key = Some(key);
    let mut opened: Option<Bytes> = None;
    let mut key_problem = None;
    let mut out = Vec::new();
    db.query(
        &format!("SELECT {columns} FROM loginsL WHERE is_deleted = 0{mirror}"),
        |row| {
            let Some(origin) = row.text("origin").filter(|o| !o.starts_with("chrome://")) else {
                return true;
            };
            let Some(fields) = row.text("secFields") else {
                return true;
            };
            if opened.is_none() {
                match key.take().map(|key| key()) {
                    Some(Ok(found)) => opened = Some(found),
                    Some(Err(problem)) => {
                        key_problem = Some(problem);
                        return false;
                    }
                    None => return false,
                }
            }
            if let Some(key) = &opened
                && let Some(credential) =
                    stored_credential(origin, row.text("formActionOrigin"), &fields, key)
            {
                out.push(credential);
            }
            true
        },
    )?;
    if let Some(problem) = key_problem {
        return Err(problem);
    }
    Ok(StoredLogins {
        credentials: out,
        guids,
    })
}

fn stored_credential(
    origin: String,
    action: Option<String>,
    sealed: &str,
    key: &[u8],
) -> Option<Credential> {
    let fields = decrypt_jwe(sealed, key)?;
    let secure = serde_json::from_slice::<Value>(&fields).ok()?;
    let password = secure
        .get("p")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())?;
    Some(Credential {
        url: action
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| origin.clone()),
        username: secure
            .get("u")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        password: Zeroizing::new(password.to_owned()),
        realm: Some(origin),
    })
}

fn identity(c: &Credential) -> (String, String, String) {
    (
        c.realm.clone().unwrap_or_default(),
        c.url.clone(),
        c.username.clone(),
    )
}

fn json_entries(
    json: &[u8],
    key: impl FnOnce() -> Result<Bytes, String>,
) -> Result<Vec<(Option<String>, Credential)>, String> {
    let top: Value = serde_json::from_slice(json).map_err(|_| "logins.json is malformed")?;
    let rows = top
        .get("logins")
        .and_then(Value::as_array)
        .ok_or("logins.json is malformed")?;
    let text = |row: &Value, field: &str| row.get(field).and_then(Value::as_str).map(str::to_owned);
    let rows: Vec<(String, &Value)> = rows
        .iter()
        .filter_map(|row| {
            let host = text(row, "hostname").filter(|h| !h.starts_with("chrome://"))?;
            Some((host, row))
        })
        .collect();
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let key = key()?;
    Ok(rows
        .into_iter()
        .filter_map(|(host, row)| {
            crate::pulse::beat();
            let user = decrypt_field(&text(row, "encryptedUsername")?, &key)?;
            let password = decrypt_field(&text(row, "encryptedPassword")?, &key)?;
            if password.is_empty() {
                return None;
            }
            Some((
                text(row, "guid"),
                Credential {
                    url: text(row, "formSubmitURL")
                        .filter(|u| !u.is_empty())
                        .unwrap_or_else(|| host.clone()),
                    username: user.to_string(),
                    password,
                    realm: Some(host),
                },
            ))
        })
        .collect())
}

pub fn logins(profile: &Path, primary_password: &str) -> Result<Vec<Credential>, String> {
    let json = profile.join("logins.json");
    let database = profile.join("logins.db");
    let key4 = profile.join("key4.db");
    let (has_json, has_database) = (json.exists(), database.exists());
    if !has_json && !has_database {
        return Err("No saved logins in this profile".into());
    }
    let key_for = |label: Option<&[u8]>| {
        if key4.exists() {
            master_key_for(&key4, primary_password, label)
        } else {
            Err("This profile has no key4.db".to_owned())
        }
    };
    let mut stored = None;
    let mut database_failure = None;
    if has_database {
        match logins_database(&database, || key_for(Some(LOGINS_DATABASE_LABEL))) {
            Ok(found) => stored = Some(found),
            Err(problem) if problem == WRONG_PASSWORD => return Err(problem),
            Err(problem) => database_failure = Some(problem),
        }
    }
    if !has_json {
        return match stored {
            Some(found) => Ok(found.credentials),
            None => {
                Err(database_failure.unwrap_or_else(|| "No saved logins in this profile".into()))
            }
        };
    }
    let read_json = || -> Result<Vec<(Option<String>, Credential)>, String> {
        let data = zeroize::Zeroizing::new(
            super::read_regular(&json, super::PROFILE_FILE_BYTES).map_err(|e| e.to_string())?,
        );
        json_entries(&data, || key_for(None))
    };
    let Some(stored) = stored else {
        let entries = read_json()?;
        if let Some(problem) = database_failure
            && entries.is_empty()
        {
            return Err(problem);
        }
        return Ok(entries.into_iter().map(|(_, c)| c).collect());
    };
    let entries = match read_json() {
        Ok(entries) => entries,
        Err(problem) if stored.credentials.is_empty() => return Err(problem),
        Err(_) => return Ok(stored.credentials),
    };
    let known: std::collections::HashSet<_> = stored.credentials.iter().map(identity).collect();
    let mut out = stored.credentials;
    out.extend(
        entries
            .into_iter()
            .filter(|(guid, c)| {
                !guid.as_ref().is_some_and(|g| stored.guids.contains(g))
                    && !known.contains(&identity(c))
            })
            .map(|(_, c)| c),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    fn profile(name: &str) -> std::path::PathBuf {
        fixture(&format!(
            "home/Library/Application Support/Firefox/Profiles/{name}"
        ))
    }

    #[test]
    fn logins_open_without_a_primary_password() {
        let found = logins(&profile("abcd1234.default-release"), "").unwrap();
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn an_http_auth_realm_never_names_the_site_a_login_is_saved_for() {
        let dir = tempfile::tempdir().unwrap();
        let source = profile("abcd1234.default-release");
        std::fs::copy(source.join("key4.db"), dir.path().join("key4.db")).unwrap();
        let mut json: Value =
            serde_json::from_slice(&std::fs::read(source.join("logins.json")).unwrap()).unwrap();
        json["logins"][0]["hostname"] = Value::from("https://site.example");
        json["logins"][0]["httpRealm"] = Value::from("https://bank.example");
        json["logins"][0]["formSubmitURL"] = Value::Null;
        std::fs::write(dir.path().join("logins.json"), json.to_string()).unwrap();
        let found = logins(dir.path(), "").unwrap();
        let first = found
            .iter()
            .find(|c| c.url == "https://site.example")
            .expect("the edited login");
        assert_eq!(first.realm.as_deref(), Some("https://site.example"));
    }

    #[cfg(unix)]
    #[test]
    fn a_logins_file_that_never_ends_is_refused_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let source = profile("abcd1234.default-release");
        std::fs::copy(source.join("key4.db"), dir.path().join("key4.db")).unwrap();
        let fifo =
            std::ffi::CString::new(dir.path().join("logins.json").display().to_string()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let path = dir.path().to_path_buf();
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(logins(&path, "").is_err());
        });
        assert!(
            answer
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the read gives up")
        );
    }

    #[test]
    fn a_primary_password_guards_the_work_profile() {
        assert_eq!(
            logins(&profile("zzzz9999.work"), "").err().as_deref(),
            Some(WRONG_PASSWORD)
        );
        let found = logins(&profile("zzzz9999.work"), "hunter2").unwrap();
        assert_eq!(
            found
                .iter()
                .map(|c| c.password.as_str())
                .collect::<Vec<_>>(),
            vec!["aes-protected"]
        );
    }

    fn der_node(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if body.len() < 128 {
            out.push(body.len() as u8);
        } else {
            out.extend([0x82, (body.len() >> 8) as u8, body.len() as u8]);
        }
        out.extend_from_slice(body);
        out
    }

    fn der_oid(dotted: &str) -> Vec<u8> {
        let parts: Vec<u64> = dotted.split('.').map(|p| p.parse().unwrap()).collect();
        let mut body = vec![(parts[0] * 40 + parts[1]) as u8];
        for &part in &parts[2..] {
            let mut bytes = vec![(part & 0x7F) as u8];
            let mut rest = part >> 7;
            while rest > 0 {
                bytes.push((rest & 0x7F) as u8 | 0x80);
                rest >>= 7;
            }
            bytes.reverse();
            body.extend(bytes);
        }
        der_node(0x06, &body)
    }

    fn pbes2(iterations: u32) -> Vec<u8> {
        let mut count = iterations.to_be_bytes().to_vec();
        if count[0] & 0x80 != 0 {
            count.insert(0, 0);
        }
        let kdf = der_node(
            0x30,
            &[
                der_oid(OID_PBKDF2),
                der_node(
                    0x30,
                    &[
                        der_node(0x04, &[7u8; 32]),
                        der_node(0x02, &count),
                        der_node(0x02, &[32]),
                    ]
                    .concat(),
                ),
            ]
            .concat(),
        );
        let cipher = der_node(
            0x30,
            &[der_oid(OID_AES256_CBC), der_node(0x04, &[1u8; 14])].concat(),
        );
        let algorithm = der_node(
            0x30,
            &[der_oid(OID_PBES2), der_node(0x30, &[kdf, cipher].concat())].concat(),
        );
        der_node(0x30, &[algorithm, der_node(0x04, &[0u8; 16])].concat())
    }

    #[test]
    fn a_key_file_asking_for_billions_of_rounds_is_refused_at_once() {
        let node = der(&pbes2(u32::MAX)).unwrap();
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(decrypt_pbe(&node, b"salt", b"").is_err());
        });
        assert!(
            answer
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("refused before the key is derived")
        );
        assert_ne!(
            decrypt_pbe(&der(&pbes2(10_000)).unwrap(), b"salt", b"")
                .err()
                .as_deref(),
            Some("Unsupported PBES2 key size")
        );
    }

    #[test]
    fn the_legacy_3des_key_matches_nss() {
        let (key, iv) = legacy_3des_key(b"salt", b"", b"entry");
        assert_eq!(key.len(), 24);
        assert_eq!(iv.len(), 8);
        assert_eq!(
            hmac_sha1(b"key", b"The quick brown fox jumps over the lazy dog"),
            [
                0xde, 0x7c, 0x9b, 0x85, 0xb8, 0xb7, 0x8a, 0xa6, 0xbc, 0x8a, 0x7a, 0x36, 0xf7, 0x0a,
                0x90, 0x70, 0x1c, 0x9d, 0xb4, 0xd9
            ]
        );
    }

    fn zen_main() -> std::path::PathBuf {
        fixture("home/Library/Application Support/zen/Profiles/zen12345.Default (release)")
    }

    #[test]
    fn zen_reads_logins_db_and_adds_only_what_logins_json_alone_has() {
        let rows = logins(&zen_main(), "").unwrap();
        assert_eq!(
            rows.iter().map(|c| c.password.as_str()).collect::<Vec<_>>(),
            vec!["workspace pass", "local edit", "from sync", "only in json"]
        );
        assert_eq!(rows[0].username, "zen@example.com");
        assert_eq!(rows[0].url, "https://zen.example");
        assert!(!rows.iter().any(|c| c.password.as_str() == "deleted"));
        assert!(
            !rows
                .iter()
                .any(|c| c.password.as_str() == "stale json copy")
        );
    }

    #[test]
    fn an_unreadable_logins_json_keeps_the_logins_db_results() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["key4.db", "logins.db"] {
            std::fs::copy(zen_main().join(name), dir.path().join(name)).unwrap();
        }
        std::fs::write(dir.path().join("logins.json"), "{").unwrap();
        assert_eq!(
            logins(dir.path(), "")
                .unwrap()
                .iter()
                .map(|c| c.password.as_str())
                .collect::<Vec<_>>(),
            vec!["workspace pass", "local edit", "from sync"]
        );
    }

    fn without_the_logins_db_key() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(
            profile("abcd1234.default-release").join("key4.db"),
            dir.path().join("key4.db"),
        )
        .unwrap();
        dir
    }

    fn empty_logins_db(dir: &Path) {
        crate::sqlite::write_database(
            &dir.join("logins.db"),
            "CREATE TABLE loginsL (guid TEXT, origin TEXT, httpRealm TEXT, formActionOrigin TEXT, \
             timesUsed INTEGER, timeCreated INTEGER, timeLastUsed INTEGER, secFields TEXT, \
             is_deleted INTEGER);",
        );
    }

    #[test]
    fn an_empty_logins_db_needs_no_key_alone_or_beside_an_empty_logins_json() {
        let dir = without_the_logins_db_key();
        empty_logins_db(dir.path());
        assert!(logins(dir.path(), "").unwrap().is_empty());
        std::fs::write(dir.path().join("logins.json"), r#"{"logins":[]}"#).unwrap();
        assert!(logins(dir.path(), "").unwrap().is_empty());
        std::fs::remove_file(dir.path().join("key4.db")).unwrap();
        assert!(logins(dir.path(), "").unwrap().is_empty());
    }

    #[test]
    fn a_logins_json_with_only_firefox_account_entries_needs_no_key() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("logins.json"),
            r#"{"logins":[{"hostname":"chrome://FirefoxAccounts","encryptedUsername":"x","encryptedPassword":"y"}]}"#,
        )
        .unwrap();
        assert!(logins(dir.path(), "").unwrap().is_empty());
    }

    #[test]
    fn logins_db_asks_for_its_key_once_and_only_when_a_row_needs_it() {
        let asked = std::cell::Cell::new(0);
        let key4 = zen_main().join("key4.db");
        let found = logins_database(&zen_main().join("logins.db"), || {
            asked.set(asked.get() + 1);
            master_key_for(&key4, "", Some(LOGINS_DATABASE_LABEL))
        })
        .unwrap();
        assert_eq!(asked.get(), 1);
        assert!(!found.credentials.is_empty());
        let dir = tempfile::tempdir().unwrap();
        empty_logins_db(dir.path());
        let none = logins_database(&dir.path().join("logins.db"), || {
            asked.set(asked.get() + 1);
            Err("no key".to_owned())
        })
        .unwrap();
        assert_eq!(asked.get(), 1);
        assert!(none.credentials.is_empty());
    }

    #[test]
    fn a_logins_db_without_a_logins_table_holds_no_logins() {
        let dir = tempfile::tempdir().unwrap();
        crate::sqlite::write_database(
            &dir.path().join("logins.db"),
            "CREATE TABLE meta (key TEXT, value TEXT);",
        );
        std::fs::write(dir.path().join("logins.json"), r#"{"logins":[]}"#).unwrap();
        assert!(logins(dir.path(), "").unwrap().is_empty());
    }

    #[test]
    fn a_corrupt_logins_db_fails_instead_of_reading_empty() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("logins.db"), vec![0x5a; 4096]).unwrap();
        assert!(logins(dir.path(), "").is_err());
        std::fs::write(dir.path().join("logins.json"), r#"{"logins":[]}"#).unwrap();
        assert!(logins(dir.path(), "").is_err());
    }

    #[test]
    fn a_logins_db_without_its_key_still_fails_beside_an_empty_logins_json() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(zen_main().join("logins.db"), dir.path().join("logins.db")).unwrap();
        std::fs::write(dir.path().join("logins.json"), r#"{"logins":[]}"#).unwrap();
        assert_eq!(
            logins(dir.path(), "").err().as_deref(),
            Some("This profile has no key4.db")
        );
    }

    #[test]
    fn a_logins_db_with_logins_still_needs_its_key() {
        let dir = without_the_logins_db_key();
        std::fs::copy(zen_main().join("logins.db"), dir.path().join("logins.db")).unwrap();
        assert_eq!(
            logins(dir.path(), "").err().as_deref(),
            Some("key4.db has no key for logins.db")
        );
        std::fs::write(dir.path().join("logins.json"), "{").unwrap();
        assert_eq!(
            logins(dir.path(), "").err().as_deref(),
            Some("logins.json is malformed")
        );
    }

    #[test]
    fn jwe_rejects_tampering_and_other_algorithms() {
        let key = [7u8; 32];
        assert!(decrypt_jwe("a.b.c.d.e", &key).is_none());
        assert!(
            decrypt_jwe(
                "eyJhbGciOiJSU0EtT0FFUCJ9..AAAAAAAAAAAAAAAA.AA.AAAAAAAAAAAAAAAAAAAAAA",
                &key
            )
            .is_none()
        );
    }
}
