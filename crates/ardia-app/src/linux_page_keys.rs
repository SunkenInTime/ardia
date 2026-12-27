use std::collections::BTreeMap;

use ardia_engine::{KeyEvent, KeyEventKind, Modifiers};
use ardia_state::shortcuts::Platform;
use ardia_ui::keybindings::PageKeyReach;
use gpui::{Action, AnyWindowHandle, App};

#[derive(Debug, Default)]
pub struct PageHolds {
    next: u64,
    held: BTreeMap<u64, PageHold>,
    active: Option<u64>,
    press: u64,
    ran_in: u64,
}

#[derive(Clone, Copy, Debug)]
struct PageHold {
    modifiers: Modifiers,
    press: u64,
}

impl PageHolds {
    pub fn take(&mut self, modifiers: Modifiers) -> u64 {
        self.next += 1;
        self.held.insert(
            self.next,
            PageHold {
                modifiers: modifiers.chord(),
                press: self.press,
            },
        );
        self.next
    }

    pub fn release(&mut self, released: Modifiers) {
        for held in self.held.values_mut() {
            held.modifiers = Modifiers(held.modifiers.0 & !released.0);
        }
        if released != Modifiers::SHIFT {
            self.press += 1;
        }
    }

    pub fn activate(&mut self, hold: u64, window_active: bool) {
        if let Some(held) = self.held.get_mut(&hold) {
            if !window_active {
                held.modifiers = Modifiers::NONE;
            }
            self.ran_in = held.press;
            self.active = Some(hold);
        }
    }

    pub fn finish(&mut self, hold: u64) {
        self.held.remove(&hold);
        if self.active == Some(hold) {
            self.active = None;
        }
    }

    pub fn active(&self) -> Option<Modifiers> {
        Some(self.held.get(&self.active?)?.modifiers)
    }

    pub fn step(&mut self, hold: u64, step: HoldStep) -> bool {
        match step {
            HoldStep::Activate { window_active } => {
                self.activate(hold, window_active);
                false
            }
            HoldStep::Finish => {
                self.finish(hold);
                !self.more_from_this_press()
            }
        }
    }

    pub fn more_from_this_press(&self) -> bool {
        self.held
            .iter()
            .any(|(hold, held)| Some(*hold) != self.active && held.press == self.ran_in)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldStep {
    Activate { window_active: bool },
    Finish,
}

pub fn dispatch_page_shortcut(
    handle: AnyWindowHandle,
    action: Box<dyn Action>,
    cx: &mut App,
    step: impl Fn(HoldStep, &mut App) + Clone + 'static,
) {
    let activate = step.clone();
    cx.defer(move |cx| {
        let window_active = handle
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false);
        activate(HoldStep::Activate { window_active }, cx);
    });
    if handle
        .update(cx, |_, window, cx| window.dispatch_action(action, cx))
        .is_err()
    {
        log::debug!("a page shortcut found its window closed");
    }
    cx.defer(move |cx| step(HoldStep::Finish, cx));
}

fn named_key(key_code: u16) -> Option<String> {
    Some(match key_code {
        0x41..=0x5A => char::from(key_code as u8 + 32).to_string(),
        0x30..=0x39 => char::from(key_code as u8).to_string(),
        0x60..=0x69 => char::from(key_code as u8 - 0x30).to_string(),
        0x08 => "backspace".to_owned(),
        0x09 => "tab".to_owned(),
        0x0D => "enter".to_owned(),
        0x1B => "escape".to_owned(),
        0x20 => "space".to_owned(),
        0x21 => "pageup".to_owned(),
        0x22 => "pagedown".to_owned(),
        0x23 => "end".to_owned(),
        0x24 => "home".to_owned(),
        0x25 => "left".to_owned(),
        0x26 => "up".to_owned(),
        0x27 => "right".to_owned(),
        0x28 => "down".to_owned(),
        0x2E => "delete".to_owned(),
        0x6A => "multiply".to_owned(),
        0x6B => "add".to_owned(),
        0x6D => "subtract".to_owned(),
        0x6E => "decimal".to_owned(),
        0x6F => "divide".to_owned(),
        0x70..=0x87 => format!("f{}", key_code - 0x6F),
        0xBA => ";".to_owned(),
        0xBB => "=".to_owned(),
        0xBC => ",".to_owned(),
        0xBD => "-".to_owned(),
        0xBE => ".".to_owned(),
        0xBF => "/".to_owned(),
        0xC0 => "`".to_owned(),
        0xDB => "[".to_owned(),
        0xDC => "\\".to_owned(),
        0xDD => "]".to_owned(),
        0xDE => "'".to_owned(),
        _ => return None,
    })
}

fn typed_key(event: &KeyEvent) -> Option<String> {
    let mut chars = event.characters_ignoring_modifiers.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() && !c.is_whitespace() => {
            Some(c.to_lowercase().collect())
        }
        _ => None,
    }
}

