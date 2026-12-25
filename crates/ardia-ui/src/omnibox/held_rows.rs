use ardia_state::omnibox::suggest::Suggestion;

pub fn same_rows(a: &[Suggestion], b: &[Suggestion]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.key() == y.key())
}

pub fn rows_wait(
    holding: bool,
    shown_key: Option<&str>,
    shown: &[Suggestion],
    key: &str,
    next: &[Suggestion],
) -> bool {
    holding && shown_key == Some(key) && !shown.is_empty() && !same_rows(shown, next)
}
