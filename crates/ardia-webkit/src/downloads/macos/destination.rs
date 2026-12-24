use std::ffi::{CString, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::DirBuilderExt as _;

use super::{
    AnyObject, Cell, DESTINATIONS_CLOSED, Destination, NSString, NSURL, Path, PathBuf, Phase,
    RcBlock, RefCell, Retained, current, file_failure, give_destination, key_of, msg_send,
    park_destination, report, with_item,
};
use crate::downloads::{STAGING_PREFIX, placed_candidates, quarantine_url};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileIdentity {
    device: u64,
    inode: u64,
}

pub fn identity(path: &Path) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some(FileIdentity {
        device: meta.dev(),
        inode: meta.ino(),
    })
}

fn make_staging(target: &Path, uuid: &str) -> io::Result<PathBuf> {
    let folder = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let staging = folder.join(format!("{STAGING_PREFIX}{uuid}"));
    std::fs::DirBuilder::new().mode(0o700).create(&staging)?;
    Ok(staging)
}

pub(super) fn drop_staging(key: &str) {
    if let Some(Some(staging)) = with_item(key, |item| item.staging.take()) {
        let _ = std::fs::remove_dir_all(staging);
    }
}

fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

pub(super) fn background() -> bool {
    std::env::var("ARDIA_BACKGROUND").is_ok_and(|v| !v.is_empty() && v != "0")
}

pub(super) fn decide_destination(
    download: &AnyObject,
    response: &AnyObject,
    suggested: &str,
    handler: RcBlock<dyn Fn(*mut NSURL)>,
) {
    let Some(key) = key_of(download).filter(|_| !DESTINATIONS_CLOSED.with(Cell::get)) else {
        handler.call((std::ptr::null_mut(),));
        return;
    };
    if let Some(Some(file)) = with_item(&key, |item| item.staging_file()) {
        let _ = std::fs::remove_file(&file);
        with_item(&key, |item| item.path = file.to_string_lossy().into_owned());
        report(&key);
        handler.call((Retained::as_ptr(&file_url(&file)).cast_mut(),));
        return;
    }
    let response_name: Option<Retained<NSString>> =
        unsafe { msg_send![response, suggestedFilename] };
    let fallback_name = response_name
        .as_ref()
        .map(|n| n.to_string())
        .unwrap_or_else(|| "download".into());
    let name = crate::page_text::safe_download_name(if suggested.is_empty() {
        &fallback_name
    } else {
        suggested
    });
    let mime: Option<Retained<NSString>> = unsafe { msg_send![response, MIMEType] };
    let expected: i64 = unsafe { msg_send![response, expectedContentLength] };
    let profile = with_item(&key, |item| {
        item.mime_type = mime.map(|m| m.to_string()).unwrap_or_default();
        item.total = expected.max(0);
        item.profile.clone()
    })
    .unwrap_or_default();
    let fallback = downloads_folder();
    let reply = crate::answer::Answer::new(None, move |file: Option<PathBuf>| match file {
        Some(file) => handler.call((Retained::as_ptr(&file_url(&file)).cast_mut(),)),
        None => handler.call((std::ptr::null_mut(),)),
    });
    let accept = move |target: Option<PathBuf>, replacing: bool| {
        let done = with_item(&key, |item| item.phase.is_done()).unwrap_or(true);
        if done {
            reply.give(None);
            return;
        }
        let uuid = with_item(&key, |item| item.uuid.clone()).unwrap_or_default();
        let Some(target) = target else {
            with_item(&key, |item| item.phase = Phase::Cancelled);
            report(&key);
            reply.give(None);
            return;
        };
        let staging = match make_staging(&target, &uuid) {
            Ok(staging) => staging,
            Err(error) => {
                with_item(&key, |item| {
                    item.phase = Phase::Failed(file_failure(&error))
                });
                report(&key);
                reply.give(None);
                return;
            }
        };
        let filename = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "download".into());
        let file = staging.join(&filename);
        let replaces = replacing.then(|| identity(&target)).flatten();
        with_item(&key, |item| {
            item.final_path = Some(target.clone());
            item.replaces = replaces;
            item.staging = Some(staging.clone());
            item.filename = filename.clone();
            item.path = file.to_string_lossy().into_owned();
        });
        report(&key);
        reply.give(Some(file));
    };
    let Some(services) = current() else {
        accept(Some(fallback.join(&name)), false);
        return;
    };
    let name_for_panel = name;
    let Some(parked) = park_destination(Destination {
        accept: Box::new(accept),
        fallback,
        name: name_for_panel,
    }) else {
        return;
    };
    (services.resolve)(
        profile,
        Box::new(move |folder, ask| give_destination(parked, folder, ask)),
    );
}