pub fn key_names(event: &KeyEvent) -> Vec<String> {
    typed_key(event)
        .into_iter()
        .chain(named_key(event.key_code))
        .collect()
}

fn prefix(modifiers: Modifiers, shift: bool) -> String {
    let mut out = String::with_capacity(20);
    for (on, name) in [
        (modifiers.contains(Modifiers::CONTROL), "ctrl-"),
        (modifiers.contains(Modifiers::OPTION), "alt-"),
        (shift, "shift-"),
        (modifiers.contains(Modifiers::COMMAND), "super-"),
    ] {
        if on {
            out.push_str(name);
        }
    }
    out
}

pub fn released_modifier(key_code: u16) -> Option<Modifiers> {
    match key_code {
        0x10 | 0xA0 | 0xA1 => Some(Modifiers::SHIFT),
        0x11 | 0xA2 | 0xA3 => Some(Modifiers::CONTROL),
        0x12 | 0xA4 | 0xA5 => Some(Modifiers::OPTION),
        0x5B | 0x5C => Some(Modifiers::COMMAND),
        _ => None,
    }
}

pub fn switcher_keys_held(binding: ardia_state::shortcuts::Modifiers, held: Modifiers) -> bool {
    let pressed = gpui::Modifiers {
        control: held.contains(Modifiers::CONTROL),
        alt: held.contains(Modifiers::OPTION),
        shift: held.contains(Modifiers::SHIFT),
        platform: held.contains(Modifiers::COMMAND),
        function: false,
    };
    ardia_ui::sidebar::tab_switcher::keys_held_in(
        ardia_state::shortcuts::Platform::Linux,
        binding,
        &pressed,
    )
}

pub fn keystrokes(event: &KeyEvent) -> Vec<String> {
    if event.kind != KeyEventKind::Down {
        return Vec::new();
    }
    let modifiers = event.modifiers;
    if !(0x70..=0x87).contains(&event.key_code)
        && modifiers.intersection(Modifiers::CONTROL | Modifiers::OPTION | Modifiers::COMMAND)
            == Modifiers::NONE
    {
        return Vec::new();
    }
    let shift = modifiers.contains(Modifiers::SHIFT);
    let mut out: Vec<String> = Vec::with_capacity(3);
    let mut push = |keys: String| {
        if !out.contains(&keys) {
            out.push(keys);
        }
    };
    if let Some(key) = typed_key(event) {
        push(format!("{}{key}", prefix(modifiers, shift)));
        if shift && !key.chars().all(|c| c.is_alphanumeric()) {
            push(format!("{}{key}", prefix(modifiers, false)));
        }
    } else if let Some(key) = named_key(event.key_code) {
        push(format!("{}{key}", prefix(modifiers, shift)));
    }
    out
}

fn latin_keystrokes(event: &KeyEvent, platform: Platform) -> Vec<String> {
    let modifiers = event.modifiers;
    let alt_gr_typed = platform == Platform::Windows
        && modifiers.contains(Modifiers::CONTROL | Modifiers::OPTION)
        && event.characters.chars().any(|c| !c.is_control());
    let symbols_stand_for_letters = (0x41..=0x5A).contains(&event.key_code)
        && !(platform == Platform::Linux && ardia_ui::keybindings::layout_letters::are_latin());
    let not_latin = typed_key(event).is_some_and(|key| {
        key.chars()
            .any(|c| gpui::types_another_script(c) || (symbols_stand_for_letters && is_symbol(c)))
    });
    if alt_gr_typed || !not_latin || keystrokes(event).is_empty() {
        return Vec::new();
    }
    let shift = modifiers.contains(Modifiers::SHIFT);
    named_key(event.key_code)
        .map(|key| format!("{}{key}", prefix(modifiers, shift)))
        .into_iter()
        .collect()
}

