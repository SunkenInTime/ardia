use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

use gpui::SharedString;
use state::settings::Language;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Locale {
    #[default]
    English,
    SimplifiedChinese,
}

impl Locale {
    pub const fn tag(self) -> &'static str {
        match self {
            Locale::English => "en",
            Locale::SimplifiedChinese => "zh-Hans",
        }
    }

    pub const fn index(self) -> u64 {
        match self {
            Locale::English => 0,
            Locale::SimplifiedChinese => 1,
        }
    }
}

thread_local! {
    static ACTIVE: Cell<Locale> = const { Cell::new(Locale::English) };
}

static ZH_HANS_SOURCE: &str = include_str!("zh_hans.json");

static ZH_HANS: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(ZH_HANS_SOURCE).unwrap_or_default());

const TRADITIONAL_REGIONS: [&str; 3] = ["tw", "hk", "mo"];

pub fn locale_for_tag(tag: &str) -> Locale {
    let tag = tag
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .trim()
        .replace('_', "-")
        .to_ascii_lowercase();
    let mut parts = tag.split('-');
    if parts.next() != Some("zh") {
        return Locale::English;
    }
    let rest: Vec<&str> = parts.collect();
    if rest.contains(&"hans") {
        return Locale::SimplifiedChinese;
    }
    if rest.contains(&"hant") || rest.iter().any(|part| TRADITIONAL_REGIONS.contains(part)) {
        return Locale::English;
    }
    Locale::SimplifiedChinese
}

pub fn system_tag() -> Option<String> {
    sys_locale::get_locales().next()
}

pub fn system_locale() -> Locale {
    if cfg!(test) {
        return Locale::English;
    }
    static SYSTEM: OnceLock<Locale> = OnceLock::new();
    *SYSTEM.get_or_init(|| system_tag().map_or(Locale::English, |tag| locale_for_tag(&tag)))
}

pub fn resolve(language: Language, system: impl FnOnce() -> Locale) -> Locale {
    match language {
        Language::System => system(),
        Language::English => Locale::English,
        Language::SimplifiedChinese => Locale::SimplifiedChinese,
    }
}

pub fn active() -> Locale {
    ACTIVE.with(Cell::get)
}

pub fn set(locale: Locale) -> bool {
    ACTIVE.with(|cell| cell.replace(locale) != locale)
}

pub fn sync(language: Language) -> bool {
    set(resolve(language, system_locale))
}

pub fn with_locale<R>(locale: Locale, run: impl FnOnce() -> R) -> R {
    struct Restore(Locale);
    impl Drop for Restore {
        fn drop(&mut self) {
            set(self.0);
        }
    }
    let _restore = Restore(active());
    set(locale);
    run()
}

pub fn lookup(locale: Locale, english: &str) -> Option<&'static str> {
    match locale {
        Locale::English => None,
        Locale::SimplifiedChinese => ZH_HANS.get(english).map(String::as_str),
    }
}

pub fn t(english: &'static str) -> &'static str {
    lookup(active(), english).unwrap_or(english)
}

pub fn tr(english: &str) -> &str {
    lookup(active(), english).unwrap_or(english)
}

pub fn text(english: &str) -> SharedString {
    match lookup(active(), english) {
        Some(found) => SharedString::new_static(found),
        None => SharedString::from(english.to_owned()),
    }
}

pub fn shared(english: SharedString) -> SharedString {
    match lookup(active(), &english) {
        Some(found) => SharedString::new_static(found),
        None => english,
    }
}

pub fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let named = after.find('}').and_then(|close| {
            let name = &after[..close];
            args.iter()
                .find(|(arg, _)| *arg == name)
                .map(|(_, value)| (*value, close))
        });
        match named {
            Some((value, close)) => {
                out.push_str(value);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn tf(english: &'static str, args: &[(&str, &str)]) -> String {
    fill(t(english), args)
}

pub fn both(english: &'static str) -> [&'static str; 2] {
    [
        english,
        lookup(Locale::SimplifiedChinese, english).unwrap_or(""),
    ]
}

pub fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2FA1F}'
    )
}

pub fn entries(locale: Locale) -> Vec<(&'static str, &'static str)> {
    match locale {
        Locale::English => Vec::new(),
        Locale::SimplifiedChinese => ZH_HANS
            .iter()
            .map(|(english, chinese)| (english.as_str(), chinese.as_str()))
            .collect(),
    }
}

pub fn placeholders(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        out.push(&after[..close]);
        rest = &after[close + 1..];
    }
    out.sort_unstable();
    out
}
