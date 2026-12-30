use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Weak;

use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2_foundation::MainThreadMarker;

use crate::coordinator::AppCoordinator;
use crate::global_hotkey::driver;
use crate::global_hotkey::registry::{GlobalShortcut, Registry};
use crate::global_hotkey::search::{HotKeyRole, HotKeys, WantedKeys};
use crate::global_hotkey::{self, Chord, LayoutCodes};
pub(crate) use crate::main_thread::mac::app_in_front;
use state::shortcuts::ShiftLayer;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyId,
        target: *mut c_void,
        options: u32,
        out: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(hot_key: *mut c_void) -> i32;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        count: u32,
        list: *const EventTypeSpec,
        data: *mut c_void,
        out: *mut *mut c_void,
    ) -> i32;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        desired: u32,
        actual: *mut u32,
        size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> i32;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, key: *const c_void) -> *const c_void;
    fn UCKeyTranslate(
        layout: *const c_void,
        key_code: u16,
        action: u16,
        modifiers: u32,
        keyboard_type: u32,
        options: u32,
        dead_keys: *mut u32,
        max_length: usize,
        length: *mut usize,
        chars: *mut u16,
    ) -> i32;
    fn LMGetKbdType() -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(object: *const c_void);
}

const KEY_ACTION_DISPLAY: u16 = 3;
const KEY_ACTION_DOWN: u16 = 0;
const NO_DEAD_KEYS: u32 = 1;
const INPUT_SOURCE_CHANGED: &str = "com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged";

const SHIFT_KEY_STATE: u32 = 0x02;

thread_local! {
    static SHIFT_LAYER: RefCell<Option<ShiftLayer>> = const { RefCell::new(None) };
    static SHIFT_LAYER_EPOCH: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

static TEXT_INPUT_SOURCES: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn shift_layer_epoch() -> u64 {
    SHIFT_LAYER_EPOCH.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn hold_shift_layer(layer: ShiftLayer) {
    SHIFT_LAYER.with(|held| *held.borrow_mut() = Some(layer));
}

pub fn live_shift_layer() -> ShiftLayer {
    SHIFT_LAYER.with(|layer| {
        layer
            .borrow_mut()
            .get_or_insert_with(|| {
                if cfg!(test) {
                    ShiftLayer::us()
                } else {
                    host_shift_layer()
                }
            })
            .clone()
    })
}

fn host_shift_layer() -> ShiftLayer {
    global_hotkey::main_keys_shift_layer(&live_layout(), &translated_layout(SHIFT_KEY_STATE))
}

fn live_layout() -> Vec<Option<String>> {
    translated_layout(0)
}

fn translated_layout(modifier_state: u32) -> Vec<Option<String>> {
    #[cfg(test)]
    tests::READ_HOST_LAYOUT.set(true);
    let (action, options) = if modifier_state == 0 {
        (KEY_ACTION_DISPLAY, 0)
    } else {
        (KEY_ACTION_DOWN, NO_DEAD_KEYS)
    };
    let mut typed = vec![None; usize::from(global_hotkey::LAYOUT_KEY_CODES)];
    if MainThreadMarker::new().is_none() && !cfg!(test) {
        return typed;
    }
    let _one_at_a_time = TEXT_INPUT_SOURCES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    unsafe {
        let source = TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return typed;
        }
        let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
        let layout = if data.is_null() {
            std::ptr::null()
        } else {
            CFDataGetBytePtr(data)
        };
        if !layout.is_null() {
            let keyboard = u32::from(LMGetKbdType());
            for (code, slot) in typed.iter_mut().enumerate() {
                let mut dead = 0u32;
                let mut length = 0usize;
                let mut chars = [0u16; 4];
                let status = UCKeyTranslate(
                    layout.cast(),
                    code as u16,
                    action,
                    modifier_state,
                    keyboard,
                    options,
                    &mut dead,
                    chars.len(),
                    &mut length,
                    chars.as_mut_ptr(),
                );
                if status == 0 && length > 0 {
                    *slot = String::from_utf16(&chars[..length.min(chars.len())]).ok();
                }
            }
        }
        CFRelease(source);
    }
    typed
}

const SIGNATURE: u32 = 0x4172_4C41;
const KEYBOARD_CLASS: u32 = 0x6B65_7962;
const HOT_KEY_PRESSED: u32 = 5;
const DIRECT_OBJECT: u32 = 0x2D2D_2D2D;
const HOT_KEY_ID_TYPE: u32 = 0x686B_6964;
const NOT_HANDLED: i32 = -9874;

#[derive(Default)]
struct HotKey {
    coordinator: Weak<AppCoordinator>,
    background: bool,
    active: Option<bool>,
    registry: Registry<usize>,
    handler: bool,
    layout: Option<Vec<Option<String>>>,
    wanted: Option<WantedKeys>,
}

struct Carbon<'a> {
    handler: &'a mut bool,
}

