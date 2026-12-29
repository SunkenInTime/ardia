use std::env;
use std::fmt::Write;
use std::path::Path;

#[path = "src/settings/keyword_phrase_table.rs"]
mod keyword_phrase_table;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/settings/keyword_phrase_table.rs");
    println!("cargo:rerun-if-changed=src/settings/keyword_phrases.json");
    let (Ok(manifest), Ok(out_dir)) = (env::var("CARGO_MANIFEST_DIR"), env::var("OUT_DIR")) else {
        panic!("cargo sets CARGO_MANIFEST_DIR and OUT_DIR for build scripts");
    };
    let source = Path::new(&manifest).join("src/settings/keyword_phrases.json");
    let text = std::fs::read_to_string(&source)
        .unwrap_or_else(|error| panic!("{}: {error}", source.display()));
    let table = keyword_phrase_table::parse(&text)
        .unwrap_or_else(|error| panic!("{}: {error}", source.display()));
    let mut rust = String::from("pub static PHRASES: &[(&str, &[&str])] = &[\n");
    for (id, phrases) in &table {
        let _ = writeln!(rust, "    ({id:?}, &{phrases:?}),");
    }
    rust.push_str("];\n");
    let out = Path::new(&out_dir).join("keyword_phrases.rs");
    std::fs::write(&out, rust).unwrap_or_else(|error| panic!("{}: {error}", out.display()));
}
