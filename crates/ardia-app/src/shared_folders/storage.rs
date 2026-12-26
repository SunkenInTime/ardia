use super::*;

fn identity_value(identity: &Identity) -> Value {
    json!({"device": identity.device, "inode": identity.inode})
}

fn base_value(base: &[BaseEntry]) -> Value {
    serde_json::to_value(base).unwrap_or(Value::Array(Vec::new()))
}

fn valid_doc(bytes: &[u8]) -> bool {
    let Ok(doc) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let Some(obj) = doc.as_object() else {
        return false;
    };
    obj.get("version")
        .and_then(Value::as_u64)
        .is_some_and(|v| v > DOC_VERSION)
        || obj.get("folders").is_some_and(Value::is_object)
}

pub fn load_folders(data_dir: &Path) -> std::io::Result<HashMap<(String, String), Folder>> {
    use std::io::{Error, ErrorKind};
    let path = data_dir.join(DOC);
    match std::fs::File::open(&path) {
        Ok(file) => {
            if file.metadata()?.len() > MAX_DOC_BYTES {
                return Err(Error::new(
                    ErrorKind::InvalidData,
                    "shared folders list exceeds size limit",
                ));
            }
        }
        Err(error) if error.kind() == ErrorKind::PermissionDenied => return Err(error),
        Err(_) => {}
    }
    let recovered = crate::state_files::read_recovering(
        &path,
        MAX_DOC_BYTES,
        valid_doc,
        crate::state_files::Restore::NowUnderCallersLock,
    )?;
    let doc: Value = match recovered.bytes {
        Some(bytes) => serde_json::from_slice(&bytes)?,
        None if recovered.primary_broken => {
            return Err(Error::new(ErrorKind::InvalidData, "it is damaged"));
        }
        None => return Ok(HashMap::new()),
    };
    if doc
        .get("version")
        .and_then(Value::as_u64)
        .is_some_and(|v| v > DOC_VERSION)
    {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "a newer version of Ardia wrote it",
        ));
    }
    let mut out = HashMap::new();
    for (profile, by_key) in doc
        .get("folders")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        for (key, f) in by_key.as_object().into_iter().flatten() {
            let Some(path) = f
                .get("path")
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty())
            else {
                continue;
            };
            let Some(base) = f.get("base").and_then(Value::as_array) else {
                continue;
            };
            let identity = f.get("identity").and_then(|i| {
                Some(Identity {
                    device: i.get("device")?.as_i64()?,
                    inode: i.get("inode")?.as_i64()?,
                })
            });
            out.insert(
                (profile.clone(), key.clone()),
                Folder {
                    path: path.to_owned(),
                    base: sf::clean_base(base),
                    added_at: f.get("addedAt").and_then(Value::as_i64).unwrap_or(0),
                    identity,
                },
            );
        }
    }
    Ok(out)
}

pub fn save_folders(
    data_dir: &Path,
    folders: &HashMap<(String, String), Folder>,
    store: Option<&BrowserStore>,
) -> std::io::Result<()> {
    let mut by_profile: std::collections::BTreeMap<String, Map<String, Value>> =
        std::collections::BTreeMap::new();
    for ((profile, key), f) in folders {
        let mut entry = Map::new();
        entry.insert("path".into(), f.path.clone().into());
        entry.insert("base".into(), base_value(&f.base));
        entry.insert("addedAt".into(), f.added_at.into());
        if let Some(identity) = &f.identity {
            entry.insert("identity".into(), identity_value(identity));
        }
        by_profile
            .entry(profile.clone())
            .or_default()
            .insert(key.clone(), Value::Object(entry));
    }
    let folders: Map<String, Value> = by_profile
        .into_iter()
        .map(|(k, v)| (k, Value::Object(v)))
        .collect();
    let text = json!({"folders": folders, "version": DOC_VERSION}).to_string();
    if text.len() as u64 > MAX_DOC_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "shared folders list exceeds size limit",
        ));
    }
    let target = data_dir.join(DOC);
    let replace = || {
        ardia_fs::durable::replace(
            &target,
            text.as_bytes(),
            ardia_fs::durable::Options::keeping_backup(valid_doc),
        )
    };
    match store {
        Some(store) => store.write_fenced(replace),
        None => replace(),
    }
}

pub(super) fn icloud_drive() -> PathBuf {
    crate::sync_engine::vault::icloud_drive(
        &std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default(),
    )
}

pub fn folder_label(path: &str) -> String {
    let drive = icloud_drive().to_string_lossy().into_owned();
    match path.strip_prefix(&format!("{drive}/")) {
        Some(rest) => std::iter::once("iCloud Drive")
            .chain(rest.split('/'))
            .collect::<Vec<_>>()
            .join(" › "),
        None => path.to_owned(),
    }
}

pub fn status_text(state: &SharedFolderState, path: &str) -> String {
    match state {
        SharedFolderState::Syncing => "Syncing…".to_owned(),
        SharedFolderState::Waiting(1) => "Waiting for 1 link to download".to_owned(),
        SharedFolderState::Waiting(n) => format!("Waiting for {n} links to download"),
        SharedFolderState::Missing => format!(
            "Can’t find the folder in {}",
            folder_label(
                &Path::new(path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
            )
        ),
        SharedFolderState::Error(e) => format!("Can’t sync: {e}"),
        SharedFolderState::Paused => "Syncs when this profile is open".to_owned(),
        SharedFolderState::Synced => format!("Synced with {}", folder_label(path)),
    }
}
