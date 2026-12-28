use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use ardia_engine::ViewToken;
use ardia_state::{BrowserState, TabId, WindowId};
use gpui::{App, NativeView, NativeViewId, Subscription, Window};

use crate::host::UiHost;
use crate::window::native_views::NativeViews;

const LEAVING_GIVE_UP: Duration = Duration::from_millis(500);

#[derive(Clone)]
struct Pages<I, V> {
    drawn: Vec<(ViewToken, I)>,
    submitted: Vec<(ViewToken, I)>,
    may_show: Vec<(ViewToken, I)>,
    told: Vec<ViewToken>,
    leaving: Vec<(I, V)>,
    checking: bool,
}

impl<I, V> Default for Pages<I, V> {
    fn default() -> Self {
        Self {
            drawn: Vec::new(),
            submitted: Vec::new(),
            may_show: Vec::new(),
            told: Vec::new(),
            leaving: Vec::new(),
            checking: false,
        }
    }
}

impl<I: Copy + PartialEq, V> Pages<I, V> {
    fn add(&mut self, page: ViewToken, view: I) {
        self.drawn.push((page, view));
        if !self.may_show(view) {
            self.may_show.push((page, view));
        }
    }

    fn may_show(&self, view: I) -> bool {
        self.may_show.iter().any(|(_, shown)| *shown == view)
    }

    fn submit(&mut self) {
        self.submitted.clone_from(&self.drawn);
    }

    fn settle(&mut self) -> Vec<(I, V)> {
        self.may_show.clone_from(&self.submitted);
        for (page, view) in &self.drawn {
            if !self.may_show.iter().any(|(_, shown)| shown == view) {
                self.may_show.push((*page, *view));
            }
        }
        let may_show = &self.may_show;
        self.leaving
            .extract_if(.., |(view, _)| {
                !may_show.iter().any(|(_, shown)| shown == view)
            })
            .collect()
    }

    fn waits(&self) -> bool {
        self.may_show
            .iter()
            .any(|page| !self.submitted.contains(page) && !self.drawn.contains(page))
    }

    fn give_up(&mut self, view: I) -> Vec<(I, V)> {
        self.leaving
            .extract_if(.., |(leaving, _)| *leaving == view)
            .collect()
    }

    fn report(&mut self) -> Option<Vec<ViewToken>> {
        let mut shown: smallvec::SmallVec<[ViewToken; 4]> =
            self.may_show.iter().map(|(page, _)| *page).collect();
        shown.sort_unstable();
        shown.dedup();
        (self.told.as_slice() != shown.as_slice()).then(|| {
            self.told.clear();
            self.told.extend_from_slice(&shown);
            shown.into_vec()
        })
    }
}

#[derive(Clone, Default)]
pub(crate) struct DrawnPages(Rc<RefCell<Pages<NativeViewId, NativeView>>>);

impl DrawnPages {
    pub(super) fn begin(&self) {
        self.0.borrow_mut().drawn.clear();
    }

    pub(super) fn add(
        &self,
        natives: &NativeViews,
        tab: Option<&TabId>,
        view: Option<&NativeView>,
    ) {
        if let Some(view) = view
            && let Some(page) = tab.and_then(|tab| natives.page_token(tab))
        {
            self.0.borrow_mut().add(page, view.id());
        }
    }