impl GlobalShortcut for Carbon<'_> {
    type Handle = usize;

    fn commit(&mut self) {}

    fn register(&mut self, role: HotKeyRole, chord: Chord) -> Option<usize> {
        install_handler(self.handler);
        let mut reference = std::ptr::null_mut();
        let status = unsafe {
            RegisterEventHotKey(
                chord.key_code,
                chord.modifiers,
                EventHotKeyId {
                    signature: SIGNATURE,
                    id: role.id(),
                },
                GetApplicationEventTarget(),
                0,
                &mut reference,
            )
        };
        if status != 0 || reference.is_null() {
            log::info!("Carbon refused the global shortcut ({status})");
            return None;
        }
        Some(reference as usize)
    }

    fn unregister(&mut self, _: HotKeyRole, handle: usize) {
        unsafe {
            UnregisterEventHotKey(handle as *mut c_void);
        }
    }
}

thread_local! {
    static HOT_KEY: RefCell<HotKey> = RefCell::new(HotKey::default());
}

extern "C" fn pressed(_: *mut c_void, event: *mut c_void, _: *mut c_void) -> i32 {
    let mut id = EventHotKeyId::default();
    let status = unsafe {
        GetEventParameter(
            event,
            DIRECT_OBJECT,
            HOT_KEY_ID_TYPE,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyId>(),
            std::ptr::null_mut(),
            (&raw mut id).cast(),
        )
    };
    if status != 0 || id.signature != SIGNATURE {
        return NOT_HANDLED;
    }
    let Some(role) = HotKeyRole::from_id(id.id) else {
        return NOT_HANDLED;
    };
    let coordinator = HOT_KEY.with(|h| {
        let hot_key = h.borrow();
        hot_key
            .registry
            .registered(role)
            .and_then(|_| hot_key.coordinator.upgrade())
    });
    if let Some(coordinator) = coordinator {
        coordinator.global_shortcut_pressed(role, None);
    }
    0
}

fn install_handler(installed: &mut bool) {
    if *installed {
        return;
    }
    let spec = EventTypeSpec {
        event_class: KEYBOARD_CLASS,
        event_kind: HOT_KEY_PRESSED,
    };
    let mut handler = std::ptr::null_mut();
    let status = unsafe {
        InstallEventHandler(
            GetApplicationEventTarget(),
            pressed,
            1,
            &spec,
            std::ptr::null_mut(),
            &mut handler,
        )
    };
    *installed = status == 0;
}

fn watch_activation() {
    use crate::note_center::{Center, Queue, observe_forever};
    let names = [
        (
            Center::App,
            "NSApplicationDidBecomeActiveNotification",
            Some(true),
        ),
        (
            Center::App,
            "NSApplicationDidResignActiveNotification",
            Some(false),
        ),
        (Center::Distributed, INPUT_SOURCE_CHANGED, None),
    ];
    for (center, name, active) in names {
        let block = RcBlock::new(move |_: NonNull<AnyObject>| heard(active));
        observe_forever(center, name, Queue::Main, &block);
    }
}

fn heard(active: Option<bool>) {
    if active.is_some() {
        HOT_KEY.with(|h| h.borrow_mut().active = active);
    } else {
        let coordinator = HOT_KEY.with(|h| h.borrow().coordinator.upgrade());
        reset_input_source(coordinator.as_deref());
    }
    refresh();
}

fn active_now() -> bool {
    #[cfg(test)]
    {
        tests::MACOS_SAYS_ACTIVE.get()
    }
    #[cfg(not(test))]
    {
        crate::main_thread::mac::app_active()
    }
}

fn reset_input_source(coordinator: Option<&AppCoordinator>) {
    HOT_KEY.with(|h| {
        let mut hot_key = h.borrow_mut();
        hot_key.layout = None;
        hot_key.wanted = None;
    });
    SHIFT_LAYER.with(|layer| layer.borrow_mut().take());
    SHIFT_LAYER_EPOCH.with(|epoch| epoch.set(epoch.get().wrapping_add(1)));
    if let Some(coordinator) = coordinator {
        coordinator.effect(crate::coordinator::ShellEffect::InstallMenu);
    }
}

fn cached_layout() -> Vec<Option<String>> {
    HOT_KEY.with(|h| {
        h.borrow_mut()
            .layout
            .get_or_insert_with(live_layout)
            .clone()
    })
}

