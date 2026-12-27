use crate::counts;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EngineProcessEvent {
    Crashed,
    Hung,
    StartupTimedOut,
    SpawnFailed,
    Restarting,
    GaveUp,
    TeardownFailed,
}

impl EngineProcessEvent {
    pub const fn field(self) -> &'static str {
        match self {
            EngineProcessEvent::Crashed => "engine_process_crashes",
            EngineProcessEvent::Hung => "engine_process_hangs",
            EngineProcessEvent::StartupTimedOut => "engine_process_startup_timeouts",
            EngineProcessEvent::SpawnFailed => "engine_process_spawn_failures",
            EngineProcessEvent::Restarting => "engine_process_restarts",
            EngineProcessEvent::GaveUp => "engine_process_restarts_given_up",
            EngineProcessEvent::TeardownFailed => "engine_process_teardown_failures",
        }
    }
}

pub fn note_engine_process(event: EngineProcessEvent) {
    counts::count(event.field());
}
