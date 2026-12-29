use std::ptr::NonNull;

use block2::Block;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;

pub type Note = Block<dyn Fn(NonNull<AnyObject>)>;

#[derive(Clone, Copy)]
pub enum Center {
    App,
    Workspace,
    Distributed,
}

#[derive(Clone, Copy)]
pub enum Queue {
    Posting,
    Main,
}

pub fn center(which: Center) -> Option<Retained<AnyObject>> {
    unsafe {
        match which {
            Center::App => msg_send![class!(NSNotificationCenter), defaultCenter],
            Center::Distributed => {
                msg_send![class!(NSDistributedNotificationCenter), defaultCenter]
            }
            Center::Workspace => {
                let workspace: Option<Retained<AnyObject>> =
                    msg_send![class!(NSWorkspace), sharedWorkspace];
                msg_send![&*workspace?, notificationCenter]
            }
        }
    }
}

pub fn observe_on(
    center: &AnyObject,
    name: &str,
    object: Option<&AnyObject>,
    queue: Queue,
    block: &Note,
) -> Option<Retained<AnyObject>> {
    unsafe {
        let main: Option<Retained<AnyObject>> = match queue {
            Queue::Posting => None,
            Queue::Main => {
                let main: Option<Retained<AnyObject>> =
                    msg_send![class!(NSOperationQueue), mainQueue];
                Some(main?)
            }
        };
        let queue: *const AnyObject = main
            .as_deref()
            .map_or(std::ptr::null(), |q| q as *const AnyObject);
        let object: *const AnyObject = object.map_or(std::ptr::null(), |o| o as *const AnyObject);
        let name = NSString::from_str(name);
        msg_send![
            center,
            addObserverForName: &*name,
            object: object,
            queue: queue,
            usingBlock: block
        ]
    }
}

pub fn observe_forever(which: Center, name: &str, queue: Queue, block: &Note) {
    if let Some(center) = center(which) {
        std::mem::forget(observe_on(&center, name, None, queue, block));
    }
}