fn downloads_folder() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Downloads")
}

pub(super) fn ask_where(folder: PathBuf, name: String, done: Box<dyn FnOnce(Option<PathBuf>)>) {
    unsafe {
        let panel: Retained<AnyObject> = msg_send![objc2::class!(NSSavePanel), savePanel];
        let _: () = msg_send![&*panel, setDirectoryURL: &*file_url(&folder)];
        let _: () = msg_send![&*panel, setNameFieldStringValue: &*NSString::from_str(&name)];
        let keep = panel.clone();
        let done = RefCell::new(Some(done));
        let carried = crate::counted::carried();
        let block = RcBlock::new(move |response: isize| {
            let _counting = carried.enter();
            let chosen = (response == 1)
                .then(|| {
                    let url: Option<Retained<NSURL>> = msg_send![&*keep, URL];
                    url.and_then(|u| u.path())
                        .map(|p| PathBuf::from(p.to_string()))
                })
                .flatten();
            if let Some(done) = done.borrow_mut().take() {
                done(chosen);
            }
        });
        let _: () = msg_send![&*panel, beginWithCompletionHandler: &*block];
    }
}

#[cfg(test)]
pub fn place(file: &Path, final_path: &Path, replacing: Option<FileIdentity>) -> Option<PathBuf> {
    place_checked(file, final_path, replacing, || {})
}

pub fn place_checked(
    file: &Path,
    final_path: &Path,
    replacing: Option<FileIdentity>,
    before_check: impl FnOnce(),
) -> Option<PathBuf> {
    place_result(file, final_path, replacing, before_check).ok()
}

fn place_result(
    file: &Path,
    final_path: &Path,
    replacing: Option<FileIdentity>,
    before_check: impl FnOnce(),
) -> io::Result<PathBuf> {
    before_check();
    if replacing.is_some() {
        if identity(final_path) != replacing {
            ardia_telemetry::counts::count("webkit_download_replace_targets_changed");
        } else if std::fs::rename(file, final_path).is_ok() {
            return Ok(final_path.to_path_buf());
        }
    }
    place_numbered(file, final_path)
}

pub fn settle_staged(
    staging: &Path,
    file: &Path,
    final_path: &Path,
    replacing: Option<FileIdentity>,
    before_check: impl FnOnce(),
) -> io::Result<PathBuf> {
    let placed = place_result(file, final_path, replacing, before_check);
    let _ = std::fs::remove_dir_all(staging);
    placed
}

