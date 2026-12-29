use std::ptr;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};

use super::native::pump_until;

const LISTED_WITHIN: u64 = 30;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut AnyObject;
}

fn layer_now(window: &AnyObject) -> Result<Option<i64>, String> {
    unsafe {
        let _: () = msg_send![class!(CATransaction), flush];
        let number: isize = msg_send![window, windowNumber];
        let id = u32::try_from(number).map_err(|_| format!("its number is {number}"))?;
        let list = CGWindowListCopyWindowInfo(1 << 3, id);
        if list.is_null() {
            return Err("the window server gave no list".into());
        }
        let count: usize = msg_send![list, count];
        let layer = if count == 0 {
            Ok(None)
        } else {
            let info: *mut AnyObject = msg_send![list, objectAtIndex: 0usize];
            let key: Retained<AnyObject> =
                msg_send![class!(NSString), stringWithUTF8String: c"kCGWindowLayer".as_ptr()];
            let value: *mut AnyObject = msg_send![info, objectForKey: &*key];
            if value.is_null() {
                Err(format!(
                    "the window server lists window {number} without a layer"
                ))
            } else {
                let layer: i64 = msg_send![value, longLongValue];
                Ok(Some(layer))
            }
        };
        let _: () = msg_send![list, release];
        layer
    }
}

fn listed_layer(window: &AnyObject) -> Result<i64, String> {
    layer_now(window)?.ok_or_else(|| "the window server doesn't list the window".into())
}

pub(crate) fn layer_once_listed(window: &AnyObject) -> Result<i64, String> {
    let asked = Instant::now();
    let mut answer = listed_layer(window);
    if let Err(problem) = &answer {
        println!("waiting, because {problem}");
        pump_until(LISTED_WITHIN, || {
            answer = listed_layer(window);
            answer.is_ok()
        });
        println!("the window server answered after {:?}", asked.elapsed());
    }
    answer.map_err(|problem| format!("{problem}, {LISTED_WITHIN} s after it was shown"))
}

pub(crate) fn not_listed_yet(window: &AnyObject) -> Result<(), String> {
    match layer_now(window) {
        Ok(None) => Ok(()),
        Ok(Some(layer)) => Err(format!("the window is listed already, on layer {layer}")),
        Err(problem) => Err(format!("nobody knows if the window is listed: {problem}")),
    }
}

fn places_now(windows: &[&AnyObject]) -> Vec<Option<usize>> {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let ordered: *mut AnyObject = msg_send![app, orderedWindows];
        let count: usize = msg_send![ordered, count];
        windows
            .iter()
            .map(|window| {
                (0..count).find(|index| {
                    let other: *mut AnyObject = msg_send![ordered, objectAtIndex: *index];
                    ptr::eq(other, *window)
                })
            })
            .collect()
    }
}

fn front_to_back(places: &[Option<usize>]) -> bool {
    places.iter().all(Option::is_some) && places.is_sorted_by(|front, back| front < back)
}

pub(crate) fn once_stacked(windows: &[&AnyObject]) -> Result<(), String> {
    let asked = Instant::now();
    let mut places = places_now(windows);
    if !front_to_back(&places) {
        println!("waiting, because the windows stand at {places:?}");
        pump_until(LISTED_WITHIN, || {
            places = places_now(windows);
            front_to_back(&places)
        });
        println!(
            "the windows stand at {places:?} after {:?}",
            asked.elapsed()
        );
    }
    if front_to_back(&places) {
        Ok(())
    } else {
        Err(format!(
            "the windows stand at {places:?}, not front to back, {LISTED_WITHIN} s after they were ordered"
        ))
    }
}
