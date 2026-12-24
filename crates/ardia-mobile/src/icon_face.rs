use ardia_browsing_core::icon_face as shared;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum IconFace {
    Symbol { name: String },
    Emoji { text: String },
}

#[uniffi::export]
#[must_use]
#[allow(clippy::needless_pass_by_value)]
pub fn icon_face(raw: String) -> Option<IconFace> {
    shared::icon_face(&raw).map(|face| match face {
        shared::IconFace::Symbol(name) => IconFace::Symbol { name },
        shared::IconFace::Emoji(text) => IconFace::Emoji { text },
    })
}
