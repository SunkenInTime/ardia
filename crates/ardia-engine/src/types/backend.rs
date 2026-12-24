use super::EngineBackend;

impl EngineBackend {
    pub fn sleep_answer_names_typed_text(self) -> bool {
        self != Self::Windows
    }
}
