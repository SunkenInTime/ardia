pub const PATIENCE_TO_START: f64 = 3.0;
pub const PATIENCE_TO_SHOW: f64 = 1.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Stage {
    #[default]
    Idle,
    Asked,
    Allowed,
    Started,
    Answered,
    Arrived,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overdue {
    GoAgain,
    EndLoad,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wait {
    pub ticket: u64,
    pub seconds: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LostStep<N, I> {
    heading: Option<(I, Option<I>, bool)>,
    navigation: Option<N>,
    entry: Option<I>,
    from: Option<I>,
    kept: bool,
    lost: Option<I>,
    showing: Option<(I, I)>,
    declined: Option<I>,
    aimed: Option<I>,
    redirected: bool,
    second_try: Option<N>,
    stage: Stage,
    ticket: u64,
}

impl<N, I> Default for LostStep<N, I> {
    fn default() -> Self {
        Self {
            heading: None,
            navigation: None,
            entry: None,
            from: None,
            kept: false,
            lost: None,
            showing: None,
            declined: None,
            aimed: None,
            redirected: false,
            second_try: None,
            stage: Stage::Idle,
            ticket: 0,
        }
    }
}

impl<N, I: PartialEq> LostStep<N, I> {
    pub fn heading_for(&mut self, entry: I, from: Option<I>, kept: bool) {
        if self.entry.as_ref() != Some(&entry) {
            self.forget();
        }
        self.heading = Some((entry, from, kept));
    }

    pub fn asked(
        &mut self,
        navigation: N,
        repeatable: bool,
        same: impl Fn(&N, &N) -> bool,
        leads_to: impl Fn(&I) -> bool,
    ) {
        self.forget();
        let heading = self.heading.take().filter(|(entry, ..)| leads_to(entry));
        let second_try = self.second_try.take_if(|again| same(again, &navigation));
        if let (true, None, Some((entry, from, kept))) = (repeatable, second_try, heading) {
            self.navigation = Some(navigation);
            self.entry = Some(entry);
            self.from = from;
            self.kept = kept;
            self.stage = Stage::Asked;
        }
    }

    pub fn allowed(&mut self, ours: impl Fn(&N) -> bool) -> Option<Wait> {
        let asked = self.is_ours(ours);
        self.moves(asked, Stage::Asked, Stage::Allowed)
            .then(|| self.wait(PATIENCE_TO_START))
    }

    pub fn started(&mut self, ours: impl Fn(&N) -> bool) {
        if self.is_ours(ours) {
            self.moves(true, Stage::Allowed, Stage::Started);
        } else {
            self.forget();
        }
    }

    pub fn answered(&mut self) {
        self.moves(true, Stage::Started, Stage::Answered);
    }

    pub fn data_came(&mut self) -> Option<Wait> {
        self.moves(self.kept, Stage::Answered, Stage::Arrived)
            .then(|| self.wait(PATIENCE_TO_SHOW))
    }

    pub fn settled(&mut self, ours: impl Fn(&N) -> bool) {
        if self.is_ours(ours) {
            self.forget();
        }
    }

    pub fn ended(&mut self) {
        self.forget();
        self.heading = None;
        self.second_try = None;
    }

    pub fn waits_for_start(&self) -> bool {
        self.stage == Stage::Allowed
    }

    pub fn waits_for(&self, ticket: u64) -> bool {
        self.ticket == ticket
            && matches!(self.stage, Stage::Allowed | Stage::Arrived | Stage::Stopped)
    }

    pub fn stopped(&mut self) -> Option<Wait> {
        if matches!(self.stage, Stage::Idle | Stage::Asked) {
            self.ended();
            return None;
        }
        self.stay();
        self.stage = Stage::Stopped;
        Some(self.wait(PATIENCE_TO_SHOW))
    }

    pub fn overdue(&mut self, ticket: u64, stop_waits: bool) -> Option<Overdue> {
        if !self.waits_for(ticket) {
            return None;
        }
        if stop_waits || self.stage == Stage::Stopped {
            self.stay();
            self.forget();
            return Some(Overdue::EndLoad);
        }
        let entry = self.entry.take();
        self.forget();
        self.lost = entry;
        self.redirected = false;
        Some(Overdue::GoAgain)
    }

    pub fn shown_instead_of(&self, listed: &I) -> Option<&I> {
        let (shown, lost) = self.showing.as_ref()?;
        (lost == listed || self.declined.as_ref() == Some(listed)).then_some(shown)
    }

    pub fn landed(&mut self) {
        self.showing = None;
        self.declined = None;
    }

    fn stay(&mut self) {
        if let (Some(shown), Some(lost)) = (self.from.take(), self.entry.take()) {
            self.showing = Some((shown, lost));
            self.declined = None;
        }
    }

    pub fn take_lost(&mut self) -> Option<I> {
        self.lost.take()
    }

    pub fn went_again(&mut self, navigation: Option<N>) {
        if !std::mem::take(&mut self.redirected) {
            self.second_try = navigation;
        }
    }

    pub fn aims_at(&mut self, entry: I) {
        self.aimed = Some(entry);
    }

    pub fn stray_heading(&mut self) -> Option<(&I, &I, &I)> {
        let aimed = self.aimed.take();
        let (entry, ..) = self.heading.as_ref()?;
        let (shown, lost) = self.showing.as_ref()?;
        (aimed.as_ref() != Some(entry)).then_some((entry, shown, lost))
    }

    pub fn go_instead(&mut self, entry: Option<I>) {
        self.forget();
        self.declined = self.heading.take().map(|(entry, ..)| entry);
        self.redirected = entry.is_some();
        self.lost = entry;
    }

    fn is_ours(&self, ours: impl Fn(&N) -> bool) -> bool {
        self.navigation.as_ref().is_some_and(ours)
    }

    fn moves(&mut self, allowed: bool, from: Stage, to: Stage) -> bool {
        let moves = allowed && self.stage == from;
        if moves {
            self.stage = to;
        }
        moves
    }

    fn forget(&mut self) {
        self.navigation = None;
        self.entry = None;
        self.from = None;
        self.lost = None;
        self.stage = Stage::Idle;
    }

    fn wait(&mut self, seconds: f64) -> Wait {
        self.ticket += 1;
        Wait {
            ticket: self.ticket,
            seconds,
        }
    }
}

#[cfg(test)]
mod tests;
