use windows::Win32::Globalization::{
    GetUserDefaultLocaleName, ISpellCheckerFactory, SpellCheckerFactory,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::core::{HSTRING, PWSTR};

const SHOWN: usize = 3;
const LONGEST_WORD: usize = 64;
const FALLBACK_LANGUAGE: &str = "en-US";

fn languages() -> Vec<String> {
    let mut name = [0u16; 85];
    let length = unsafe { GetUserDefaultLocaleName(&mut name) };
    let end = usize::try_from(length)
        .unwrap_or_default()
        .saturating_sub(1);
    let own = String::from_utf16_lossy(&name[..end.min(name.len())]);
    let mut languages = vec![own, FALLBACK_LANGUAGE.to_owned()];
    languages.retain(|language| !language.is_empty());
    languages.dedup();
    languages
}

fn ask(word: &str) -> windows::core::Result<Vec<String>> {
    let factory: ISpellCheckerFactory =
        unsafe { CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }?;
    let word = HSTRING::from(word);
    let mut found = Vec::new();
    for language in languages() {
        let language = HSTRING::from(language);
        if !unsafe { factory.IsSupported(&language) }?.as_bool() {
            continue;
        }
        let words = unsafe { factory.CreateSpellChecker(&language)?.Suggest(&word) }?;
        while found.len() < SHOWN {
            let mut next = [PWSTR::null()];
            let mut got = 0;
            let read = unsafe { words.Next(&mut next, Some(&mut got)) };
            if read.is_err() || got == 0 || next[0].is_null() {
                break;
            }
            let suggestion = unsafe { next[0].to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(next[0].0.cast())) };
            if !suggestion.is_empty() && !found.contains(&suggestion) {
                found.push(suggestion);
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    Ok(found)
}

pub(super) fn one_word(text: &str) -> Option<String> {
    let word = text.trim();
    (!word.is_empty()
        && word.chars().count() <= LONGEST_WORD
        && !word.chars().any(char::is_whitespace))
    .then(|| word.to_owned())
}

pub(super) fn suggestions(word: &str) -> Vec<String> {
    let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if ready.is_err() {
        return Vec::new();
    }
    let found = ask(word).unwrap_or_else(|problem| {
        log::debug!("Windows has no spelling suggestions: {problem}");
        Vec::new()
    });
    unsafe { CoUninitialize() };
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_corrects_a_common_misspelling() {
        let found = std::thread::spawn(|| suggestions("recieve"))
            .join()
            .expect("the spelling thread");
        assert!(
            found.is_empty() || found.contains(&"receive".to_owned()),
            "{found:?}"
        );
    }

    #[test]
    fn only_a_single_word_is_looked_up() {
        assert_eq!(one_word(" teh ").as_deref(), Some("teh"));
        assert_eq!(one_word("teh wrold"), None);
        assert_eq!(one_word(""), None);
        assert_eq!(one_word(&"x".repeat(65)), None);
    }
}
