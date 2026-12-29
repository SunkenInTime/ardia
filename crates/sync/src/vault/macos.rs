use super::Ubiquity;
use super::requests::Requests;
use objc2::msg_send;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSFileManager, NSString, NSURL};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(super) fn replacement_folder(text: &str) -> Option<PathBuf> {
    const ITEM_REPLACEMENT_DIRECTORY: usize = 99;
    const USER_DOMAIN_MASK: usize = 1;
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(text));
        let manager = NSFileManager::defaultManager();
        let mut problem: *mut objc2_foundation::NSError = std::ptr::null_mut();
        let found: Option<Retained<NSURL>> = unsafe {
            msg_send![&*manager, URLForDirectory: ITEM_REPLACEMENT_DIRECTORY, inDomain: USER_DOMAIN_MASK, appropriateForURL: &*url, create: true, error: &mut problem]
        };
        found
            .and_then(|url| url.path())
            .map(|path| PathBuf::from(path.to_string()))
    })
}

#[derive(Default)]
pub struct ICloudFolders {
    requests: Requests,
}

impl Ubiquity for ICloudFolders {
    fn downloading(&self, path: &Path) -> bool {
        let waits = waits_for_download(path);
        if !waits {
            self.requests.arrived(path);
        }
        waits
    }

    fn start_download(&self, path: &Path) {
        self.requests
            .ask(path, Instant::now(), || request_download(path));
    }
}

fn waits_for_download(path: &Path) -> bool {
    autoreleasepool(|_| {
        let Some(text) = path.to_str() else {
            return false;
        };
        let url = NSURL::fileURLWithPath(&NSString::from_str(text));
        let ubiquitous = resource(&url, "NSURLIsUbiquitousItemKey")
            .and_then(|v| v.downcast::<objc2_foundation::NSNumber>().ok())
            .is_some_and(|n| n.boolValue());
        if !ubiquitous {
            return false;
        }
        let status = resource(&url, "NSURLUbiquitousItemDownloadingStatusKey")
            .and_then(|v| v.downcast::<NSString>().ok())
            .map(|s| s.to_string());
        status.is_some_and(|s| s != "NSURLUbiquitousItemDownloadingStatusCurrent")
    })
}

fn request_download(path: &Path) -> bool {
    autoreleasepool(|_| {
        let Some(text) = path.to_str() else {
            return false;
        };
        let url = NSURL::fileURLWithPath(&NSString::from_str(text));
        let manager = NSFileManager::defaultManager();
        let mut problem: *mut objc2_foundation::NSError = std::ptr::null_mut();
        unsafe {
            msg_send![&*manager, startDownloadingUbiquitousItemAtURL: &*url, error: &mut problem]
        }
    })
}

fn resource(url: &NSURL, key: &str) -> Option<Retained<AnyObject>> {
    let key = NSString::from_str(key);
    let mut value: *mut AnyObject = std::ptr::null_mut();
    let mut problem: *mut objc2_foundation::NSError = std::ptr::null_mut();
    let ok: bool =
        unsafe { msg_send![url, getResourceValue: &mut value, forKey: &*key, error: &mut problem] };
    if !ok || value.is_null() {
        return None;
    }
    unsafe { Retained::retain(value) }
}