fn is_symbol(c: char) -> bool {
    c.is_ascii_punctuation() || matches!(c, '÷' | '×')
}

pub struct PageKeys {
    typed: Vec<String>,
    latin: Vec<String>,
}

impl PageKeys {
    pub fn pressed(event: &KeyEvent, platform: Platform) -> Option<Self> {
        let typed = keystrokes(event);
        (!typed.is_empty()).then(|| Self {
            typed,
            latin: latin_keystrokes(event, platform),
        })
    }

    pub fn any(&self, matches: impl Fn(&[String]) -> bool) -> bool {
        matches(&self.typed) || matches(&self.latin)
    }

    pub fn command(
        &self,
        platform: Platform,
        state: &ardia_state::BrowserState,
        little_ardia: bool,
        reach: PageKeyReach,
    ) -> Option<String> {
        use ardia_ui::keybindings::{SAFE_MODE_COMMAND, layout_letters, page_command_for_keys_on};

        let command =
            |keys: &[String]| page_command_for_keys_on(platform, state, keys, little_ardia, reach);
        let latin = command(&self.latin);
        if latin.as_deref() == Some(SAFE_MODE_COMMAND) {
            return latin;
        }
        command(&self.typed).or_else(|| {
            latin.filter(|_| !layout_letters::is_bound(platform, state, &self.typed, little_ardia))
        })
    }
}

pub const CHROMIUM_FINDS_IN_LINUX_PAGES: &[&str] = &[
    "findInPage",
    "findNext",
    "findPrevious",
    "findAndReplace",
    "useSelectionForFind",
];

pub const CHROMIUM_RUNS_ON_LINUX_PAGES: &[&str] = &[
    "print",
    "printWithSystemDialog",
    "savePage",
    "taskManager",
    "caretBrowsing",
];