fn place_numbered(file: &Path, final_path: &Path) -> io::Result<PathBuf> {
    place_with(file, final_path, move_to_free_name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    Landed,
    NameTaken,
    ClaimLost,
}

pub const CLAIMS_LOST_AT_MOST: usize = 3;

pub fn place_with(
    file: &Path,
    final_path: &Path,
    mut move_to: impl FnMut(&Path, &Path) -> io::Result<Moved>,
) -> io::Result<PathBuf> {
    let mut claims_lost = 0;
    for candidate in placed_candidates(final_path) {
        match move_to(file, &candidate)? {
            Moved::Landed => return Ok(candidate),
            Moved::NameTaken => {}
            Moved::ClaimLost => claims_lost += 1,
        }
        if claims_lost == CLAIMS_LOST_AT_MOST {
            return Err(io::ErrorKind::Unsupported.into());
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn move_to_free_name(file: &Path, target: &Path) -> io::Result<Moved> {
    let from = CString::new(file.as_os_str().as_bytes())?;
    let to = CString::new(target.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        return Ok(Moved::Landed);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ENOTSUP) {
        return claim_name_and_move(file, target, || {}, still_claimed);
    }
    unless_taken(error)
}

fn unless_taken(error: io::Error) -> io::Result<Moved> {
    match error.kind() {
        io::ErrorKind::AlreadyExists => Ok(Moved::NameTaken),
        _ => Err(error),
    }
}

pub fn claim_name_and_move(
    file: &Path,
    target: &Path,
    before_move: impl FnOnce(),
    still_ours: impl Fn(&std::fs::File, &Path) -> bool,
) -> io::Result<Moved> {
    let claimed = match std::fs::File::create_new(target) {
        Ok(claimed) => claimed,
        Err(error) => return unless_taken(error),
    };
    if !still_ours(&claimed, target) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    before_move();
    if !still_ours(&claimed, target) {
        return Ok(Moved::ClaimLost);
    }
    if let Err(error) = std::fs::rename(file, target) {
        if still_ours(&claimed, target) {
            let _ = std::fs::remove_file(target);
        }
        return Err(error);
    }
    Ok(Moved::Landed)
}

pub fn still_claimed(claimed: &std::fs::File, target: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let (Ok(ours), Ok(there)) = (claimed.metadata(), std::fs::symlink_metadata(target)) else {
        return false;
    };
    there.is_file() && there.len() == 0 && (ours.dev(), ours.ino()) == (there.dev(), there.ino())
}

pub fn mark_downloaded(file: &Path, source: &str, referrer: Option<&str>, private: bool) {
    let origins: Vec<String> = if private {
        Vec::new()
    } else {
        [Some(source), referrer]
            .into_iter()
            .flatten()
            .filter_map(quarantine_url)
            .collect()
    };
    unsafe {
        let properties: Retained<AnyObject> =
            msg_send![objc2::class!(NSMutableDictionary), dictionary];
        let set = |key: &str, value: &AnyObject| {
            let _: () =
                msg_send![&*properties, setObject: value, forKey: &*NSString::from_str(key)];
        };
        let bundle: Retained<AnyObject> = msg_send![objc2::class!(NSBundle), mainBundle];
        let name: Option<Retained<NSString>> = msg_send![
            &*bundle,
            objectForInfoDictionaryKey: &*NSString::from_str("CFBundleName")
        ];
        let name = name.unwrap_or_else(|| NSString::from_str("Ardia"));
        set("LSQuarantineAgentName", &name);
        set(
            "LSQuarantineType",
            &NSString::from_str("LSQuarantineTypeWebDownload"),
        );
        let now: Retained<AnyObject> = msg_send![objc2::class!(NSDate), date];
        set("LSQuarantineTimeStamp", &now);
        let identifier: Option<Retained<NSString>> = msg_send![&*bundle, bundleIdentifier];
        if let Some(identifier) = identifier {
            set("LSQuarantineAgentBundleIdentifier", &identifier);
        }
        if let Some(first) = origins
            .first()
            .and_then(|o| NSURL::URLWithString(&NSString::from_str(o)))
        {
            set("LSQuarantineDataURL", &first);
        }
        if let Some(second) = origins
            .get(1)
            .and_then(|o| NSURL::URLWithString(&NSString::from_str(o)))
        {
            set("LSQuarantineOriginURL", &second);
        }
        let url = file_url(file);
        let ok: bool = msg_send![
            &*url,
            setResourceValue: &*properties,
            forKey: &*NSString::from_str("NSURLQuarantinePropertiesKey"),
            error: std::ptr::null_mut::<*mut AnyObject>()
        ];
        if !ok {
            log::info!("[webkit] quarantine not set on a download");
        }
        if origins.is_empty() {
            return;
        }
        let list: Retained<AnyObject> = msg_send![objc2::class!(NSMutableArray), array];
        for origin in &origins {
            let _: () = msg_send![&*list, addObject: &*NSString::from_str(origin)];
        }
        let data: Option<Retained<AnyObject>> = msg_send![
            objc2::class!(NSPropertyListSerialization),
            dataWithPropertyList: &*list,
            format: 200usize,
            options: 0usize,
            error: std::ptr::null_mut::<*mut AnyObject>()
        ];
        let Some(data) = data else {
            return;
        };
        let bytes: *const c_void = msg_send![&*data, bytes];
        let length: usize = msg_send![&*data, length];
        let (Ok(path), Ok(name)) = (
            CString::new(file.as_os_str().as_bytes()),
            CString::new("com.apple.metadata:kMDItemWhereFroms"),
        ) else {
            return;
        };
        libc::setxattr(
            path.as_ptr(),
            name.as_ptr(),
            bytes,
            length,
            0,
            libc::XATTR_NOFOLLOW,
        );
    }
}
