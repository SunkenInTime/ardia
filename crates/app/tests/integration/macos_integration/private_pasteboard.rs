use app::private_pasteboard::{GENERAL_NAME, isolate, private_name, redirected};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, sel};
use objc2_foundation::NSString;

fn named(name: &str) -> Option<Retained<AnyObject>> {
    let name = NSString::from_str(name);
    unsafe { msg_send![class!(NSPasteboard), pasteboardWithName: &*name] }
}

fn name_of(board: &AnyObject) -> String {
    let name: Retained<NSString> = unsafe { msg_send![board, name] };
    name.to_string()
}

#[test]
fn a_hidden_instance_reaches_only_its_private_pasteboard() {
    let private = format!("dev.ardia.test.{}", uuid::Uuid::new_v4());
    let available = named(&private).is_some();
    let class = class!(NSPasteboard);
    let methods = [sel!(generalPasteboard), sel!(pasteboardWithName:)]
        .map(|selector| class.class_method(selector).unwrap());
    let original = methods.map(|method| method.implementation());

    assert_eq!(isolate(private.clone()), available);
    for (method, before) in methods.into_iter().zip(original) {
        assert!(!std::ptr::fn_addr_eq(method.implementation(), before));
    }
    assert_eq!(private_name(), Some(private.as_str()));
    assert_eq!(redirected(GENERAL_NAME), Some(private.as_str()));
    let find_name = "Apple CFPasteboard find";
    assert_eq!(redirected(find_name), None);

    let general: Option<Retained<AnyObject>> = unsafe { msg_send![class, generalPasteboard] };
    let by_name = named(GENERAL_NAME);
    let find = named(find_name);
    if available {
        let general = general.unwrap();
        let by_name = by_name.unwrap();
        assert_eq!(name_of(&general), private);
        assert_eq!(name_of(&by_name), private);
        assert_eq!(name_of(&find.unwrap()), find_name);
        let text = NSString::from_str("kept private");
        let kind = NSString::from_str("public.utf8-plain-text");
        unsafe {
            let _: isize = msg_send![&*general, clearContents];
            let written: bool = msg_send![&*general, setString: &*text, forType: &*kind];
            assert!(written);
            let read: Retained<NSString> = msg_send![&*by_name, stringForType: &*kind];
            assert_eq!(read.to_string(), "kept private");
            let _: isize = msg_send![&*general, clearContents];
            let _: () = msg_send![&*general, releaseGlobally];
        }
    } else {
        assert!(general.is_none());
        assert!(by_name.is_none());
        assert!(find.is_none());
    }
}
