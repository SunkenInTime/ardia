#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitKind {
    Plain,
    Alternate,
    Shift,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edit {
    pub deleting: bool,
    pub inserted: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Changed { edit: Edit },
    Submit(SubmitKind),
    Cancel,
    Up,
    Down,
    Tab,
}
