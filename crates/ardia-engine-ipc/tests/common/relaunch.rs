use ardia_engine_ipc::EngineLaunch;

pub fn this_binary_as(test: &str, role: &str) -> EngineLaunch {
    let exe = std::env::current_exe();
    assert!(
        exe.is_ok(),
        "the test binary cannot find itself: {:?}",
        exe.as_ref().err()
    );
    let mut launch = EngineLaunch::new(exe.unwrap_or_default());
    launch.args = [
        "--exact",
        test,
        "--nocapture",
        "--test-threads=1",
        "--quiet",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    launch.envs.push((role.into(), "1".into()));
    launch
}
