use std::ffi::OsStr;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE, STILL_ACTIVE,
};
use windows_sys::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_X500_NAME_STR, CertGetNameStringW,
    CertNameToStrW, X509_ASN_ENCODING,
};
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, OPEN_EXISTING,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

use crate::control_peer::{
    ControlPeer, PeerToken, Signer, acts_for_others, plain, started_of, token_for,
};

const UNHASHED_PEERS: &str = "control_windows_peer_unhashed";
const READ_CHUNK: usize = 64 * 1024;
const EXECUTABLE_HASH_LIMIT: u64 = 512 * 1024 * 1024;
const PUBLISHER_LIMIT: usize = 256;

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn open_process(pid: u32) -> Option<ProcessHandle> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!handle.is_null()).then_some(ProcessHandle(handle))
}

fn process_alive(handle: HANDLE) -> bool {
    let mut exit_code = 0u32;
    unsafe { GetExitCodeProcess(handle, &mut exit_code) != 0 && exit_code == STILL_ACTIVE as u32 }
}

fn process_creation_time(handle: HANDLE) -> Option<u64> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let ok = unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
    (ok != 0)
        .then_some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn process_image_path(handle: HANDLE) -> Option<String> {
    let mut buffer = vec![0u16; 32 * 1024];
    let mut length = buffer.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut length)
    };
    if ok == 0 || length == 0 || length as usize > buffer.len() {
        return None;
    }
    String::from_utf16(&buffer[..length as usize]).ok()
}

#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "Win32 pipe handle is an opaque kernel handle, not a pointer"
)]
pub fn peer_token(handle: RawHandle) -> Option<PeerToken> {
    let mut pid = 0u32;
    if unsafe { GetNamedPipeClientProcessId(handle, &mut pid) } == 0
        || pid == 0
        || pid > i32::MAX as u32
    {
        ardia_telemetry::counts::count("cli_socket_peer_lookup_failures");
        return None;
    }
    let process = open_process(pid)?;
    if !process_alive(process.0) {
        return None;
    }
    let created = process_creation_time(process.0)?;
    token_for(0, 0, pid as i32, created)
}

pub fn alive(token: &PeerToken) -> bool {
    let Ok(pid) = u32::try_from(token.pid()) else {
        return false;
    };
    let Some(process) = open_process(pid) else {
        return false;
    };
    process_alive(process.0)
        && process_creation_time(process.0).is_some_and(|created| created == started_of(token))
}

fn wide_null(text: &str) -> Vec<u16> {
    OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn open_no_write_share(path: &str) -> Option<std::fs::File> {
    let wide = wide_null(path);
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let owned = unsafe { OwnedHandle::from_raw_handle(handle) };
    Some(std::fs::File::from(owned))
}

fn file_identifier(path: &str) -> Option<String> {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .map(|name| name.to_ascii_lowercase())
}

fn hash_file(file: &mut std::fs::File, limit: u64) -> Option<String> {
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; READ_CHUNK];
    let mut read = 0u64;
    loop {
        let got = match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(got) => got,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        read += got as u64;
        if read > meta.len() {
            return None;
        }
        hasher.update(&chunk[..got]);
    }
    (read == meta.len()).then(|| format!("{:x}", hasher.finalize()))
}

struct TrustStateGuard {
    action: windows_sys::core::GUID,
    data: WINTRUST_DATA,
}

impl Drop for TrustStateGuard {
    fn drop(&mut self) {
        if !self.data.hWVTStateData.is_null() {
            self.data.dwStateAction = WTD_STATEACTION_CLOSE;
            unsafe {
                WinVerifyTrust(
                    INVALID_HANDLE_VALUE,
                    &mut self.action,
                    (&mut self.data as *mut WINTRUST_DATA).cast(),
                );
            }
        }
    }
}

fn cert_simple_name(cert: *const CERT_CONTEXT) -> Option<String> {
    let len = unsafe {
        CertGetNameStringW(
            cert,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            null(),
            null_mut(),
            0,
        )
    };
    if len <= 1 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let written = unsafe {
        CertGetNameStringW(
            cert,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            null(),
            buf.as_mut_ptr(),
            len,
        )
    };
    if written <= 1 {
        return None;
    }
    let text = String::from_utf16(&buf[..(written as usize - 1)]).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn cert_subject_x500(cert: *const CERT_CONTEXT) -> Option<String> {
    let info = unsafe { (*cert).pCertInfo };
    if info.is_null() {
        return None;
    }
    let subject = unsafe { &(*info).Subject };
    let len = unsafe {
        CertNameToStrW(
            X509_ASN_ENCODING,
            subject,
            CERT_X500_NAME_STR,
            null_mut(),
            0,
        )
    };
    if len <= 1 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let written = unsafe {
        CertNameToStrW(
            X509_ASN_ENCODING,
            subject,
            CERT_X500_NAME_STR,
            buf.as_mut_ptr(),
            len,
        )
    };
    if written <= 1 {
        return None;
    }
    let text = String::from_utf16(&buf[..(written as usize - 1)]).ok()?;
    let normalized = plain(text.trim(), PUBLISHER_LIMIT);
    (!normalized.is_empty()).then_some(normalized)
}

fn verify_authenticode(file: &std::fs::File, path: &str) -> Option<(String, Option<String>)> {
    let wide_path = wide_null(path);
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide_path.as_ptr(),
        hFile: file.as_raw_handle(),
        pgKnownSubject: null_mut(),
    };
    let mut guard = TrustStateGuard {
        action: WINTRUST_ACTION_GENERIC_VERIFY_V2,
        data: WINTRUST_DATA {
            cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
            pPolicyCallbackData: null_mut(),
            pSIPClientData: null_mut(),
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 {
                pFile: &mut file_info,
            },
            dwStateAction: WTD_STATEACTION_VERIFY,
            hWVTStateData: null_mut(),
            pwszURLReference: null_mut(),
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
            dwUIContext: 0,
            pSignatureSettings: null_mut(),
        },
    };
    let status = unsafe {
        WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut guard.action,
            (&mut guard.data as *mut WINTRUST_DATA).cast(),
        )
    };
    if status != 0 || guard.data.hWVTStateData.is_null() {
        return None;
    }
    let prov = unsafe { WTHelperProvDataFromStateData(guard.data.hWVTStateData) };
    if prov.is_null() {
        return None;
    }
    let signer = unsafe { WTHelperGetProvSignerFromChain(prov, 0, 0, 0) };
    if signer.is_null() {
        return None;
    }
    let prov_cert = unsafe { WTHelperGetProvCertFromChain(signer, 0) };
    if prov_cert.is_null() {
        return None;
    }
    let cert = unsafe { (*prov_cert).pCert };
    if cert.is_null() {
        return None;
    }
    let publisher = cert_subject_x500(cert)?;
    let developer = cert_simple_name(cert);
    Some((publisher, developer))
}

