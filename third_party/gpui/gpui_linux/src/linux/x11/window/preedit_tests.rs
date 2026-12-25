use super::apply_preedit;
use gpui::{
    App, Bounds, Empty, InputHandler, Pixels, PlatformInputHandler, Point, TestAppContext,
    UTF16Selection, Window,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

#[derive(Clone, Debug, PartialEq)]
struct Field {
    text: String,
    selected: Range<usize>,
    marked: Option<Range<usize>>,
}

#[derive(Debug, PartialEq)]
enum Edit {
    Replace,
    ReplaceAndMark,
}

#[derive(Clone)]
struct Handler {
    field: Rc<RefCell<Field>>,
    edits: Rc<RefCell<Vec<Edit>>>,
}

impl Handler {
    fn replace(&self, range: Option<Range<usize>>, text: &str, mark: bool) {
        let mut field = self.field.borrow_mut();
        let range = range
            .or(field.marked.take())
            .unwrap_or(field.selected.clone());
        field.text.replace_range(range.clone(), text);
        let end = range.start + text.len();
        field.selected = end..end;
        field.marked = (mark && !text.is_empty()).then_some(range.start..end);
    }
}

impl InputHandler for Handler {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut App,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.field.borrow().selected.clone(),
            reversed: false,
        })
    }

    fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        self.field.borrow().marked.clone()
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        self.field.borrow().text.get(range).map(Into::into)
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        _: &mut App,
    ) {
        self.edits.borrow_mut().push(Edit::Replace);
        self.replace(range, text, false);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) {
        self.edits.borrow_mut().push(Edit::ReplaceAndMark);
        self.replace(range, text, true);
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut App) {
        self.field.borrow_mut().marked = None;
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<Bounds<Pixels>> {
        None
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        None
    }
}

fn handler(cx: &mut TestAppContext, field: Field) -> (PlatformInputHandler, Handler) {
    let handler = Handler {
        field: Rc::new(RefCell::new(field)),
        edits: Rc::default(),
    };
    let window = cx.add_window(|_, _| Empty);
    let cx = window
        .update(cx, |_, window, cx| window.to_async(cx))
        .unwrap();
    (
        PlatformInputHandler::new(cx, Box::new(handler.clone())),
        handler,
    )
}

fn composing() -> Field {
    Field {
        text: "kanaABCDE".into(),
        selected: 4..4,
        marked: Some(0..4),
    }
}

#[gpui::test]
fn clearing_the_preedit_after_a_press_keeps_the_selection(cx: &mut TestAppContext) {
    let (mut platform, handler) = handler(cx, composing());
    platform.unmark_text();
    handler.field.borrow_mut().selected = 4..9;
    apply_preedit(&mut platform, "");
    let expected = Field {
        text: "kanaABCDE".into(),
        selected: 4..9,
        marked: None,
    };
    assert_eq!(*handler.field.borrow(), expected);
    assert_eq!(*handler.edits.borrow(), []);
}

#[gpui::test]
fn clearing_the_preedit_removes_the_marked_text(cx: &mut TestAppContext) {
    let (mut platform, handler) = handler(cx, composing());
    apply_preedit(&mut platform, "kan");
    assert_eq!(handler.field.borrow().marked, Some(0..3));
    apply_preedit(&mut platform, "");
    let expected = Field {
        text: "ABCDE".into(),
        selected: 0..0,
        marked: None,
    };
    assert_eq!(*handler.field.borrow(), expected);
    assert_eq!(
        *handler.edits.borrow(),
        [Edit::ReplaceAndMark, Edit::ReplaceAndMark]
    );
}
