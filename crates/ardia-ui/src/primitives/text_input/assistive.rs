use gpui::accesskit::{Action, ActionData, Node, Role, TextPosition, TextSelection};
use gpui::{A11ySubtreeBuilder, Context, StatefulInteractiveElement};
use unicode_segmentation::UnicodeSegmentation;

use super::{EditKind, TextInput};

impl TextInput {
    pub(super) fn a11y_selection(&self) -> (usize, usize) {
        let anchor = if self.reversed {
            self.selection.end
        } else {
            self.selection.start
        };
        let cursor = self.cursor();
        if !self.options.secure && self.text.is_ascii() {
            let len = self.text.len();
            return (anchor.min(len), cursor.min(len));
        }
        let chars = |offset: usize| {
            if self.options.secure {
                self.text
                    .get(..offset)
                    .map_or(0, |head| head.graphemes(true).count())
            } else {
                self.text
                    .get(..offset)
                    .map_or(0, |head| head.chars().count())
            }
        };
        (chars(anchor), chars(cursor))
    }

    fn offset_of_shown_character(&self, index: usize) -> usize {
        let offset = if self.options.secure {
            self.text.grapheme_indices(true).nth(index).map(|at| at.0)
        } else {
            self.text.char_indices().nth(index).map(|at| at.0)
        };
        offset.unwrap_or(self.text.len())
    }

    pub(super) fn answering_assistive_tech<E: StatefulInteractiveElement>(
        field: E,
        cx: &Context<Self>,
    ) -> E {
        let (texts, selections) = (cx.weak_entity(), cx.weak_entity());
        field
            .on_a11y_action(Action::SetValue, move |data, _, cx| {
                if let Some(ActionData::Value(text)) = data {
                    let _ = texts.update(cx, |input, cx| input.replace_all_text(text, cx));
                }
            })
            .on_a11y_action(Action::SetTextSelection, move |data, _, cx| {
                if let Some(ActionData::SetTextSelection(selection)) = data {
                    let _ = selections.update(cx, |input, cx| {
                        input.select_shown_characters(selection, cx);
                    });
                }
            })
    }

    fn replace_all_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = self.pasted_text(text);
        let kind = self.session.is_some().then_some(EditKind::Discrete);
        if self.edit_as(kind, 0..self.text.len(), &text, false, cx) {
            self.paste.cancel();
        }
    }

    fn select_shown_characters(&mut self, selection: &TextSelection, cx: &mut Context<Self>) {
        let anchor = self.offset_of_shown_character(selection.anchor.character_index);
        let focus = self.offset_of_shown_character(selection.focus.character_index);
        self.move_to(anchor, cx);
        self.select_to(focus, cx);
    }
}

