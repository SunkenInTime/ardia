use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::accesskit::{Action, ActionData, NodeId, Role, TextPosition, TextSelection};
use gpui::prelude::*;
use gpui::{AnyWindowHandle, Context, Entity, TestAppContext, VisualTestContext, Window, div};

use super::support::{AnyWindow, OpenWindow, open_settings};
use crate::primitives::text_input::{Edit, InputEvent, TextInput, focus_input};

struct Field(Entity<TextInput>);

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(self.0.clone())
    }
}

type Heard = Rc<RefCell<Vec<InputEvent>>>;

fn field<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    build: impl FnOnce(TextInput) -> TextInput,
) -> (Entity<TextInput>, Heard, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let input = cx.new(|cx| {
            let mut input = build(TextInput::new("Name", cx));
            input.set_text(text, false, cx);
            input
        });
        Field(input)
    });
    let input = view.read_with(cx, |field, _| field.0.clone());
    let heard = Heard::default();
    let hears = Rc::clone(&heard);
    cx.update(|_, cx| {
        cx.subscribe(&input, move |_, event: &InputEvent, _| {
            hears.borrow_mut().push(event.clone());
        })
        .detach();
    });
    cx.update(|window, _| window.activate_a11y_for_tests());
    cx.refresh().unwrap();
    cx.run_until_parked();
    (input, heard, cx)
}

fn text_node(cx: &mut TestAppContext, window: AnyWindowHandle) -> NodeId {
    let tree = window
        .with_view(cx, |_, window, _| window.a11y_tree_for_tests())
        .expect("an accessibility tree");
    let fields: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, node)| {
            matches!(
                node.role(),
                Role::TextInput | Role::MultilineTextInput | Role::PasswordInput
            ) && matches!(node.label(), Some("Name" | "Search"))
        })
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(fields.len(), 1, "one text field");
    fields[0]
}

fn ask(cx: &mut TestAppContext, window: AnyWindowHandle, action: Action, data: ActionData) {
    let node = text_node(cx, window);
    window.with_view(cx, |_, window, cx| {
        window.perform_a11y_action_with_data_for_tests(node, action, Some(data), cx);
    });
    cx.run_until_parked();
}

fn set_value(cx: &mut VisualTestContext, text: &str) {
    let window = cx.window_handle();
    ask(cx, window, Action::SetValue, ActionData::Value(text.into()));
}

fn select(cx: &mut VisualTestContext, anchor: usize, focus: usize) {
    let window = cx.window_handle();
    let field = text_node(cx, window);
    let tree = cx.update(|window, _| window.a11y_tree_for_tests()).unwrap();
    let node = |id: NodeId| &tree.nodes.iter().find(|(at, _)| *at == id).unwrap().1;
    let text = node(field)
        .text_selection()
        .expect("a selection")
        .anchor
        .node;
    assert_eq!(node(text).role(), Role::TextRun);
    let at = |character_index| TextPosition {
        node: text,
        character_index,
    };
    let selection = TextSelection {
        anchor: at(anchor),
        focus: at(focus),
    };
    let data = ActionData::SetTextSelection(selection);
    ask(cx, window, Action::SetTextSelection, data);
}

fn state(input: &Entity<TextInput>, cx: &VisualTestContext) -> (String, Range<usize>) {
    input.read_with(cx, |input, _| (input.text().to_owned(), input.selection()))
}

fn changed(inserted: usize) -> InputEvent {
    InputEvent::Changed {
        edit: Edit {
            deleting: false,
            inserted,
        },
    }
}

