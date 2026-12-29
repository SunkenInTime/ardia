use super::TextInput;

pub(super) struct StandsFor {
    shown: String,
    stored: String,
}

impl TextInput {
    pub fn stands_for(&mut self, shown: &str, stored: &str) {
        self.options.stands_for = (shown != stored).then(|| StandsFor {
            shown: shown.to_owned(),
            stored: stored.to_owned(),
        });
    }

    pub(super) fn outgoing_selection(&self) -> Option<String> {
        let selected = self
            .text
            .get(self.selection.clone())
            .filter(|selected| !selected.is_empty())?;
        let whole = selected.len() == self.text.len();
        Some(match &self.options.stands_for {
            Some(address) if whole && selected == address.shown => address.stored.clone(),
            _ => selected.to_owned(),
        })
    }
}