pub fn chromium_keeps_unhandled(command: &str) -> bool {
    CHROMIUM_FINDS_IN_LINUX_PAGES.contains(&command)
        || CHROMIUM_RUNS_ON_LINUX_PAGES.contains(&command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext as _;

    fn press(key_code: u16, characters: &str, modifiers: Modifiers) -> KeyEvent {
        KeyEvent {
            kind: KeyEventKind::Down,
            key_code,
            characters: String::new(),
            characters_ignoring_modifiers: characters.to_owned(),
            modifiers,
            is_repeat: false,
        }
    }

    #[test]
    fn chromium_key_codes_read_as_the_keystrokes_gpui_binds() {
        let ctrl = Modifiers::CONTROL;
        assert_eq!(keystrokes(&press(0x54, "t", ctrl)), ["ctrl-t"]);
        assert_eq!(keystrokes(&press(0x4C, "l", ctrl)), ["ctrl-l"]);
        assert_eq!(keystrokes(&press(0xBC, ",", ctrl)), ["ctrl-,"]);
        assert_eq!(keystrokes(&press(0x09, "\t", ctrl)), ["ctrl-tab"]);
        assert_eq!(
            keystrokes(&press(0x09, "\t", ctrl | Modifiers::SHIFT)),
            ["ctrl-shift-tab"]
        );
        assert_eq!(
            keystrokes(&press(0x54, "T", ctrl | Modifiers::SHIFT)),
            ["ctrl-shift-t"]
        );
        assert_eq!(keystrokes(&press(0x22, "", ctrl)), ["ctrl-pagedown"]);
        assert_eq!(keystrokes(&press(0x31, "1", Modifiers::OPTION)), ["alt-1"]);
        assert_eq!(keystrokes(&press(0x74, "", ctrl)), ["ctrl-f5"]);
        assert_eq!(
            keystrokes(&press(0x4B, "k", Modifiers::COMMAND)),
            ["super-k"]
        );
    }

    #[test]
    fn bare_and_shifted_function_keys_can_be_rebound_to_reserved_commands() {
        assert_eq!(keystrokes(&press(0x75, "", Modifiers::NONE)), ["f6"]);
        assert_eq!(keystrokes(&press(0x74, "", Modifiers::SHIFT)), ["shift-f5"]);
        assert_eq!(
            keystrokes(&press(0x4A, "j", Modifiers::CONTROL)),
            ["ctrl-j"]
        );
        assert!(keystrokes(&press(0x4A, "j", Modifiers::NONE)).is_empty());
        assert!(keystrokes(&press(0x0D, "\r", Modifiers::SHIFT)).is_empty());
        let mut released = press(0x75, "", Modifiers::NONE);
        released.kind = KeyEventKind::Up;
        assert!(keystrokes(&released).is_empty());
    }

    #[test]
    fn a_shifted_symbol_also_reads_as_the_symbol_it_types() {
        let keys = keystrokes(&press(0xBC, "<", Modifiers::CONTROL | Modifiers::SHIFT));
        assert_eq!(keys, ["ctrl-shift-<", "ctrl-<"]);
        let keys = keystrokes(&press(0xBB, "+", Modifiers::CONTROL | Modifiers::SHIFT));
        assert_eq!(keys, ["ctrl-shift-+", "ctrl-+"]);
    }

    #[test]
    fn the_layouts_own_character_wins_over_the_key_position() {
        let ctrl = Modifiers::CONTROL;
        assert_eq!(
            keystrokes(&press(0x31, "&", ctrl)),
            ["ctrl-&"],
            "AZERTY & sits where US 1 is, and GPUI reads it as &"
        );
        assert_eq!(keystrokes(&press(0x5A, "w", ctrl)), ["ctrl-w"]);
        assert_eq!(keystrokes(&press(0xBC, ";", ctrl)), ["ctrl-;"]);
        assert_eq!(keystrokes(&press(0x31, "", ctrl)), ["ctrl-1"]);
        assert_eq!(keystrokes(&press(0x20, " ", ctrl)), ["ctrl-space"]);
    }

    #[test]
    fn a_letter_of_another_script_also_reads_as_the_key_it_sits_on() {
        let ctrl = Modifiers::CONTROL;
        for (key_code, typed, us) in [
            (0x46, "а", "ctrl-f"),
            (0x4A, "ت", "ctrl-j"),
            (0x48, "י", "ctrl-h"),
            (0x54, "τ", "ctrl-t"),
            (0xBC, "б", "ctrl-,"),
            (0x57, "'", "ctrl-w"),
            (0x51, ";", "ctrl-q"),
        ] {
            let event = press(key_code, typed, ctrl);
            assert_eq!(keystrokes(&event), [format!("ctrl-{typed}")]);
            assert_eq!(latin_keystrokes(&event, Platform::Windows), [us]);
        }
        assert_eq!(
            latin_keystrokes(
                &press(0x54, "Е", ctrl | Modifiers::SHIFT),
                Platform::Windows
            ),
            ["ctrl-shift-t"]
        );
    }

    fn runs(
        platform: Platform,
        state: &ardia_state::BrowserState,
        event: &KeyEvent,
        reach: PageKeyReach,
    ) -> Option<String> {
        PageKeys::pressed(event, platform)?.command(platform, state, false, reach)
    }

    #[test]
    fn a_symbol_on_a_letter_key_is_that_letter_only_without_latin_letters() {
        use ardia_ui::keybindings::layout_letters::set_latin;
        let state = ardia_state::BrowserState::default();
        let page = PageKeyReach::Reserved;
        let ctrl = Modifiers::CONTROL;
        for (key_code, typed, modifiers, id) in [
            (0x57, "'", ctrl, "closeTab"),
            (0x54, "/", ctrl, "newTab"),
            (0x49, "÷", ctrl | Modifiers::SHIFT, "devTools"),
        ] {
            let event = press(key_code, typed, modifiers);
            set_latin(true);
            assert_eq!(runs(Platform::Linux, &state, &event, page), None, "{typed}");
            set_latin(false);
            let command = runs(Platform::Linux, &state, &event, page);
            assert_eq!(command.as_deref(), Some(id), "{typed}");
        }
        set_latin(true);
        let settings = press(0xBC, "б", ctrl);
        assert_eq!(
            runs(Platform::Linux, &state, &settings, page).as_deref(),
            Some("openSettings"),
            "a letter of another script needs no news of a layout switch"
        );
    }

    #[test]
    fn other_scripts_run_the_same_page_commands_on_linux_and_windows() {
        let state = ardia_state::BrowserState::default();
        for platform in [Platform::Linux, Platform::Windows] {
            for (key_code, letters, id) in [
                (0x54, ["е", "τ", "א", "ف"], "newTab"),
                (0x4C, ["д", "λ", "ך", "م"], "focusCommandBar"),
                (0x46, ["а", "φ", "כ", "ب"], "findInPage"),
                (0x52, ["к", "ρ", "ר", "ق"], "reload"),
            ] {
                for typed in letters {
                    let event = press(key_code, typed, Modifiers::CONTROL);
                    let command = runs(platform, &state, &event, PageKeyReach::Unhandled);
                    assert_eq!(command.as_deref(), Some(id), "{typed} on {platform:?}");
                }
            }
        }
    }

    #[test]
    fn a_letter_bound_to_a_command_the_page_runs_itself_opens_nothing_else() {
        let mut state = ardia_state::BrowserState::default();
        std::sync::Arc::make_mut(&mut state.settings)
            .shortcuts
            .insert(
                "std:copy:".to_owned(),
                vec!["д".to_owned(), "command".to_owned()],
            );
        let bound = press(0x4C, "д", Modifiers::CONTROL);
        for platform in [Platform::Linux, Platform::Windows] {
            for reach in [PageKeyReach::Reserved, PageKeyReach::Unhandled] {
                assert_eq!(runs(platform, &state, &bound, reach), None, "{platform:?}");
            }
        }
    }

    #[test]
    fn a_shortcut_bound_to_the_typed_letter_wins_except_over_safe_mode() {
        let mut state = ardia_state::BrowserState::default();
        let shortcuts = &mut std::sync::Arc::make_mut(&mut state.settings).shortcuts;
        for (id, stored) in [
            ("downloads", vec!["д", "command"]),
            ("closeTab", vec!["к", "command", "option", "shift"]),
        ] {
            let stored = stored.into_iter().map(str::to_owned).collect();
            shortcuts.insert(id.to_owned(), stored);
        }
        let bound = press(0x4C, "д", Modifiers::CONTROL);
        for platform in [Platform::Linux, Platform::Windows] {
            assert_eq!(
                runs(platform, &state, &bound, PageKeyReach::Reserved),
                None,
                "the page gets the key first, and the address field never takes it"
            );
            let after_the_page = runs(platform, &state, &bound, PageKeyReach::Unhandled);
            assert_eq!(after_the_page.as_deref(), Some("downloads"));
        }
        let every = Modifiers::CONTROL | Modifiers::OPTION | Modifiers::SHIFT;
        let safe_mode = press(0x52, "К", every);
        assert_eq!(
            runs(Platform::Linux, &state, &safe_mode, PageKeyReach::Reserved).as_deref(),
            Some(ardia_ui::keybindings::SAFE_MODE_COMMAND)
        );
        let through_full_screen = |event: &KeyEvent| {
            PageKeys::pressed(event, Platform::Linux).is_some_and(|keys| {
                keys.any(|keys| crate::policy::safe_mode_page_keys(keys, false))
            })
        };
        assert!(through_full_screen(&safe_mode));
        assert!(!through_full_screen(&bound));
    }

    #[test]
    fn latin_layouts_and_typed_text_have_no_second_reading() {
        let ctrl = Modifiers::CONTROL;
        for (key_code, typed) in [
            (0x32, "é"),
            (0xC0, "ö"),
            (0xBA, "ü"),
            (0xDB, "ß"),
            (0x51, "a"),
            (0x49, "ı"),
            (0xDC, "µ"),
            (0x45, "€"),
        ] {
            assert!(
                latin_keystrokes(&press(key_code, typed, ctrl), Platform::Windows).is_empty(),
                "{typed} belongs to a Latin layout"
            );
        }
        assert!(latin_keystrokes(&press(0x54, "е", Modifiers::NONE), Platform::Windows).is_empty());
        let mut alt_gr = press(0x4C, "д", ctrl | Modifiers::OPTION);
        for platform in [Platform::Linux, Platform::Windows] {
            assert_eq!(latin_keystrokes(&alt_gr, platform), ["ctrl-alt-l"]);
        }
        alt_gr.characters = "\u{c}".to_owned();
        assert_eq!(latin_keystrokes(&alt_gr, Platform::Windows), ["ctrl-alt-l"]);
        alt_gr.characters = "₽".to_owned();
        assert!(latin_keystrokes(&alt_gr, Platform::Windows).is_empty());
    }

    #[test]
    fn control_let_go_before_the_queued_action_runs_reads_as_released() {
        let mut holds = PageHolds::default();
        let hold = holds.take(Modifiers::CONTROL);
        assert_eq!(holds.active(), None);
        holds.release(Modifiers::CONTROL);
        holds.activate(hold, true);
        assert_eq!(holds.active(), Some(Modifiers::NONE));
        holds.finish(hold);
        assert_eq!(holds.active(), None);
    }

    #[test]
    fn back_to_back_page_shortcuts_keep_their_own_modifiers() {
        let mut holds = PageHolds::default();
        let switcher = holds.take(Modifiers::CONTROL);
        let profile = holds.take(Modifiers::CONTROL | Modifiers::OPTION);
        assert_ne!(switcher, profile);
        holds.activate(switcher, true);
        assert_eq!(holds.active(), Some(Modifiers::CONTROL));
        holds.release(Modifiers::OPTION);
        assert_eq!(holds.active(), Some(Modifiers::CONTROL));
        holds.finish(switcher);
        holds.activate(profile, true);
        assert_eq!(
            holds.active(),
            Some(Modifiers::CONTROL),
            "the second command keeps its own keys and sees the release reported in between"
        );
        holds.finish(profile);
        holds.finish(switcher);
        holds.activate(switcher, true);
        assert_eq!(holds.active(), None, "a finished hold never comes back");
    }

    #[test]
    fn a_window_that_lost_focus_before_the_action_runs_holds_no_keys() {
        let mut holds = PageHolds::default();
        let hold = holds.take(Modifiers::CONTROL);
        holds.activate(hold, false);
        assert_eq!(holds.active(), Some(Modifiers::NONE));
    }

    gpui::actions!(linux_page_keys_test, [Probe]);

    type SharedHolds = std::rc::Rc<std::cell::RefCell<PageHolds>>;
    type SeenKeys = std::rc::Rc<std::cell::RefCell<Vec<Option<Modifiers>>>>;

    struct ProbeView {
        focus: gpui::FocusHandle,
        holds: SharedHolds,
        seen: SeenKeys,
    }

    impl gpui::Render for ProbeView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::{InteractiveElement, Styled};
            let holds = std::rc::Rc::clone(&self.holds);
            let seen = std::rc::Rc::clone(&self.seen);
            gpui::div()
                .size_full()
                .track_focus(&self.focus)
                .on_action(move |_: &Probe, _, _| seen.borrow_mut().push(holds.borrow().active()))
        }
    }

    fn probe_window(cx: &mut gpui::TestAppContext) -> (AnyWindowHandle, SharedHolds, SeenKeys) {
        let holds = std::rc::Rc::new(std::cell::RefCell::new(PageHolds::default()));
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let window: AnyWindowHandle = cx
            .add_window({
                let holds = std::rc::Rc::clone(&holds);
                let seen = std::rc::Rc::clone(&seen);
                move |window, cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    ProbeView { focus, holds, seen }
                }
            })
            .into();
        cx.update_window(window, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        (window, holds, seen)
    }

    fn stepper(holds: &SharedHolds, hold: u64) -> impl Fn(HoldStep, &mut App) + Clone + 'static {
        let holds = std::rc::Rc::clone(holds);
        move |step, _| match step {
            HoldStep::Activate { window_active } => {
                holds.borrow_mut().activate(hold, window_active)
            }
            HoldStep::Finish => holds.borrow_mut().finish(hold),
        }
    }

    #[gpui::test]
    fn the_hold_lasts_until_gpui_has_run_the_deferred_action(cx: &mut gpui::TestAppContext) {
        let (window, holds, seen) = probe_window(cx);
        let first = holds.borrow_mut().take(Modifiers::CONTROL);
        holds.borrow_mut().release(Modifiers::CONTROL);
        let second = holds
            .borrow_mut()
            .take(Modifiers::CONTROL | Modifiers::SHIFT);
        cx.update(|cx| {
            dispatch_page_shortcut(window, Box::new(Probe), cx, stepper(&holds, first));
            dispatch_page_shortcut(window, Box::new(Probe), cx, stepper(&holds, second));
        });
        cx.run_until_parked();
        assert_eq!(
            *seen.borrow(),
            [
                Some(Modifiers::NONE),
                Some(Modifiers::CONTROL | Modifiers::SHIFT)
            ],
            "each queued action sees its own keys, including a release that came before it ran"
        );
        assert_eq!(holds.borrow().active(), None);
    }

    #[gpui::test]
    fn an_inactive_window_runs_the_action_with_no_keys_held(cx: &mut gpui::TestAppContext) {
        let (window, holds, seen) = probe_window(cx);
        let hold = holds.borrow_mut().take(Modifiers::CONTROL);
        gpui::VisualTestContext::from_window(window, cx).deactivate_window();
        let active = cx
            .update_window(window, |_, window, _| window.is_window_active())
            .unwrap();
        assert!(!active, "the window was blurred before the action ran");
        cx.update(|cx| dispatch_page_shortcut(window, Box::new(Probe), cx, stepper(&holds, hold)));
        cx.run_until_parked();
        assert_eq!(*seen.borrow(), [Some(Modifiers::NONE)]);
    }

    #[test]
    fn only_shortcuts_from_the_same_press_are_waited_for() {
        for before in 1..=4_u64 {
            for after in 0..=3_u64 {
                for ran in 1..=before {
                    let mut holds = PageHolds::default();
                    for _ in 0..before {
                        holds.take(Modifiers::CONTROL);
                    }
                    holds.release(Modifiers::SHIFT);
                    holds.release(Modifiers::CONTROL);
                    for _ in 0..after {
                        holds.take(Modifiers::CONTROL);
                    }
                    for hold in 1..=ran {
                        holds.activate(hold, true);
                        assert_eq!(holds.active(), Some(Modifiers::NONE));
                        assert_eq!(holds.more_from_this_press(), hold < before);
                        holds.finish(hold);
                        assert_eq!(
                            holds.more_from_this_press(),
                            hold < before,
                            "{ran} of {before} ran, {after} pressed again"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_released_modifier_key_names_the_modifier_it_lets_go() {
        for (key_code, modifier) in [
            (0x11, Modifiers::CONTROL),
            (0xA2, Modifiers::CONTROL),
            (0xA3, Modifiers::CONTROL),
            (0x10, Modifiers::SHIFT),
            (0x12, Modifiers::OPTION),
            (0xA5, Modifiers::OPTION),
            (0x5B, Modifiers::COMMAND),
        ] {
            assert_eq!(released_modifier(key_code), Some(modifier), "{key_code:#x}");
        }
        assert_eq!(released_modifier(0x54), None);
        assert_eq!(released_modifier(0x14), None);
    }

    #[test]
    fn the_switcher_stays_open_only_while_its_chord_key_is_down() {
        let ctrl_tab = ardia_state::shortcuts::Modifiers {
            command: true,
            ..ardia_state::shortcuts::Modifiers::NONE
        };
        assert!(switcher_keys_held(ctrl_tab, Modifiers::CONTROL));
        assert!(switcher_keys_held(
            ctrl_tab,
            Modifiers::CONTROL | Modifiers::SHIFT
        ));
        assert!(!switcher_keys_held(ctrl_tab, Modifiers::NONE));
        assert!(!switcher_keys_held(ctrl_tab, Modifiers::SHIFT));
    }

    #[test]
    fn typing_releases_and_unknown_keys_give_nothing() {
        assert!(keystrokes(&press(0x54, "t", Modifiers::NONE)).is_empty());
        assert!(keystrokes(&press(0x54, "T", Modifiers::SHIFT)).is_empty());
        let mut released = press(0x54, "t", Modifiers::CONTROL);
        released.kind = KeyEventKind::Up;
        assert!(keystrokes(&released).is_empty());
        assert!(keystrokes(&press(0xE5, "", Modifiers::CONTROL)).is_empty());
    }
}
