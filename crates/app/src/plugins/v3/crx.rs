use std::io::Read as _;
use std::path::Path;

use base64::Engine as _;
use sha2::{Digest as _, Sha256};

#[cfg_attr(unix, path = "crx/unix.rs")]
#[cfg_attr(windows, path = "crx/windows.rs")]
mod platform;

pub use platform::install_path_bytes;

pub const MAGIC: &[u8; 4] = b"Cr24";
pub const VERSION: u32 = 3;
pub const MAX_HEADER_BYTES: u32 = 256 * 1024;
pub const SIGNED_HEADER_DATA: u64 = 10000;
pub const CRX_ID: u64 = 1;
pub const ID_BYTES: usize = 16;

fn varint(bytes: &[u8], at: &mut usize) -> Result<u64, String> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes
            .get(*at)
            .ok_or("the package header ends inside a number")?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("the package header has an overlong number".into())
}

fn field(bytes: &[u8], wanted: u64) -> Result<Option<&[u8]>, String> {
    let mut at = 0;
    let mut found = None;
    while at < bytes.len() {
        let key = varint(bytes, &mut at)?;
        let (number, wire) = (key >> 3, key & 7);
        match wire {
            0 => {
                varint(bytes, &mut at)?;
            }
            1 => at = at.checked_add(8).ok_or("the package header is malformed")?,
            5 => at = at.checked_add(4).ok_or("the package header is malformed")?,
            2 => {
                let length = usize::try_from(varint(bytes, &mut at)?)
                    .map_err(|_| "the package header is malformed".to_owned())?;
                let end = at
                    .checked_add(length)
                    .filter(|end| *end <= bytes.len())
                    .ok_or("the package header is cut short")?;
                if number == wanted {
                    found = Some(&bytes[at..end]);
                }
                at = end;
            }
            _ => return Err("the package header is malformed".into()),
        }
        if at > bytes.len() {
            return Err("the package header is cut short".into());
        }
    }
    Ok(found)
}

pub fn encode_id(raw: &[u8]) -> String {
    raw.iter()
        .flat_map(|byte| [byte >> 4, byte & 15])
        .map(|nibble| char::from(b'a' + nibble))
        .collect()
}

pub fn id_from_header(header: &[u8]) -> Result<String, String> {
    let signed = field(header, SIGNED_HEADER_DATA)?
        .ok_or("the package has no signed header, so its extension id is unknown")?;
    let raw = field(signed, CRX_ID)?
        .filter(|raw| raw.len() == ID_BYTES)
        .ok_or("the package's signed header has no extension id")?;
    Ok(encode_id(raw))
}

pub fn id_from_bytes(bytes: &[u8]) -> Result<String, String> {
    let fixed = bytes
        .get(..12)
        .ok_or("the file is too short to be a .crx package")?;
    if &fixed[..4] != MAGIC {
        return Err("the file isn't a .crx package".into());
    }
    let version = u32::from_le_bytes([fixed[4], fixed[5], fixed[6], fixed[7]]);
    if version != VERSION {
        return Err(format!(
            "only CRX version {VERSION} packages are supported, not version {version}"
        ));
    }
    let length = u32::from_le_bytes([fixed[8], fixed[9], fixed[10], fixed[11]]);
    if length > MAX_HEADER_BYTES {
        return Err("the package header is too large".into());
    }
    let header = bytes
        .get(12..12 + length as usize)
        .ok_or("the package header is cut short")?;
    id_from_header(header)
}

pub fn id_from_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut fixed = [0u8; 12];
    file.read_exact(&mut fixed)
        .map_err(|_| "the file is too short to be a .crx package".to_owned())?;
    let length = u32::from_le_bytes([fixed[8], fixed[9], fixed[10], fixed[11]]);
    if &fixed[..4] != MAGIC || length > MAX_HEADER_BYTES {
        return id_from_bytes(&fixed);
    }
    let mut bytes = fixed.to_vec();
    bytes.resize(12 + length as usize, 0);
    file.read_exact(&mut bytes[12..])
        .map_err(|_| "the package header is cut short".to_owned())?;
    id_from_bytes(&bytes)
}

pub fn id_from_manifest_key(dir: &Path) -> Result<Option<String>, String> {
    let manifest_path = dir.join("manifest.json");
    let raw = match std::fs::read_to_string(&manifest_path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let parsed: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|error| format!("manifest.json isn't valid: {error}"))?;
    let Some(key) = parsed.get("key").and_then(serde_json::Value::as_str) else {
        return Ok(None);
    };
    let cleaned: String = key
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("-----"))
        .flat_map(str::chars)
        .filter(|ch| !ch.is_ascii_whitespace())
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(cleaned)
        .map_err(|_| "the extension manifest key isn't valid base64".to_owned())?;
    if der.is_empty() {
        return Err("the extension manifest key is empty".into());
    }
    let digest = Sha256::digest(&der);
    Ok(Some(encode_id(&digest[..ID_BYTES])))
}

pub fn id_for_path(path: &Path) -> Result<String, String> {
    let digest = Sha256::digest(install_path_bytes(path)?);
    Ok(encode_id(&digest[..ID_BYTES]))
}

pub fn unpacked_id(dir: &Path, installed_at: &Path) -> Result<String, String> {
    match id_from_manifest_key(dir)? {
        Some(id) => Ok(id),
        None => id_for_path(installed_at),
    }
}

#[cfg(test)]
pub fn package(raw_id: &[u8; ID_BYTES], body: &[u8]) -> Vec<u8> {
    let length = |out: &mut Vec<u8>, mut value: usize| loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    };
    let mut signed = vec![0x0a, ID_BYTES as u8];
    signed.extend_from_slice(raw_id);
    let mut header = vec![0x12, 3, 0x0a, 1, 0x00];
    length(&mut header, ((SIGNED_HEADER_DATA << 3) | 2) as usize);
    length(&mut header, signed.len());
    header.extend_from_slice(&signed);
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_id_comes_from_the_signed_crx3_header() {
        let raw = [
            0x01u8, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0, 1, 2, 3, 4, 5, 6, 0xff,
        ];
        let bytes = package(&raw, b"PK zip body");
        let id = id_from_bytes(&bytes).unwrap();
        assert_eq!(id, "abcdefghijklmnopaaabacadaeafagpp");
        assert_eq!(id.len(), 32);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tool.crx");
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(id_from_file(&path).unwrap(), id);

        let mut v2 = bytes.clone();
        v2[4] = 2;
        assert!(id_from_bytes(&v2).is_err());
        let mut wrong = bytes.clone();
        wrong[0] = b'X';
        assert!(id_from_bytes(&wrong).is_err());
        assert!(id_from_bytes(&bytes[..20]).is_err());
        assert!(id_from_bytes(b"crx bytes").is_err());
        let mut huge = bytes;
        huge[8..12].copy_from_slice(&(MAX_HEADER_BYTES + 1).to_le_bytes());
        assert!(id_from_bytes(&huge).is_err());
        assert!(id_from_header(&[0x12, 3, 0x0a, 1, 0x00]).is_err());
        assert!(id_from_header(&[0x82, 0xf1, 0x04, 0x03, 0x0a, 0x01, 0x00]).is_err());
        assert!(id_from_header(&[0x82, 0xf1, 0x04, 0x7f]).is_err());
        assert!(id_from_header(&[0xff; 11]).is_err());
    }
}