#[gpui::test]
fn setting_a_fields_text_replaces_it_and_tells_the_app_once(cx: &mut TestAppContext) {
    for focused in [false, true] {
        let (input, heard, cx) = field(cx, "old text", |input| input);
        if focused {
            cx.update(|window, cx| focus_input(&input, window, cx));
            cx.run_until_parked();
        }
        heard.borrow_mut().clear();
        set_value(cx, "héllo");
        assert_eq!(state(&input, cx), ("héllo".to_owned(), 6..6));
        assert_eq!(*heard.borrow(), [changed(5)], "focused: {focused}");
        let undone = input.update(cx, |input, cx| input.undo(cx));
        assert_eq!(undone, focused, "only an edit session can be undone");
        if focused {
            assert_eq!(state(&input, cx).0, "old text");
        }
        heard.borrow_mut().clear();
        set_value(cx, "");
        assert_eq!(state(&input, cx), (String::new(), 0..0));
        assert_eq!(*heard.borrow(), [changed(0)]);
    }
}

#[gpui::test]
fn a_field_takes_set_text_only_as_it_takes_typed_text(cx: &mut TestAppContext) {
    let (input, _, cx) = field(cx, "", |input| input);
    set_value(cx, "one\ntwo\n");
    assert_eq!(state(&input, cx).0, "one two");

    let (input, _, cx) = field(cx, "", TextInput::multiline);
    set_value(cx, "one\ntwo");
    assert_eq!(state(&input, cx).0, "one\ntwo");

    let (input, _, cx) = field(cx, "abc", |input| input.max_len(4));
    set_value(cx, "too long");
    assert_eq!(state(&input, cx).0, "abc");
    assert!(input.read_with(cx, |input, _| input.refused_long()));
    set_value(cx, "four");
    assert_eq!(state(&input, cx).0, "four");

    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let (input, _, cx) = field(cx, "12", move |input| input.accepting(digits));
    set_value(cx, "twelve");
    assert_eq!(state(&input, cx).0, "12");
    set_value(cx, "345");
    assert_eq!(state(&input, cx).0, "345");
}

#[gpui::test]
fn a_password_field_takes_a_password_and_never_shows_it(cx: &mut TestAppContext) {
    let (input, _, cx) = field(cx, "", |input| input);
    input.update(cx, |input, cx| input.set_secure(true, cx));
    cx.run_until_parked();
    set_value(cx, "sécret");
    assert_eq!(state(&input, cx).0, "sécret");
    select(cx, 1, 2);
    assert_eq!(state(&input, cx).1, 1..3);
    let shown = cx.update(|window, _| window.a11y_tree_for_tests()).unwrap();
    assert!(
        shown
            .nodes
            .iter()
            .all(|(_, node)| node.value().is_none_or(|value| !value.contains("cret")))
    );
}

#[gpui::test]
fn assistive_technology_moves_the_selection_either_way(cx: &mut TestAppContext) {
    let (input, heard, cx) = field(cx, "aé日b", |input| input);
    heard.borrow_mut().clear();
    for (anchor, focus, selected) in [(1, 3, 1..6), (3, 1, 1..6), (2, 2, 3..3), (0, 99, 0..7)] {
        select(cx, anchor, focus);
        assert_eq!(state(&input, cx).1, selected, "{anchor} to {focus}");
        let (said_anchor, said_focus) = cx.update(|window, _| {
            let tree = window.a11y_tree_for_tests().unwrap();
            let selection = tree
                .nodes
                .iter()
                .find_map(|(_, node)| node.text_selection().copied())
                .expect("a selection");
            (
                selection.anchor.character_index,
                selection.focus.character_index,
            )
        });
        assert_eq!((said_anchor, said_focus), (anchor, focus.min(4)));
    }
    assert!(heard.borrow().is_empty(), "selecting changes no text");
}

#[gpui::test]
fn setting_the_settings_search_text_finds_settings(cx: &mut TestAppContext) {
    let (_host, handle) = open_settings(cx);
    let window: AnyWindowHandle = handle.into();
    window.with_view(cx, |_, window, _| window.activate_a11y_for_tests());
    handle.with_view(cx, |_, _, cx| cx.notify());
    cx.run_until_parked();
    ask(
        cx,
        window,
        Action::SetValue,
        ActionData::Value("clean up".into()),
    );
    handle.read_view(cx, |view, cx| {
        assert_eq!(view.search.read(cx).text(), "clean up");
        assert_eq!(view.query, "clean up");
    });
}
