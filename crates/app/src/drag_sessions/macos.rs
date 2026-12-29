use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::ffi;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{class, sel};
use objc2_foundation::{NSPoint, NSSize};
use parking_lot::Mutex;

const LATEST_SECOND_END: Duration = Duration::from_secs(60);

type Begin = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    *mut AnyObject,
    *mut AnyObject,
) -> *mut AnyObject;
type DragImage = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    NSPoint,
    NSSize,
    *mut AnyObject,
    *mut AnyObject,
    *mut AnyObject,
    Bool,
);
type Ended = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, NSPoint, usize);

static BEGIN: OnceLock<Begin> = OnceLock::new();
static DRAG_IMAGE: OnceLock<DragImage> = OnceLock::new();

#[derive(Default)]
struct EndedSessions {
    kept: Vec<(Retained<AnyObject>, Instant)>,
    telling: Vec<(usize, usize)>,
}

impl EndedSessions {
    fn may_tell(&mut self, session: Retained<AnyObject>, class: usize, now: Instant) -> bool {
        let id = Retained::as_ptr(&session) as usize;
        let mut told = self
            .telling
            .iter()
            .filter(|(telling, _)| *telling == id)
            .map(|(_, class)| *class)
            .peekable();
        if told.peek().is_some() {
            return !told.any(|told| told == class);
        }
        if self
            .kept
            .iter()
            .any(|(kept, _)| Retained::as_ptr(kept) as usize == id)
        {
            return false;
        }
        self.kept
            .retain(|(_, ended)| now.saturating_duration_since(*ended) < LATEST_SECOND_END);
        self.kept.push((session, now));
        true
    }
}

thread_local! {
    static SESSIONS: RefCell<EndedSessions> = RefCell::default();
}

static GUARDED: Mutex<Vec<(usize, Imp)>> = Mutex::new(Vec::new());

struct Telling;

impl Telling {
    fn start(session: usize, class: usize) -> Self {
        SESSIONS.with_borrow_mut(|sessions| sessions.telling.push((session, class)));
        Self
    }
}

impl Drop for Telling {
    fn drop(&mut self) {
        SESSIONS.with_borrow_mut(|sessions| sessions.telling.pop());
    }
}

fn ended_selector() -> Sel {
    sel!(draggingSession:endedAtPoint:operation:)
}

fn drag_image_selector() -> Sel {
    sel!(dragImage:at:offset:event:pasteboard:source:slideBack:)
}

fn guard_source(source: *mut AnyObject) {
    if source.is_null() {
        return;
    }
    let class = unsafe { ffi::object_getClass(source) };
    let selector = ended_selector();
    let method = unsafe { ffi::class_getInstanceMethod(class, selector) };
    let inherited = (!method.is_null())
        .then(|| unsafe { ffi::method_getImplementation(method) })
        .flatten();
    let mut guarded = GUARDED.lock();
    if guarded.iter().any(|(owner, ours)| {
        *owner == class as usize
            || inherited.is_some_and(|inherited| std::ptr::fn_addr_eq(*ours, inherited))
    }) {
        return;
    }
    let owner = class as usize;
    let original =
        inherited.map(|inherited| unsafe { std::mem::transmute::<Imp, Ended>(inherited) });
    let block = RcBlock::new(
        move |this: *mut AnyObject, session: *mut AnyObject, point: NSPoint, operation: usize| {
            if let Some(kept) = unsafe { Retained::retain(session) }
                && !SESSIONS
                    .with_borrow_mut(|sessions| sessions.may_tell(kept, owner, Instant::now()))
            {
                log::info!("macOS ended a drag twice; the second end is ignored");
                return;
            }
            let _telling = Telling::start(session as usize, owner);
            if let Some(original) = original {
                unsafe { original(this, selector, session, point, operation) };
            }
        },
    );
    let ours = unsafe { ffi::imp_implementationWithBlock(RcBlock::as_ptr(&block).cast()) };
    let types = if method.is_null() {
        c"v@:@{CGPoint=dd}Q".as_ptr()
    } else {
        unsafe { ffi::method_getTypeEncoding(method) }
    };
    let added = unsafe { ffi::class_addMethod(class.cast_mut(), selector, ours, types) };
    if !added.as_bool() {
        unsafe { ffi::method_setImplementation(method, ours) };
    }
    guarded.push((owner, ours));
}