fn describe_image(pid: i32, path: String, always_hash: bool) -> ControlPeer {
    let identifier = file_identifier(&path);
    let Some(mut file) = open_no_write_share(&path) else {
        if !always_hash && !acts_for_others(&path) {
            ardia_telemetry::counts::count(UNHASHED_PEERS);
        }
        return ControlPeer {
            path: Some(path),
            identifier,
            ..ControlPeer::unknown(pid)
        };
    };
    let signed = verify_authenticode(&file, &path);
    let (signer, developer) = match signed {
        Some((publisher, developer)) => (Signer::Publisher(publisher), developer),
        None => (Signer::Other, None),
    };
    let need_hash = always_hash || (matches!(signer, Signer::Other) && !acts_for_others(&path));
    let cdhash = if need_hash {
        let digest = hash_file(&mut file, EXECUTABLE_HASH_LIMIT);
        if digest.is_none() && !always_hash {
            ardia_telemetry::counts::count(UNHASHED_PEERS);
        }
        digest
    } else {
        None
    };
    ControlPeer {
        pid,
        path: Some(path),
        identifier,
        signer,
        developer,
        cdhash,
        hardened: false,
        bundle_name: None,
    }
}

pub fn resolve(token: &PeerToken) -> ControlPeer {
    let pid = token.pid();
    let Ok(raw_pid) = u32::try_from(pid) else {
        return ControlPeer::unknown(pid);
    };
    let Some(process) = open_process(raw_pid) else {
        return ControlPeer::unknown(pid);
    };
    if !process_alive(process.0) || process_creation_time(process.0) != Some(started_of(token)) {
        return ControlPeer::unknown(pid);
    }
    let Some(path) = process_image_path(process.0) else {
        return ControlPeer::unknown(pid);
    };
    let peer = describe_image(pid, path, false);
    if !alive(token) {
        return ControlPeer::unknown(pid);
    }
    peer
}

pub fn resolve_self() -> ControlPeer {
    static OWN_CODE: OnceLock<ControlPeer> = OnceLock::new();
    OWN_CODE
        .get_or_init(|| {
            let pid = std::process::id() as i32;
            let Some(path) = process_image_path(unsafe { GetCurrentProcess() }) else {
                return ControlPeer::unknown(pid);
            };
            describe_image(pid, path, true)
        })
        .clone()
}

pub(crate) fn own_executable() -> Option<&'static std::path::Path> {
    None
}

pub fn signed_for_distribution() -> bool {
    matches!(resolve_self().signer, Signer::Publisher(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_self_identifies_current_executable_with_hash() {
        let me = resolve_self();
        assert_eq!(me.pid, std::process::id() as i32);
        assert!(me.path.as_deref().is_some_and(|p| !p.is_empty()));
        assert!(me.identifier.as_deref().is_some_and(|id| !id.is_empty()));
        assert!(me.cdhash.as_deref().is_some_and(|h| h.len() == 64));
        assert!(me.same_code_as(&me));
    }

    #[test]
    fn alive_rejects_mismatched_creation_time_for_same_pid() {
        let pid = std::process::id();
        let process = open_process(pid).expect("open self");
        let created = process_creation_time(process.0).expect("creation time");
        let valid = token_for(0, 0, pid as i32, created).expect("token");
        assert!(alive(&valid));
        let reused = token_for(0, 0, pid as i32, created.wrapping_add(1)).expect("reused token");
        assert!(!alive(&reused));
        let resolved_reused = resolve(&reused);
        assert_eq!(resolved_reused, ControlPeer::unknown(pid as i32));
    }

    #[test]
    fn open_no_write_share_blocks_concurrent_writers_and_hashes_content() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sample.bin");
        std::fs::write(&path, b"ardia-windows-peer").expect("write");
        let path_str = path.to_str().expect("utf8 path");
        let mut opened = open_no_write_share(path_str).expect("open no write share");
        let write_attempt = std::fs::OpenOptions::new().write(true).open(&path);
        assert!(write_attempt.is_err(), "write share must be denied");
        let digest = hash_file(&mut opened, EXECUTABLE_HASH_LIMIT).expect("sha256");
        let expected = format!("{:x}", Sha256::digest(b"ardia-windows-peer"));
        assert_eq!(digest, expected);
    }
}