fn refresh() {
    let Some(coordinator) = HOT_KEY.with(|h| h.borrow().coordinator.upgrade()) else {
        return;
    };
    let state = coordinator.store().snapshot();
    let active = HOT_KEY.with(|h| h.borrow().active) == Some(true);
    let keys = wanted_keys(&state, active);
    let claims = HOT_KEY.with(|h| {
        let mut hot_key = h.borrow_mut();
        let HotKey {
            registry,
            handler,
            background,
            ..
        } = &mut *hot_key;
        registry.sync(&mut Carbon { handler }, keys, *background)
    });
    driver::report(claims);
}

fn wanted_keys(state: &state::BrowserState, active: bool) -> HotKeys {
    let known = HOT_KEY.with(|h| {
        h.borrow()
            .wanted
            .as_ref()
            .filter(|wanted| wanted.answers(state, active))
            .map(|wanted| wanted.keys)
    });
    if let Some(keys) = known {
        return keys;
    }
    let keys = HotKeys::wanted(state, active, &mut LayoutCodes::new(cached_layout));
    HOT_KEY.with(|h| h.borrow_mut().wanted = Some(WantedKeys::new(state, active, keys)));
    keys
}

pub(crate) fn sync(coordinator: &AppCoordinator) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    if start(coordinator) {
        watch_activation();
    }
    refresh();
}

fn start(coordinator: &AppCoordinator) -> bool {
    HOT_KEY.with(|h| {
        let mut hot_key = h.borrow_mut();
        hot_key.coordinator = coordinator.weak();
        hot_key.background = coordinator.config.background;
        let first = hot_key.active.is_none();
        hot_key.active.get_or_insert_with(active_now);
        first
    })
}

pub fn works_from_other_apps() -> bool {
    true
}