    pub(super) fn keep_closed(
        &self,
        natives: &NativeViews,
        state: &BrowserState,
        window: &Window,
        cx: &App,
    ) {
        let owner = window.window_handle().window_id();
        let closed = natives.views_where(owner, |tab| state.tab(tab.as_str()).is_none(), cx);
        for (page, view) in closed {
            let mut pages = self.0.borrow_mut();
            if !pages.may_show(page) {
                continue;
            }
            pages.leaving.push((page, view));
            drop(pages);
            let pages = self.clone();
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor().timer(LEAVING_GIVE_UP).await;
                    let late = pages.0.borrow_mut().give_up(page);
                    drop(late);
                })
                .detach();
        }
    }

    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        self.0.borrow().leaving.len()
    }

    pub(super) fn tell_when_shown(
        &self,
        host: &Arc<dyn UiHost>,
        id: &WindowId,
        window: &Window,
    ) -> Subscription {
        let (pages, host, id) = (self.clone(), Arc::clone(host), id.clone());
        window.on_frame_presented(move |_, window, _| {
            pages.0.borrow_mut().submit();
            pages.check(&host, &id, window);
        })
    }

    fn check(&self, host: &Arc<dyn UiHost>, id: &WindowId, window: &Window) {
        let shown = window.native_view_placements_shown();
        let left = shown.then(|| self.0.borrow_mut().settle());
        drop(left);
        let report = self.0.borrow_mut().report();
        if let Some(pages) = report {
            host.pages_on_screen(id, pages);
        }
        if shown || !self.0.borrow().waits() {
            return;
        }
        if std::mem::replace(&mut self.0.borrow_mut().checking, true) {
            return;
        }
        let (pages, host, id) = (self.clone(), Arc::clone(host), id.clone());
        window.watch_next_frame(move |window, _| {
            pages.0.borrow_mut().checking = false;
            pages.check(&host, &id, window);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug)]
    enum Step {
        Show(usize),
        Close(usize),
        Reopen(usize),
        Draw,
        DrawFails,
        Appear,
        Check,
    }

    const STEPS: [Step; 10] = [
        Step::Show(0),
        Step::Show(1),
        Step::Close(0),
        Step::Close(1),
        Step::Reopen(0),
        Step::Reopen(1),
        Step::Draw,
        Step::DrawFails,
        Step::Appear,
        Step::Check,
    ];

    #[derive(Clone, Default)]
    struct Screen {
        pages: Pages<u32, ()>,
        open: [Option<u32>; 2],
        last: u32,
        active: Option<usize>,
        waiting: Option<Option<(usize, u32)>>,
        visible: Option<(usize, u32)>,
        told: Vec<ViewToken>,
    }

    fn page(view: u32) -> ViewToken {
        ViewToken::from_raw(view.into()).expect("views count from one")
    }

    #[test]
    fn repeated_presentations_reuse_the_page_lists_and_only_report_changes() {
        let mut pages = Pages::<u32, ()>::default();
        pages.add(page(2), 2);
        pages.add(page(1), 1);
        pages.submit();
        assert!(pages.settle().is_empty());
        assert_eq!(pages.report(), Some(vec![page(1), page(2)]));
        let buffers = (
            pages.submitted.as_ptr(),
            pages.may_show.as_ptr(),
            pages.told.as_ptr(),
        );
        for order in [[2, 1], [1, 2], [2, 1]] {
            pages.drawn.clear();
            for view in order {
                pages.add(page(view), view);
            }
            pages.submit();
            assert!(pages.settle().is_empty());
            assert_eq!(pages.report(), None);
            assert_eq!(
                buffers,
                (
                    pages.submitted.as_ptr(),
                    pages.may_show.as_ptr(),
                    pages.told.as_ptr()
                )
            );
        }
        pages.drawn.clear();
        pages.add(page(2), 2);
        pages.submit();
        assert!(pages.settle().is_empty());
        assert_eq!(pages.report(), Some(vec![page(2)]));
        assert_eq!(pages.told.as_ptr(), buffers.2);
    }

    impl Screen {
        fn open(&mut self, index: usize) {
            if self.open[index].is_none() {
                self.last += 1;
                self.open[index] = Some(self.last);
            }
        }

        fn draw(&mut self) -> Option<(usize, u32)> {
            self.pages.drawn.clear();
            let shown = self
                .active
                .and_then(|index| Some((index, self.open[index]?)));
            if let Some((_, view)) = shown {
                self.pages.add(page(view), view);
            }
            shown
        }

        fn check(&mut self) {
            if self.waiting.is_none() {
                self.pages.settle();
            }
            if let Some(told) = self.pages.report() {
                self.told = told;
            }
            self.pages.checking = self.waiting.is_some() && self.pages.waits();
        }

        fn take(&mut self, step: Step) {
            match step {
                Step::Show(index) => {
                    if self.open[index].is_some() {
                        self.active = Some(index);
                    }
                }
                Step::Close(index) => {
                    if let Some(view) = self.open[index].take() {
                        if self.pages.may_show(view) {
                            self.pages.leaving.push((view, ()));
                        }
                        if self.active == Some(index) {
                            self.active = (0..2).find(|other| self.open[*other].is_some());
                        }
                    }
                }
                Step::Reopen(index) => self.open(index),
                Step::Draw => {
                    let drawn = self.draw();
                    self.waiting = Some(drawn);
                    self.pages.submit();
                    self.check();
                }
                Step::DrawFails => {
                    self.draw();
                }
                Step::Appear => {
                    if let Some(newest) = self.waiting.take() {
                        self.visible = newest;
                    }
                }
                Step::Check => {
                    if self.pages.checking {
                        self.check();
                    }
                }
            }
        }

        fn holds(&self) -> bool {
            let Some((index, view)) = self.visible else {
                return true;
            };
            let kept = self.pages.leaving.iter().any(|(left, ())| *left == view);
            (self.open[index] == Some(view) || kept) && self.told.contains(&page(view))
        }

        fn ends_clean(mut self) -> bool {
            for step in [Step::Draw, Step::Appear, Step::Check] {
                self.take(step);
            }
            let active = self.active.and_then(|index| self.open[index]);
            let shown: Vec<ViewToken> = active.map(page).into_iter().collect();
            let settled = self.pages.leaving.is_empty() && self.told == shown;
            self.take(Step::Draw);
            settled && !self.pages.checking
        }
    }

    fn walk(screen: &Screen, left: u32, path: &mut Vec<Step>) {
        if left == 0 {
            assert!(screen.clone().ends_clean(), "a closed page stays: {path:?}");
            return;
        }
        for step in STEPS {
            let mut next = screen.clone();
            next.take(step);
            path.push(step);
            assert!(next.holds(), "the page on screen was dropped: {path:?}");
            walk(&next, left - 1, path);
            path.pop();
        }
    }

    #[test]
    fn no_order_of_switching_closing_and_drawing_drops_the_page_on_screen() {
        let mut screen = Screen::default();
        screen.open(0);
        screen.open(1);
        for step in [Step::Show(0), Step::Draw, Step::Appear, Step::Check] {
            screen.take(step);
        }
        walk(&screen, 6, &mut Vec::new());
    }
}
