use ardia_app::translate::native::{
    Answer, Answered, LanguageStatus, Problem, Translator, system_translator,
};
use futures::FutureExt as _;

use super::common::native::{Run, pump_until};

const TOLD_FOR_EVERYTHING: &str = "Unable to Translate";
const COMMON: [&str; 12] = [
    "fr", "de", "es", "it", "pt", "ja", "ko", "ru", "tr", "pl", "vi", "nl",
];

fn answered<T>(mut answer: Answer<T>) -> Result<T, String> {
    let mut found = None;
    pump_until(60, || {
        found = answer.as_mut().now_or_never();
        found.is_some()
    });
    found.unwrap_or_else(|| Err("no answer within 60 s".to_owned()))
}

fn translated(model: &dyn Translator, source: &str) -> Result<Answered, String> {
    answered(model.open("harness"))?;
    let blocks = vec![
        vec!["Bonjour tout le monde".to_owned()],
        vec!["Bonjour ".to_owned(), "le monde".to_owned()],
    ];
    answered(model.translate_blocks(source, "en", blocks, "harness"))
}

pub(crate) fn run() {
    let mut run = Run {
        failures: Vec::new(),
        passed: 0,
    };
    let model = system_translator();
    let version = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .expect("sw_vers");
    let version = String::from_utf8_lossy(&version.stdout).into_owned();
    let major: u32 = version.split('.').next().unwrap().parse().expect(&version);
    if major < 26 {
        eprintln!("skipping: macOS {version} has no translation to ask");
        return;
    }
    run.check("the translation library loads", model.available());
    let unknown = translated(model.as_ref(), "xx");
    eprintln!("a language the Mac doesn't know: {unknown:?}");
    run.check(
        "a language the Mac doesn't know says so",
        matches!(
            unknown,
            Ok(Answered { blocks, problem: Some(Problem::Other(text)) })
                if blocks == vec![None, None] && !text.is_empty() && text != TOLD_FOR_EVERYTHING
        ),
    );
    run.check(
        "a language the Mac doesn't know never gets ready",
        answered(model.ready("xx", "en")) == Ok(false),
    );
    let missing = COMMON.iter().find(|source| {
        answered(model.status(source, "en")) == Ok(LanguageStatus::Supported)
            && answered(model.ready(source, "en")) == Ok(false)
    });
    match missing {
        Some(source) => run.check(
            "a language that isn't downloaded is told apart",
            translated(model.as_ref(), source)
                == Ok(Answered {
                    blocks: vec![None, None],
                    problem: Some(Problem::NotInstalled),
                }),
        ),
        None if std::env::var_os("CI").is_some() => {
            run.check("CI's Macs have a language that isn't downloaded", false);
        }
        None => {
            eprintln!(
                "NOT CHECKED: every common language is downloaded here, so none can be told apart"
            );
        }
    }
    eprintln!("{} passed, {} failed", run.passed, run.failures.len());
    std::process::exit(i32::from(!run.failures.is_empty()));
}