pub fn window_cycle_key() -> Option<char> {
    let layout = live_layout();
    let text = layout.get(50)?.as_deref()?;
    let mut chars = text.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

#[cfg(test)]
pub(crate) fn input_source_changed(coordinator: &AppCoordinator) {
    reset_input_source(Some(coordinator));
}

#[cfg(test)]
mod tests {
    use super::{
        Carbon, HOT_KEY, HotKey, HotKeys, Registry, WantedKeys, heard, hold_shift_layer,
        host_shift_layer, live_layout, live_shift_layer, refresh, reset_input_source,
        shift_layer_epoch, start,
    };
    use crate::global_hotkey::{LAYOUT_KEY_CODES, LayoutCodes, key_code};
    use state::shortcuts::{Key, ShiftLayer};
    use std::cell::Cell;

    thread_local! {
        pub(super) static READ_HOST_LAYOUT: Cell<bool> = const { Cell::new(false) };
        pub(super) static MACOS_SAYS_ACTIVE: Cell<bool> = const { Cell::new(false) };
    }

    #[test]
    fn the_shortcuts_are_there_exactly_while_the_last_message_says_another_app_is_active() {
        use std::sync::Arc;

        use state::settings::SettingsPatch;

        #[derive(Clone, Copy, Debug)]
        enum Event {
            BecameActive,
            ResignedActive,
            Refresh,
            SyncedAgain,
        }
        const EVENTS: [Event; 4] = [
            Event::BecameActive,
            Event::ResignedActive,
            Event::Refresh,
            Event::SyncedAgain,
        ];
        const LONGEST: u32 = 4;

        let _scope = crate::control_scope::ControlScope::isolated();
        let ids = state::ids::IdGen::with_launch("shortcut-activation");
        let app = crate::AppCoordinator::new(
            Arc::new(crate::test_fixtures::fresh_store(ids)),
            Arc::new(engine::MockBrowserEngine::started()),
            crate::CoordinatorConfig {
                background: true,
                ..Default::default()
            },
        );
        app.dispatch_quietly(state::Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("littleArdiaShortcutFromAnyApp", true)
                .set(
                    "shortcuts",
                    serde_json::json!({ "searchWithLittleArdia": ["s", "control", "option", "command"] }),
                ),
            from_sync: false,
        });
        let mut layout = vec![None; usize::from(LAYOUT_KEY_CODES)];
        layout[0x01] = Some("s".to_owned());
        layout[0x2D] = Some("n".to_owned());
        let state = app.store().snapshot();
        let while_away = HotKeys::wanted(&state, false, &mut LayoutCodes::new(|| layout.clone()));
        assert!(while_away.little.is_some() && while_away.search.is_some());
        let held = |keys| {
            let mut registry = Registry::<usize>::default();
            registry.sync(&mut Carbon { handler: &mut true }, keys, true);
            format!("{registry:?}")
        };
        let (away, active) = (held(while_away), held(HotKeys::default()));
        assert_ne!(away, active);

        let choices = EVENTS.len() * 2;
        for says_active_at_start in [false, true] {
            for length in 0..=LONGEST {
                for run in 0..choices.pow(length) {
                    HOT_KEY.with(|h| {
                        *h.borrow_mut() = HotKey {
                            layout: Some(layout.clone()),
                            ..HotKey::default()
                        }
                    });
                    MACOS_SAYS_ACTIVE.set(says_active_at_start);
                    assert!(start(&app));
                    refresh();
                    let mut is_active = says_active_at_start;
                    let mut trace = Vec::new();
                    let mut rest = run;
                    for _ in 0..=length {
                        let now = HOT_KEY.with(|h| format!("{:?}", h.borrow().registry));
                        assert_eq!(
                            now,
                            if is_active { &active } else { &away }.as_str(),
                            "active at the start: {says_active_at_start}, then {trace:?}"
                        );
                        if trace.len() == length as usize {
                            break;
                        }
                        let event = EVENTS[rest % choices / 2];
                        let says_active = rest % 2 == 1;
                        rest /= choices;
                        trace.push((event, says_active));
                        MACOS_SAYS_ACTIVE.set(says_active);
                        match event {
                            Event::BecameActive => {
                                is_active = true;
                                heard(Some(true));
                            }
                            Event::ResignedActive => {
                                is_active = false;
                                heard(Some(false));
                            }
                            Event::Refresh => refresh(),
                            Event::SyncedAgain => {
                                assert!(!start(&app), "the messages are watched once");
                                refresh();
                            }
                        }
                    }
                }
            }
        }
        HOT_KEY.with(|h| *h.borrow_mut() = HotKey::default());
    }

    #[test]
    fn wanted_keys_stay_until_settings_profiles_or_activation_change() {
        let state = state::BrowserState::default();
        let kept = WantedKeys::new(&state, false, HotKeys::default());
        assert!(kept.answers(&state, false));
        assert!(!kept.answers(&state, true));
        let mut resettled = state.clone();
        assert!(kept.answers(&resettled, false));
        resettled.settings = std::sync::Arc::new((*state.settings).clone());
        assert!(!kept.answers(&resettled, false));
        let mut reordered = state.clone();
        reordered.profile_order = std::sync::Arc::new((*state.profile_order).clone());
        assert!(!kept.answers(&reordered, false));
    }

    #[test]
    fn input_source_change_forgets_the_wanted_keys() {
        let state = state::BrowserState::default();
        HOT_KEY.with(|h| {
            h.borrow_mut().wanted = Some(WantedKeys::new(&state, false, HotKeys::default()))
        });
        reset_input_source(None);
        assert!(HOT_KEY.with(|h| h.borrow().wanted.is_none()));
    }

    #[test]
    fn input_source_change_drops_the_cached_shift_layer_and_bumps_the_epoch() {
        let held = ShiftLayer::from_keys([('1', '"')]);
        hold_shift_layer(held.clone());
        assert_eq!(live_shift_layer(), held);
        let epoch = shift_layer_epoch();
        reset_input_source(None);
        assert_eq!(shift_layer_epoch(), epoch.wrapping_add(1));
        assert_eq!(live_shift_layer(), ShiftLayer::us());
    }

    #[test]
    fn tests_see_a_us_shift_layer_whatever_the_macs_keyboard() {
        assert_eq!(live_shift_layer(), ShiftLayer::us());
        assert!(!READ_HOST_LAYOUT.get());
    }

    #[test]
    fn the_macs_own_layout_translates_its_keys() {
        let live = live_layout();
        assert_eq!(live.len(), usize::from(LAYOUT_KEY_CODES));
        let typed = live.iter().filter(|t| t.is_some()).count();
        assert!(typed > 30, "only {typed} keys typed anything");
        assert!(key_code(Key::Char('1'), &live).is_some());
    }

    #[test]
    fn a_us_mac_keeps_shift_equals_as_plus_beside_its_keypad_plus() {
        let live = live_layout();
        if live.get(0x18).cloned().flatten().as_deref() != Some("=") {
            return;
        }
        assert_eq!(
            live.get(0x45).cloned().flatten().as_deref(),
            Some("+"),
            "a US Mac's keypad types +"
        );
        let layer = host_shift_layer();
        assert_eq!(layer.base_of('+'), Some('='));
        assert_eq!(layer.base_of('{'), Some('['));
    }

    #[test]
    fn the_macs_own_layout_knows_which_symbols_need_shift() {
        let layer = host_shift_layer();
        let shifted: Vec<(char, char)> = live_layout()
            .iter()
            .flatten()
            .filter_map(|typed| typed.chars().next())
            .filter_map(|base| Some((base, layer.typed_with_shift(base)?)))
            .collect();
        assert!(shifted.len() >= 5, "only {shifted:?} need Shift");
        for (base, typed) in shifted {
            assert_eq!(layer.base_of(typed), Some(base), "{typed} sits on {base}");
            assert!(!typed.is_alphabetic(), "{typed} is a letter");
        }
    }
}
