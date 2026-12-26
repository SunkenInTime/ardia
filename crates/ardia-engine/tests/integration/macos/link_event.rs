use std::path::Path;
use std::process::Command;

#[test]
fn only_a_link_nobody_brought_ardia_forward_for_counts_as_opened_in_the_background() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let executable = std::env::temp_dir().join(format!("ardia-link-event-{}", std::process::id()));
    let built = Command::new("c++")
        .args(["-std=c++20", "-fobjc-arc", "-Wall", "-Wextra", "-Werror"])
        .arg("-I")
        .arg(manifest.join("src/macos"))
        .arg(manifest.join("tests/link_event.mm"))
        .args(["-framework", "Foundation", "-framework", "Carbon", "-o"])
        .arg(&executable)
        .output()
        .expect("c++ runs");
    let errors = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{errors}");
    let ran = Command::new(&executable).output();
    let _ = std::fs::remove_file(&executable);
    let ran = ran.expect("the check runs");
    let wrong = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{wrong}");
}