unsafe extern "C-unwind" fn begin(
    view: *mut AnyObject,
    selector: Sel,
    items: *mut AnyObject,
    event: *mut AnyObject,
    source: *mut AnyObject,
) -> *mut AnyObject {
    guard_source(source);
    let original = BEGIN.get().expect("the original is kept before the hook");
    unsafe { original(view, selector, items, event, source) }
}

fn guarded_drag_image() -> Imp {
    let selector = drag_image_selector();
    let block = RcBlock::new(
        move |view: *mut AnyObject,
              image: *mut AnyObject,
              at: NSPoint,
              offset: NSSize,
              event: *mut AnyObject,
              pasteboard: *mut AnyObject,
              source: *mut AnyObject,
              slides_back: Bool| {
            guard_source(source);
            let original = DRAG_IMAGE
                .get()
                .expect("the original is kept before the hook");
            unsafe {
                original(
                    view,
                    selector,
                    image,
                    at,
                    offset,
                    event,
                    pasteboard,
                    source,
                    slides_back,
                )
            };
        },
    );
    unsafe { ffi::imp_implementationWithBlock(RcBlock::as_ptr(&block).cast()) }
}

fn hook<F: Copy>(class: &AnyClass, selector: Sel, original: &OnceLock<F>, ours: Imp) {
    let method = unsafe { ffi::class_getInstanceMethod(class, selector) };
    if method.is_null() {
        log::error!("NSView has no {selector}; its drags aren't guarded");
        return;
    }
    let Some(current) = (unsafe { ffi::method_getImplementation(method) }) else {
        return;
    };
    let current = unsafe { std::mem::transmute_copy::<Imp, F>(&current) };
    if original.set(current).is_ok() {
        unsafe { ffi::method_setImplementation(method, ours) };
    }
}

pub(crate) fn end_each_drag_once() {
    let view = class!(NSView);
    hook(
        view,
        sel!(beginDraggingSessionWithItems:event:source:),
        &BEGIN,
        unsafe { std::mem::transmute::<Begin, Imp>(begin) },
    );
    hook(
        view,
        drag_image_selector(),
        &DRAG_IMAGE,
        guarded_drag_image(),
    );
}

#[cfg(test)]
mod tests {
    use objc2::rc::{Weak, autoreleasepool};
    use objc2::runtime::NSObject;
    use objc2::{define_class, extern_methods, msg_send};

    use super::*;

    thread_local! {
        static TOLD: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    fn tell(who: &'static str) {
        TOLD.with_borrow_mut(|told| told.push(who));
    }

    fn told() -> Vec<&'static str> {
        TOLD.take()
    }

    macro_rules! source {
        ($name:ident, $class:literal, $super:ty, |$this:ident, $session:ident, $point:ident, $operation:ident| $told:block) => {
            define_class!(
                #[unsafe(super($super))]
                #[name = $class]
                struct $name;

                impl $name {
                    #[unsafe(method(draggingSession:endedAtPoint:operation:))]
                    fn ended(&self, $session: *mut AnyObject, $point: NSPoint, $operation: usize) {
                        let $this = self;
                        $told
                    }
                }
            );
            source!(@new $name);
        };
        (@new $name:ident) => {
            impl $name {
                extern_methods!(
                    #[unsafe(method(new))]
                    fn new() -> Retained<Self>;
                );
            }
        };
    }

