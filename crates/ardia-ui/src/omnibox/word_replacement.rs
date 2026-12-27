use ardia_state::omnibox::site_search::KeywordBySpace;
use gpui::App;

use super::CommandPanel;
use crate::primitives::text_input::Edit;

type KeywordAndSpaces = (Option<KeywordBySpace>, Vec<usize>);

fn same_start(before: &str, next: &str) -> usize {
    let pairs = before.bytes().zip(next.bytes());
    pairs.take_while(|(a, b)| a == b).count()
}

impl CommandPanel {
    pub(super) fn waiting_keyword(&mut self, before: &str, next: &str) -> Option<KeywordAndSpaces> {
        let mut pending = self.pending_index.take()?;
        let keyword = pending.keyword.filter(|it| next.starts_with(&it.from))?;
        let unchanged = same_start(before, next);
        pending.spaces.retain(|space| *space < unchanged);
        Some((Some(keyword), pending.spaces))
    }

    pub(super) fn space_just_typed(
        &self,
        before: &str,
        next: &str,
        edit: Edit,
        cx: &App,
    ) -> Option<usize> {
        let space = self.input.read(cx).selection().start.checked_sub(1)?;
        let one_more = !edit.deleting && edit.inserted == 1 && next.len() == before.len() + 1;
        (one_more && next.as_bytes().get(space) == Some(&b' ')).then_some(space)
    }

    pub(super) fn replace_words_at(&mut self, spaces: &[usize], cut: usize, cx: &mut App) {
        let spaces = spaces
            .iter()
            .rev()
            .filter_map(|space| space.checked_sub(cut));
        self.typed = self.input.update(cx, |input, cx| {
            for space in spaces {
                input.replace_word_before(space, cx);
            }
            input.typed().to_owned()
        });
    }
}
