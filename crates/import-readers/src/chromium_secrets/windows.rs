use std::path::Path;

use zeroize::Zeroizing;

use super::{Key, MAX_LOCAL_STATE_BYTES, encrypted_key_in, local_state_file, local_state_key};

pub(super) fn dpapi_open(value: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    crate::dpapi::unprotect(value, None)
}

fn local_state_aes_key(user_data: Option<&Path>) -> Result<Key, String> {
    let file = user_data
        .and_then(local_state_file)
        .ok_or("The browser's Local State isn't there")?;
    let bytes = crate::read_regular(&file, MAX_LOCAL_STATE_BYTES)
        .map_err(|_| "The browser's Local State can't be read".to_owned())?;
    let sealed = encrypted_key_in(&bytes)?;
    let raw = crate::dpapi::unprotect(&sealed, None)
        .ok_or("Windows didn't open the browser's encryption key for this user")?;
    local_state_key(&raw)
        .ok_or_else(|| "The browser's encryption key has the wrong size".to_owned())
}

pub fn unlock(_browser: &str, user_data: Option<&Path>) -> Result<Key, String> {
    Ok(local_state_aes_key(user_data).unwrap_or_else(|problem| {
        log::warn!("[import] {problem}; only values sealed by DPAPI alone can be read");
        Key::LocalState(None)
    }))
}
