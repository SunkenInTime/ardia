pub mod relaunch;

use ardia_engine_ipc::EngineLaunch;
use ardia_engine_ipc::engine::run_reference_engine;

pub const ENGINE_CHILD_TEST: &str = "reference_engine_child";
const ENGINE_CHILD_ROLE: &str = "ARDIA_ENGINE_IPC_TEST_ENGINE_CHILD";

pub fn engine_launch() -> EngineLaunch {
    relaunch::this_binary_as(ENGINE_CHILD_TEST, ENGINE_CHILD_ROLE)
}

pub fn serve_when_launched_as_the_engine() {
    if std::env::var_os(ENGINE_CHILD_ROLE).is_none() {
        return;
    }
    let code = match run_reference_engine() {
        Ok(_) => 0,
        Err(error) => {
            eprintln!("reference engine child: {error}");
            2
        }
    };
    std::process::exit(code);
}
