use icu_properties::CodePointSetData;
use icu_properties::props::{
    Emoji, EmojiModifier, EmojiModifierBase, EmojiPresentation, RegionalIndicator,
};

const JOINER: char = '\u{200d}';
const EMOJI_STYLE: char = '\u{fe0f}';
const KEYCAP: char = '\u{20e3}';
const BLACK_FLAG: char = '\u{1f3f4}';
const TAG_END: char = '\u{e007f}';
const MOST_CHARS: usize = 32;
const LONGEST_SYMBOL: usize = 64;
const NO_ICON: &str = "square.stack.fill";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconFace {
    Symbol(String),
    Emoji(String),
}

#[must_use]
pub fn icon_face(raw: &str) -> Option<IconFace> {
    let icon = raw.trim();
    if let Some(name) = icon.strip_prefix("symbol:") {
        return (name != NO_ICON).then(|| symbol(name)).flatten();
    }
    single_emoji(icon)
        .map(IconFace::Emoji)
        .or_else(|| symbol(icon))
}

fn symbol(name: &str) -> Option<IconFace> {
    let fits = name.len() <= LONGEST_SYMBOL
        && name.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        });
    fits.then(|| IconFace::Symbol(name.to_owned()))
}

fn single_emoji(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().take(MOST_CHARS + 1).collect();
    if chars.is_empty() || chars.len() > MOST_CHARS {
        return None;
    }
    if let [only] = chars.as_slice() {
        let shown = is_base(*only).then(|| only.to_string())?;
        let is_colored = CodePointSetData::new::<EmojiPresentation>().contains(*only);
        return Some(if is_colored {
            shown
        } else {
            format!("{shown}{EMOJI_STYLE}")
        });
    }
    let is_one = is_flag(&chars) || is_keycap(&chars) || chars.split(|c| *c == JOINER).all(is_part);
    is_one.then(|| text.to_owned())
}

fn is_flag(chars: &[char]) -> bool {
    chars.len() == 2
        && chars
            .iter()
            .all(|c| CodePointSetData::new::<RegionalIndicator>().contains(*c))
}

fn is_keycap(chars: &[char]) -> bool {
    let is_key = |c: &char| c.is_ascii_digit() || matches!(c, '#' | '*');
    matches!(chars, [key, KEYCAP] | [key, EMOJI_STYLE, KEYCAP] if is_key(key))
}

fn is_base(c: char) -> bool {
    !c.is_ascii()
        && CodePointSetData::new::<Emoji>().contains(c)
        && !CodePointSetData::new::<RegionalIndicator>().contains(c)
}

fn is_part(part: &[char]) -> bool {
    let Some((base, rest)) = part.split_first() else {
        return false;
    };
    if !is_base(*base) {
        return false;
    }
    match rest {
        [] | [EMOJI_STYLE] => true,
        [tone] | [tone, EMOJI_STYLE]
            if CodePointSetData::new::<EmojiModifier>().contains(*tone) =>
        {
            CodePointSetData::new::<EmojiModifierBase>().contains(*base)
        }
        [tags @ .., TAG_END] => {
            *base == BLACK_FLAG
                && !tags.is_empty()
                && tags.iter().all(|c| ('\u{e0030}'..='\u{e007a}').contains(c))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{IconFace, icon_face};

    fn emoji(text: &str) -> Option<String> {
        match icon_face(text) {
            Some(IconFace::Emoji(shown)) => Some(shown),
            _ => None,
        }
    }

    #[test]
    fn joined_emoji_flags_keycaps_and_skin_tones_are_one_emoji() {
        for picked in [
            "👨‍💻",
            "🧘‍♂️",
            "👩🏽‍❤️‍💋‍👨🏽",
            "👨‍👩‍👧‍👦",
            "🏳️‍🌈",
            "🏴‍☠️",
            "🇵🇱",
            "🏴󠁧󠁢󠁥󠁮󠁧󠁿",
            "1️⃣",
            "#️⃣",
            "👋🏿",
            "☝🏻",
            "🧑🏽‍🚀",
        ] {
            assert_eq!(emoji(picked).as_deref(), Some(picked), "{picked:?}");
        }
        assert_eq!(emoji(" 🚀\n").as_deref(), Some("🚀"));
    }

    #[test]
    fn a_bare_heart_is_shown_in_color() {
        assert_eq!(emoji("❤").as_deref(), Some("❤\u{fe0f}"));
    }

    #[test]
    fn text_and_more_than_one_emoji_are_not_an_emoji() {
        let family_after_family = "👨‍👩‍👧‍👦‍".repeat(8);
        for text in [
            "",
            " ",
            "A",
            "7",
            "#",
            "é",
            "ä",
            "工",
            "ab",
            "🚀🚀",
            "🚀a",
            "a🚀",
            "🇵",
            "🇵🇱🇵🇱",
            "🚀\u{200d}",
            "\u{200d}🚀",
            "\u{fe0f}",
            "\u{20e3}",
            "🚀🏽",
            "❤\u{fe0e}",
            "🚀\u{e007f}",
            "🏴\u{e007f}",
            "https://example.com/icon.png",
            family_after_family.as_str(),
        ] {
            assert_eq!(emoji(text), None, "{text:?}");
        }
    }

    #[test]
    fn symbols_are_named_with_and_without_their_prefix() {
        let named = |name: &str| Some(IconFace::Symbol(name.to_owned()));
        assert_eq!(icon_face("symbol:briefcase.fill"), named("briefcase.fill"));
        assert_eq!(icon_face("laptopcomputer"), named("laptopcomputer"));
        assert_eq!(icon_face("4k.tv"), named("4k.tv"));
        for other in [
            "symbol:",
            "symbol:🚀",
            "ardia-icon:star",
            "Star",
            "star..fill",
            "https://example.com",
            "symbol:square.stack.fill",
        ] {
            assert_eq!(icon_face(other), None, "{other:?}");
        }
    }
}
