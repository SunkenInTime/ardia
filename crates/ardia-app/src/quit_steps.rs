use std::fmt::Write;
use std::time::{Duration, Instant};

pub(crate) const SUMMARY_BEFORE_LIMIT: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    NextStart,
    AfterUpdate,
    Session,
    Sync,
    History,
    BlockerRules,
    AppIcon,
    LinkSenders,
    StateFiles,
    SyncChoices,
    CloseFolder,
    UsageCounts,
    Extras,
    UpdateSettings,
    CloseWindows,
    StartNext,
}

impl Step {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Step::NextStart => "choosing what starts next",
            Step::AfterUpdate => "stopping commands left after an update",
            Step::Session => "saving the session",
            Step::Sync => "stopping sync and shared folders",
            Step::History => "saving the history",
            Step::BlockerRules => "saving the blocker's rules",
            Step::AppIcon => "saving the app icon choice",
            Step::LinkSenders => "saving link senders",
            Step::StateFiles => "saving state files",
            Step::SyncChoices => "saving sync choices",
            Step::CloseFolder => "closing the data folder",
            Step::UsageCounts => "finishing the usage counts",
            Step::Extras => "stopping plugins, folder watchers and the control socket",
            Step::UpdateSettings => "saving the update settings",
            Step::CloseWindows => "closing the windows",
            Step::StartNext => "starting what comes next",
        }
    }
}

pub(crate) struct Steps(Vec<(Step, Instant)>);

impl Steps {
    pub(crate) const fn none() -> Self {
        Steps(Vec::new())
    }

    pub(crate) fn begin(&mut self, step: Step, now: Instant) {
        self.0.push((step, now));
    }

    pub(crate) fn end(&mut self, step: Step) {
        if let Some(at) = self.0.iter().position(|(open, _)| *open == step) {
            self.0.remove(at);
        }
    }

    pub(crate) fn summary(&self, now: Instant) -> String {
        let mut line = String::from("the quit is about to run out of time");
        if self.0.is_empty() {
            line.push_str(", between two steps");
        }
        for (at, (step, began)) in self.0.iter().enumerate() {
            let open = now.saturating_duration_since(*began).as_secs_f32();
            let _ = write!(
                line,
                "{}{} (open for {open:.1} s)",
                if at == 0 { " while " } else { ", " },
                step.name()
            );
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_names_every_open_step_and_for_how_long() {
        let began = Instant::now();
        let mut steps = Steps::none();
        steps.begin(Step::Session, began);
        steps.begin(Step::AppIcon, began + Duration::from_secs(1));
        steps.begin(Step::Sync, began + Duration::from_secs(2));
        steps.end(Step::AppIcon);
        assert_eq!(
            steps.summary(began + Duration::from_millis(9_700)),
            "the quit is about to run out of time while saving the session (open for 9.7 s), stopping sync and shared folders (open for 7.7 s)"
        );
        steps.end(Step::Session);
        steps.end(Step::Sync);
        assert_eq!(
            steps.summary(began),
            "the quit is about to run out of time, between two steps"
        );
    }
}
