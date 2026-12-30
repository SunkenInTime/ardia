use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsEdits(Arc<BTreeMap<String, u64>>);

impl SettingsEdits {
    fn group(key: &str) -> &str {
        match key {
            "splitLinkModifier" => "peekModifier",
            "pageFrameZeroWhenTabsHidden" => "pageFrameZeroInFullScreen",
            _ => key,
        }
    }

    pub(crate) fn note(&mut self, key: &str) {
        let edits = Arc::make_mut(&mut self.0);
        let revision = edits.entry(Self::group(key).to_owned()).or_default();
        *revision = revision.saturating_add(1);
    }

    pub fn retain_current<T>(&self, since: &Self, patch: &mut Vec<(String, T)>) {
        patch.retain(|(key, _)| {
            let key = Self::group(key);
            self.0.get(key) == since.0.get(key)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_delivery_matches_immediate_application_in_every_six_step_history() {
        let keys = ["appearance", "sidebarWidth"];
        for history in 0..5_usize.pow(6) {
            let mut edits = SettingsEdits::default();
            let mut queued = Vec::new();
            let mut actual = [0; 2];
            let mut expected = actual;
            for step in 0..=6 {
                let event = if step == 6 {
                    4
                } else {
                    history / 5_usize.pow(step) % 5
                };
                match event {
                    0 | 1 => {
                        edits.note(keys[event]);
                        actual[event] = 1;
                        expected[event] = 1;
                    }
                    2 | 3 => {
                        queued.push((edits.clone(), event));
                        expected = [event; 2];
                    }
                    _ => {
                        for (since, value) in queued.drain(..) {
                            let mut patch = vec![(keys[0].to_owned(), 0), (keys[1].to_owned(), 1)];
                            edits.retain_current(&since, &mut patch);
                            for (_, key) in patch {
                                actual[key] = value;
                            }
                        }
                        assert_eq!(actual, expected, "history {history}, step {step}");
                    }
                }
            }
        }
    }
}
