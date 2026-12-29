#[test]
fn the_block_lookup_script_passes_its_page_cases() {
    let suite = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/capture_target/target.test.mjs");
    let output = std::process::Command::new("node")
        .arg("--test")
        .arg(&suite)
        .output()
        .expect("node runs the block lookup cases");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
