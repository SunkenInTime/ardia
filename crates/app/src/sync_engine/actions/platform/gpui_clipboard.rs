use super::ActionContext;
use crate::coordinator::ShellEffect;
use crate::shell::PlatformEffect;
use crate::sync_engine::host::MAIN_TIMEOUT;
use crate::sync_engine::recovery_kit;

pub fn copy_concealed(engine: &ActionContext, text: &str) -> bool {
    let (copy, copied) = PlatformEffect::copy_concealed(text);
    engine.on_main(move |app| app.effect(ShellEffect::Platform(copy)));
    engine
        .host()
        .answer_unless_quitting(&copied, MAIN_TIMEOUT)
        .unwrap_or(false)
}

pub fn copy_file(_engine: &ActionContext, _kit: recovery_kit::TempKit) -> bool {
    false
}
