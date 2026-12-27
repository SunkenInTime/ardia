use std::io::Read;
use std::path::Path;

use crate::fs_modes::OpenFlags;

use serde_json::Value;

use super::manifest::{MAX_MANIFEST_BYTES, ManifestV3};

pub fn permissions(path: &Path, crx: bool) -> Result<Vec<String>, String> {
    let text = if crx {
        let mut bytes = Vec::new();
        let file = std::fs::OpenOptions::new()
            .read(true)
            .open_flags(crate::fs_modes::NO_WAIT | crate::fs_modes::NO_FOLLOW)
            .open(path)
            .map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() || metadata.len() > super::staging::MAX_STAGE_BYTES {
            return Err("the extension package must be a bounded regular file".into());
        }
        file.take(super::staging::MAX_STAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > super::staging::MAX_STAGE_BYTES {
            return Err("the extension package is too large".into());
        }
        super::crx::id_from_bytes(&bytes)?;
        let length = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let archive = crate::import_readers::zip::Archive::open(&bytes[12 + length..])?;
        let entries: Vec<_> = archive
            .entries
            .iter()
            .filter(|entry| entry.name == "manifest.json")
            .collect();
        if entries.len() != 1 || entries[0].size as u64 > MAX_MANIFEST_BYTES {
            return Err("the package needs one bounded manifest.json".into());
        }
        String::from_utf8(archive.extract(entries[0])?).map_err(|error| error.to_string())?
    } else {
        super::staging::read_plugin_file(path, "manifest.json", MAX_MANIFEST_BYTES)?
    };
    let doc: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    if !doc.is_object() {
        return Err("extension manifest.json must be an object".into());
    }
    let mut out = Vec::new();
    let mut collect = |value: Option<&Value>, key: &str| -> Result<(), String> {
        if let Some(value) = value {
            let values = value
                .as_array()
                .ok_or_else(|| format!("{key} must be a list"))?;
            for value in values {
                let text = value
                    .as_str()
                    .filter(|text| !text.chars().any(char::is_control))
                    .ok_or_else(|| format!("{key} must hold text without control characters"))?;
                out.push(format!("{key}: {text}"));
            }
        }
        Ok(())
    };
    for key in [
        "permissions",
        "host_permissions",
        "optional_permissions",
        "optional_host_permissions",
    ] {
        collect(doc.get(key), key)?;
    }
    if let Some(scripts) = doc.get("content_scripts") {
        for script in scripts.as_array().ok_or("content_scripts must be a list")? {
            collect(script.get("matches"), "content_scripts.matches")?;
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

pub fn load(dir: &Path, manifest: &mut ManifestV3) -> Result<(), String> {
    for extension in &mut manifest.contributions.extensions {
        let file = super::staging::plugin_file(dir, &extension.path)?;
        extension.stored_as = file.stored_as;
        extension.permissions = permissions(&file.path, extension.crx)
            .map_err(|problem| format!("{}: {problem}", extension.name))?;
    }
    Ok(())
}
