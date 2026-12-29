use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HLOCAL, LocalFree};
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use zeroize::{Zeroize, Zeroizing};

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn protect(plain: &[u8], entropy: Option<&[u8]>, description: &str) -> Result<Vec<u8>, String> {
    let input = blob(plain);
    let entropy = entropy.map(blob);
    let description = wide(description);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let sealed = unsafe {
        CryptProtectData(
            &input,
            description.as_ptr(),
            entropy
                .as_ref()
                .map_or(null(), |e| e as *const CRYPT_INTEGER_BLOB),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if sealed == 0 || output.pbData.is_null() {
        return Err(format!(
            "Windows couldn't protect the secret: {}",
            std::io::Error::last_os_error()
        ));
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe { LocalFree(output.pbData as HLOCAL) };
    Ok(bytes)
}

pub fn unprotect(sealed: &[u8], entropy: Option<&[u8]>) -> Option<Zeroizing<Vec<u8>>> {
    if sealed.is_empty() || sealed.len() > u32::MAX as usize {
        return None;
    }
    let input = blob(sealed);
    let entropy = entropy.map(blob);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let opened = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            entropy
                .as_ref()
                .map_or(null(), |e| e as *const CRYPT_INTEGER_BLOB),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if opened == 0 || output.pbData.is_null() {
        return None;
    }
    let plain = unsafe { std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize) };
    let copy = Zeroizing::new(plain.to_vec());
    plain.zeroize();
    unsafe { LocalFree(output.pbData as HLOCAL) };
    Some(copy)
}