pub fn a11y_text_children(
    builder: &mut A11ySubtreeBuilder,
    shown: &str,
    selection: (usize, usize),
) {
    let mut run = Node::new(Role::TextRun);
    run.set_value(shown.to_owned());
    let lengths: Vec<u8> = shown
        .chars()
        .map(|c| u8::try_from(c.len_utf8()).unwrap_or(4))
        .collect();
    run.set_character_lengths(lengths);
    let run_id = builder.synthetic_node_id("text-run");
    builder.push_child(run_id, run);
    let position = |character_index: usize| TextPosition {
        node: run_id,
        character_index,
    };
    builder.parent_node().set_text_selection(TextSelection {
        anchor: position(selection.0),
        focus: position(selection.1),
    });
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use gpui::accesskit::NodeId;
    use gpui::{AppContext, TestAppContext};

    use super::*;

    const FAMILY: &str = "\u{1F469}\u{200D}\u{1F467}";
    const PIECES: [&str; 5] = ["a", "\u{e9}", "\u{65e5}", "e\u{301}", FAMILY];

    fn texts(longest: usize) -> Vec<String> {
        let mut all = vec![String::new()];
        let mut last = 0;
        for _ in 0..longest {
            let end = all.len();
            for at in last..end {
                for piece in PIECES {
                    all.push(format!("{}{piece}", all[at]));
                }
            }
            last = end;
        }
        all
    }

    fn shown_starts(text: &str, secure: bool) -> Vec<usize> {
        let mut starts = Vec::new();
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            starts.push(text.len() - rest.len());
            let piece = PIECES.iter().find(|piece| rest.starts_with(**piece));
            let step = match piece {
                Some(piece) if secure => piece.len(),
                _ => first.len_utf8(),
            };
            rest = &rest[step..];
        }
        starts.push(text.len());
        starts
    }

    fn selecting(anchor: usize, focus: usize) -> TextSelection {
        let at = |character_index| TextPosition {
            node: NodeId(1),
            character_index,
        };
        TextSelection {
            anchor: at(anchor),
            focus: at(focus),
        }
    }

    fn each_selection(
        input: &mut TextInput,
        cx: &mut Context<TextInput>,
        mut then: impl FnMut(&mut TextInput, &mut Context<TextInput>, Range<usize>, bool),
    ) {
        let starts = shown_starts(input.text(), input.options.secure);
        let last = starts.len() - 1;
        for anchor in 0..=last + 2 {
            for focus in 0..=last + 2 {
                input.select_shown_characters(&selecting(anchor, focus), cx);
                let (from, to) = (starts[anchor.min(last)], starts[focus.min(last)]);
                assert_eq!(input.a11y_selection(), (anchor.min(last), focus.min(last)));
                then(input, cx, from.min(to)..from.max(to), from > to);
            }
        }
    }

    #[gpui::test]
    fn every_selection_of_every_short_text_lands_and_reads_back(cx: &mut TestAppContext) {
        let input = cx.new(|cx| TextInput::new("", cx));
        let mut walked = 0;
        input.update(cx, |input, cx| {
            for secure in [false, true] {
                input.set_secure(secure, cx);
                for text in texts(3) {
                    input.set_text(text.as_str(), false, cx);
                    each_selection(input, cx, |input, _, selected, reversed| {
                        let case = format!("{text:?} secure {secure}");
                        assert!(text.get(selected.clone()).is_some(), "{case}");
                        assert_eq!(input.selection, selected, "{case}");
                        assert_eq!(input.reversed, reversed, "{case}");
                        assert_eq!(input.text, text, "{case}");
                        walked += 1;
                    });
                }
            }
        });
        assert!(walked > 10_000, "only {walked} selections");
    }

    type Build = fn(TextInput) -> TextInput;
    type Takes = fn(&str, &str) -> Option<String>;

    fn one_line(value: &str) -> String {
        value.trim_end_matches(['\r', '\n']).replace('\n', " ")
    }

    #[gpui::test]
    fn setting_the_text_from_every_state_replaces_all_of_it_or_nothing(cx: &mut TestAppContext) {
        let fields: [(&str, Build, bool, Takes); 5] = [
            (
                "one line",
                |field| field,
                false,
                |_, new| Some(one_line(new)),
            ),
            (
                "password",
                |field| field,
                true,
                |_, new| Some(one_line(new)),
            ),
            ("lines", TextInput::multiline, false, |_, new| {
                Some(new.replace("\r\n", "\n"))
            }),
            (
                "short",
                |field| field.max_len(3),
                false,
                |old, new| {
                    let new = one_line(new);
                    (new.len() <= 3 || new.len() <= old.len()).then_some(new)
                },
            ),
            (
                "digits",
                |field| field.accepting(|text| text.bytes().all(|byte| byte.is_ascii_digit())),
                false,
                |old, new| {
                    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
                    let new = one_line(new);
                    (digits(&new) || (new.is_empty() && !digits(old))).then_some(new)
                },
            ),
        ];
        let values = ["", "7", "\u{65e5}", "12345", "a\nb", "x\r\n", FAMILY];
        for (name, build, secure, takes) in fields {
            let input = cx.new(|cx| build(TextInput::new("", cx)));
            input.update(cx, |input, cx| {
                input.set_secure(secure, cx);
                for old in texts(2) {
                    for value in values {
                        input.set_text(old.as_str(), false, cx);
                        each_selection(input, cx, |input, cx, selected, reversed| {
                            input.replace_all_text(value, cx);
                            let case = format!("{name}: {old:?} set to {value:?}");
                            match takes(&old, value) {
                                Some(new) => {
                                    assert_eq!(input.text, new, "{case}");
                                    assert_eq!(input.selection, new.len()..new.len(), "{case}");
                                    assert!(!input.reversed, "{case}");
                                }
                                None => {
                                    assert_eq!(input.text, old, "{case}");
                                    assert_eq!(input.selection, selected, "{case}");
                                    assert_eq!(input.reversed, reversed, "{case}");
                                }
                            }
                            let end = shown_starts(&input.text, secure).len() - 1;
                            if takes(&old, value).is_some() {
                                assert_eq!(input.a11y_selection(), (end, end), "{case}");
                            }
                            input.set_text(old.as_str(), false, cx);
                        });
                    }
                }
            });
        }
    }
}
