use super::*;

#[test]
fn simplified_chinese_tags_pick_simplified_chinese() {
    for tag in [
        "zh-Hans",
        "zh-Hans-CN",
        "zh-Hans-HK",
        "zh-CN",
        "zh-SG",
        "zh",
        "zh_CN.UTF-8",
        "zh_SG",
        "ZH-hans",
    ] {
        assert_eq!(locale_for_tag(tag), Locale::SimplifiedChinese, "{tag}");
    }
}

#[test]
fn traditional_chinese_and_other_tags_fall_back_to_english() {
    for tag in [
        "zh-Hant",
        "zh-Hant-TW",
        "zh-TW",
        "zh-HK",
        "zh-MO",
        "zh_TW.UTF-8",
        "en-US",
        "en",
        "ja-JP",
        "fr",
        "",
        "C",
        "POSIX",
    ] {
        assert_eq!(locale_for_tag(tag), Locale::English, "{tag}");
    }
}

#[test]
fn an_explicit_language_overrides_the_system() {
    let chinese_system = || Locale::SimplifiedChinese;
    let english_system = || Locale::English;
    assert_eq!(resolve(Language::English, chinese_system), Locale::English);
    assert_eq!(
        resolve(Language::SimplifiedChinese, english_system),
        Locale::SimplifiedChinese
    );
    assert_eq!(
        resolve(Language::System, chinese_system),
        Locale::SimplifiedChinese
    );
    assert_eq!(resolve(Language::System, english_system), Locale::English);
}

#[test]
fn english_is_the_default_and_returns_the_source_unchanged() {
    assert_eq!(active(), Locale::English);
    assert_eq!(t("General"), "General");
    assert_eq!(tr("Settings"), "Settings");
    assert_eq!(
        tf(
            "Nothing matches \u{201c}{query}\u{201d}. Try a setting's name or a shorter word, like \u{201c}dark\u{201d} or \u{201c}downloads\u{201d}.",
            &[("query", "x")]
        ),
        "Nothing matches \u{201c}x\u{201d}. Try a setting's name or a shorter word, like \u{201c}dark\u{201d} or \u{201c}downloads\u{201d}."
    );
    assert_eq!(shared(SharedString::new_static("Tabs")).as_ref(), "Tabs");
}

#[test]
fn simplified_chinese_translates_known_copy_and_passes_unknown_text_through() {
    with_locale(Locale::SimplifiedChinese, || {
        assert_eq!(t("General"), "通用");
        assert_eq!(t("Settings"), "设置");
        assert_eq!(tr("a tab named by the user"), "a tab named by the user");
        assert_eq!(text("Profiles").as_ref(), "个人资料");
    });
    assert_eq!(active(), Locale::English);
}

#[test]
fn sync_follows_the_language_setting() {
    with_locale(Locale::English, || {
        assert!(sync(Language::SimplifiedChinese));
        assert_eq!(active(), Locale::SimplifiedChinese);
        assert!(!sync(Language::SimplifiedChinese));
        assert!(sync(Language::English));
        assert_eq!(active(), Locale::English);
    });
}

#[test]
fn the_table_parses_with_no_empty_or_untrimmed_translations() {
    let parsed: HashMap<String, String> =
        serde_json::from_str(ZH_HANS_SOURCE).expect("zh_hans.json parses");
    assert!(parsed.len() > 1000, "{} entries", parsed.len());
    for (english, chinese) in &parsed {
        assert!(!english.is_empty());
        assert!(!chinese.trim().is_empty(), "{english:?} has no translation");
        assert_ne!(english, chinese, "{english:?} is not translated");
        assert_eq!(
            english.starts_with(char::is_whitespace),
            chinese.starts_with(char::is_whitespace),
            "{english:?} -> {chinese:?} leading space"
        );
        assert_eq!(
            english.ends_with(char::is_whitespace),
            chinese.ends_with(char::is_whitespace),
            "{english:?} -> {chinese:?} trailing space"
        );
    }
}

#[test]
fn every_translation_keeps_its_placeholders() {
    for (english, chinese) in entries(Locale::SimplifiedChinese) {
        assert_eq!(
            placeholders(english),
            placeholders(chinese),
            "{english:?} -> {chinese:?}"
        );
    }
}

#[test]
fn fill_replaces_every_named_placeholder() {
    assert_eq!(
        fill("{count} of {total}", &[("count", "2"), ("total", "5")]),
        "2 of 5"
    );
    assert_eq!(fill("no slots", &[("count", "2")]), "no slots");
    assert_eq!(fill("{a}, {a}", &[("a", "x")]), "x, x");
    assert_eq!(fill("{a} {missing} {", &[("a", "x")]), "x {missing} {");
}

#[test]
fn fill_keeps_a_value_that_looks_like_a_placeholder() {
    assert_eq!(
        fill(
            "{first} and {second}",
            &[("first", "{second} Helper"), ("second", "B")]
        ),
        "{second} Helper and B"
    );
    assert_eq!(fill("{name} 和", &[("name", "{name}")]), "{name} 和");
}

#[test]
fn cjk_detection_covers_han_characters_only() {
    assert!(is_cjk('中'));
    assert!(is_cjk('语'));
    assert!(!is_cjk('a'));
    assert!(!is_cjk('⌘'));
    assert!(!is_cjk('，'));
}

fn rust_literal(source: &str) -> Option<String> {
    let mut chars = source.chars();
    if chars.next() != Some('"') {
        return None;
    }
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                '\'' => out.push('\''),
                'u' => {
                    let hex: String = chars
                        .by_ref()
                        .skip_while(|c| *c == '{')
                        .take_while(|c| *c != '}')
                        .collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            other => out.push(other),
        }
    }
    None
}

fn wrapped_literals(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for call in ["i18n::t(", "i18n::tf(", "i18n::text("] {
        let mut rest = source;
        while let Some(at) = rest.find(call) {
            rest = &rest[at + call.len()..];
            if let Some(literal) = rust_literal(rest.trim_start()) {
                found.push(literal);
            }
        }
    }
    found
}

fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the source folder reads") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_wrapped_literal_has_a_simplified_chinese_translation() {
    let mut files = Vec::new();
    sources(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let mut missing = Vec::new();
    let mut seen = 0;
    for file in files.iter().filter(|file| !file.ends_with("i18n/tests.rs")) {
        let source = std::fs::read_to_string(file).expect("a source file reads");
        for literal in wrapped_literals(&source) {
            seen += 1;
            if lookup(Locale::SimplifiedChinese, &literal).is_none() {
                missing.push(format!("{}: {literal:?}", file.display()));
            }
        }
    }
    assert!(seen > 100, "only {seen} wrapped literals");
    assert!(
        missing.is_empty(),
        "missing translations:\n{}",
        missing.join("\n")
    );
}

#[test]
fn rust_literals_unescape_like_the_compiler() {
    assert_eq!(
        rust_literal("\"Also called \\u{201c}\" rest").as_deref(),
        Some("Also called \u{201c}")
    );
    assert_eq!(rust_literal("\"a \\\"b\\\"\"").as_deref(), Some("a \"b\""));
    assert_eq!(rust_literal("name").as_deref(), None);
}