    source!(
        Source,
        "ArdiaTestDragSource",
        NSObject,
        |_this, _session, _point, _operation| {
            tell("source");
        }
    );
    source!(
        Hooked,
        "ArdiaTestHookedDragSource",
        NSObject,
        |_this, _session, _point, _operation| {
            tell("source");
        }
    );
    source!(
        Base,
        "ArdiaTestBaseDragSource",
        NSObject,
        |_this, _session, _point, _operation| {
            tell("base");
        }
    );
    source!(
        Derived,
        "ArdiaTestDerivedDragSource",
        Base,
        |this, session, point, operation| {
            tell("derived");
            let _: () = unsafe {
                msg_send![super(this), draggingSession: session, endedAtPoint: point, operation: operation]
            };
        }
    );
    source!(
        Nested,
        "ArdiaTestNestedDragSource",
        NSObject,
        |this, session, _point, _operation| {
            tell("nested");
            if TOLD.with_borrow(|told| told.len()) < 3 {
                end(this, unsafe { &*session });
            }
        }
    );

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "ArdiaTestSilentDragSource"]
        struct Silent;
    );
    source!(@new Silent);

    fn end(source: &AnyObject, session: &AnyObject) {
        let _: () = unsafe {
            msg_send![source, draggingSession: session, endedAtPoint: NSPoint::new(0., 0.), operation: 0usize]
        };
    }

    fn pointer(object: &AnyObject) -> *mut AnyObject {
        std::ptr::from_ref(object).cast_mut()
    }

    #[test]
    fn a_source_hears_each_drag_end_once() {
        let source = Source::new();
        let (first, second) = (NSObject::new(), NSObject::new());
        end(&source, &first);
        end(&source, &first);
        assert_eq!(told(), ["source", "source"], "macOS can end a drag twice");

        guard_source(pointer(&source));
        guard_source(pointer(&source));
        for session in [&first, &first, &second, &first, &second] {
            end(&source, session);
        }
        assert_eq!(told(), ["source", "source"], "once for each of two drags");
    }

    #[test]
    fn a_source_that_asks_its_superclass_still_reaches_it() {
        let (base, derived) = (Base::new(), Derived::new());
        guard_source(pointer(&base));
        guard_source(pointer(&derived));
        let session = NSObject::new();
        end(&derived, &session);
        end(&derived, &session);
        assert_eq!(told(), ["derived", "base"]);
    }

    #[test]
    fn a_second_end_inside_the_first_is_ignored_too() {
        let source = Nested::new();
        let session = NSObject::new();
        end(&source, &session);
        assert_eq!(
            told(),
            ["nested"; 3],
            "a second end can come inside the first"
        );
        guard_source(pointer(&source));
        end(&source, &NSObject::new());
        assert_eq!(told(), ["nested"]);
    }

    #[test]
    fn a_session_stays_alive_after_its_end_also_for_a_source_that_ignores_it() {
        let source = Silent::new();
        guard_source(pointer(&source));
        let (ended, open) = autoreleasepool(|_| {
            let (session, open) = (NSObject::new(), NSObject::new());
            end(&source, &session);
            (Weak::from_retained(&session), Weak::from_retained(&open))
        });
        assert!(open.load().is_none());
        assert!(ended.load().is_some(), "the session outlives its end");
    }

    #[test]
    fn an_old_session_goes_when_a_later_drag_ends() {
        let mut sessions = EndedSessions::default();
        let start = Instant::now();
        let session = || Retained::into_super(NSObject::new());
        let old = session();
        assert!(sessions.may_tell(old.clone(), 1, start));
        assert!(!sessions.may_tell(old, 1, start + LATEST_SECOND_END * 2));
        let soon = start + LATEST_SECOND_END - Duration::from_nanos(1);
        assert!(sessions.may_tell(session(), 1, soon));
        assert_eq!(sessions.kept.len(), 2);
        assert!(sessions.may_tell(session(), 1, start + LATEST_SECOND_END));
        assert_eq!(sessions.kept.len(), 2, "only the oldest is gone");
    }

    #[derive(Clone, Copy)]
    enum Step {
        End { session: usize, class: usize },
        Return,
        Wait,
    }

    #[derive(Clone)]
    struct Drags {
        telling: Vec<(usize, usize)>,
        told: Vec<(usize, Instant)>,
        now: Instant,
    }

    fn play_every_order(
        sessions: &EndedSessions,
        drags: &Drags,
        ids: &[Retained<AnyObject>; 2],
        steps_left: usize,
    ) -> usize {
        let Some(steps_left) = steps_left.checked_sub(1) else {
            return 1;
        };
        let ends =
            [(0, 1), (0, 2), (1, 1), (1, 2)].map(|(session, class)| Step::End { session, class });
        let mut played = 0;
        for step in ends.into_iter().chain([Step::Return, Step::Wait]) {
            let mut sessions = EndedSessions {
                kept: sessions.kept.clone(),
                telling: sessions.telling.clone(),
            };
            let mut drags = drags.clone();
            match step {
                Step::Wait => drags.now += LATEST_SECOND_END / 2,
                Step::Return => {
                    if drags.telling.pop().is_none() {
                        continue;
                    }
                    sessions.telling.pop();
                }
                Step::End { session, class } => {
                    let id = Retained::as_ptr(&ids[session]) as usize;
                    let tells = sessions.may_tell(ids[session].clone(), class, drags.now);
                    let inside = drags.telling.iter().any(|(telling, _)| *telling == session);
                    let last = drags.told.iter().rposition(|(told, _)| *told == session);
                    if inside {
                        let heard = drags.telling.contains(&(session, class));
                        assert_eq!(tells, !heard, "each class hears an end once");
                    } else if let Some(last) = last {
                        let recent = drags.now - drags.told[last].1 < LATEST_SECOND_END;
                        if recent || last + 1 == drags.told.len() {
                            assert!(!tells, "a source heard a drag end twice");
                        }
                    } else {
                        assert!(tells, "the first end of a drag was lost");
                    }
                    if tells {
                        if !inside {
                            drags.told.push((session, drags.now));
                        }
                        drags.telling.push((session, class));
                        sessions.telling.push((id, class));
                    }
                }
            }
            for (session, ended) in &drags.told {
                let id = Retained::as_ptr(&ids[*session]);
                assert!(
                    drags.now - *ended >= LATEST_SECOND_END
                        || sessions
                            .kept
                            .iter()
                            .any(|(kept, _)| Retained::as_ptr(kept) == id),
                    "the session outlives its end"
                );
            }
            played += play_every_order(&sessions, &drags, ids, steps_left);
        }
        played
    }

    #[test]
    fn every_order_of_drag_ends_follows_the_rule() {
        let start = Drags {
            telling: Vec::new(),
            told: Vec::new(),
            now: Instant::now(),
        };
        let ids = [NSObject::new(), NSObject::new()].map(Retained::into_super);
        let played = play_every_order(&EndedSessions::default(), &start, &ids, 7);
        assert!(played > 100_000, "only {played} orders");
    }

    #[test]
    fn the_hook_guards_the_source_before_the_drag_starts() {
        unsafe extern "C-unwind" fn starts(
            _: *mut AnyObject,
            _: Sel,
            _: *mut AnyObject,
            _: *mut AnyObject,
            source: *mut AnyObject,
        ) -> *mut AnyObject {
            let session = NSObject::new();
            let source = unsafe { &*source };
            end(source, &session);
            end(source, &session);
            std::ptr::null_mut()
        }
        BEGIN.set(starts).expect("nothing else sets it in tests");
        let source = Hooked::new();
        let nothing = std::ptr::null_mut();
        unsafe {
            begin(
                nothing,
                sel!(beginDraggingSessionWithItems:event:source:),
                nothing,
                nothing,
                pointer(&source),
            )
        };
        assert_eq!(told(), ["source"]);
    }
}
