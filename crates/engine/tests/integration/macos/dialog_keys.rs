use std::path::Path;
use std::process::Command;

#[test]
fn a_native_dialog_gets_its_own_keys_before_the_menu_does() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let executable = std::env::temp_dir().join(format!("ardia-dialog-keys-{}", std::process::id()));
    let built = Command::new("c++")
        .args(["-std=c++20", "-fobjc-arc", "-Wall", "-Wextra", "-Werror"])
        .arg("-I")
        .arg(manifest.join("src/macos"))
        .arg(manifest.join("tests/dialog_keys.mm"))
        .args(["-framework", "AppKit", "-o"])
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
