use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gpui::{
    AnyElement, AnyView, App, Bounds, Element, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, SharedString, Window, div,
};

use super::{Composition, Contribution, Portal, SlotId};

pub const MAX_WINDOW_VIEWS: usize = 64;

pub type MakeWindowView = Rc<dyn Fn(&str, &mut App) -> AnyView>;

type ViewMap = RefCell<HashMap<SharedString, AnyView>>;
type Views = Rc<ViewMap>;

thread_local! {
    static CACHES: RefCell<Vec<Weak<ViewMap>>> =
        const { RefCell::new(Vec::new()) };
}

fn remember(views: &Views) {
    CACHES.with_borrow_mut(|caches| {
        caches.retain(|cache| cache.strong_count() > 0);
        caches.push(Rc::downgrade(views));
    });
}

fn live_caches() -> Vec<Views> {
    CACHES.with_borrow_mut(|caches| {
        caches.retain(|cache| cache.strong_count() > 0);
        caches.iter().filter_map(Weak::upgrade).collect()
    })
}

pub fn forget_window(window: &str) -> usize {
    let evicted: Vec<AnyView> = live_caches()
        .iter()
        .filter_map(|views| views.borrow_mut().remove(window))
        .collect();
    let count = evicted.len();
    drop(evicted);
    count
}

pub fn kept_for(window: &str) -> Vec<(&'static str, usize)> {
    let kept = live_caches()
        .iter()
        .filter(|views| views.borrow().contains_key(window))
        .count();
    vec![("chrome_slots::window_views", kept)]
}

pub fn window_view_contribution(
    owner: impl Into<SharedString>,
    slot: SlotId,
    mode: Composition,
    make: MakeWindowView,
) -> Contribution {
    let failed = Rc::new(Cell::new(false));
    let views: Views = Rc::default();
    remember(&views);
    Contribution::new(owner, slot, mode, move |context, inner| {
        if failed.get() {
            return inner.unwrap_or_else(|| div().into_any_element());
        }
        WindowView {
            window: SharedString::from(context.window.to_owned()),
            views: Rc::clone(&views),
            make: Rc::clone(&make),
            inner,
            failed: Rc::clone(&failed),
        }
        .into_any_element()
    })
}

struct WindowView {
    window: SharedString,
    views: Views,
    make: MakeWindowView,
    inner: Option<AnyElement>,
    failed: Rc<Cell<bool>>,
}

impl WindowView {
    fn view(&self, cx: &mut App) -> AnyView {
        if let Some(view) = self.views.borrow().get(&self.window) {
            return view.clone();
        }
        let view = (self.make)(&self.window, cx);
        let mut views = self.views.borrow_mut();
        if views.len() >= MAX_WINDOW_VIEWS {
            let evicted = views.keys().find(|window| **window != self.window).cloned();
            if let Some(evicted) = evicted {
                views.remove(&evicted);
            }
        }
        views.insert(self.window.clone(), view.clone());
        view
    }
}

impl Element for WindowView {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let view = self.view(cx);
        let mut portal = Portal::holding(view, self.inner.take())
            .failing(Rc::clone(&self.failed))
            .into_any_element();
        (portal.request_layout(window, cx), portal)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        portal: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        portal.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        portal: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        portal.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext, Context, InteractiveElement, Render, Styled, TestAppContext, point, px, size,
    };

    use super::super::{compose, register};
    use super::*;

    struct Named(String);

    impl Render for Named {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selector = format!("window-view:{}", self.0);
            div().debug_selector(move || selector).size_full()
        }
    }

    #[gpui::test]
    fn each_browser_window_gets_its_own_view_made_for_it(cx: &mut TestAppContext) {
        let made: Rc<RefCell<Vec<String>>> = Rc::default();
        let log = Rc::clone(&made);
        let handle = cx.update(|cx| {
            register(
                window_view_contribution(
                    "plugin:zen",
                    SlotId::WindowRoot,
                    Composition::Replace,
                    Rc::new(move |window: &str, cx: &mut App| {
                        log.borrow_mut().push(window.to_owned());
                        cx.new(|_| Named(window.to_owned())).into()
                    }),
                ),
                cx,
            )
        });
        let visual = cx.add_empty_window();
        for window in ["w1", "w2", "w1", "w2"] {
            visual.draw(
                point(px(0.0), px(0.0)),
                size(px(400.0), px(300.0)),
                |_, _| {
                    compose(SlotId::WindowRoot, window, None, || {
                        div().into_any_element()
                    })
                },
            );
        }
        assert_eq!(
            *made.borrow(),
            vec!["w1".to_owned(), "w2".to_owned()],
            "one view per window, made once and kept"
        );
        cx.update(|cx| assert!(handle.dispose(cx)));
    }

    #[gpui::test]
    fn closing_a_window_drops_the_view_made_for_it(cx: &mut TestAppContext) {
        type Made = Vec<(String, gpui::WeakEntity<Named>)>;
        let made: Rc<RefCell<Made>> = Rc::default();
        let log = Rc::clone(&made);
        let handle = cx.update(|cx| {
            register(
                window_view_contribution(
                    "plugin:zen",
                    SlotId::WindowRoot,
                    Composition::Replace,
                    Rc::new(move |window: &str, cx: &mut App| {
                        let view = cx.new(|_| Named(window.to_owned()));
                        log.borrow_mut().push((window.to_owned(), view.downgrade()));
                        view.into()
                    }),
                ),
                cx,
            )
        });
        let visual = cx.add_empty_window();
        for window in ["w1", "w2"] {
            visual.draw(
                point(px(0.0), px(0.0)),
                size(px(400.0), px(300.0)),
                |_, _| {
                    compose(SlotId::WindowRoot, window, None, || {
                        div().into_any_element()
                    })
                },
            );
        }
        visual.draw(
            point(px(0.0), px(0.0)),
            size(px(400.0), px(300.0)),
            |_, _| div().into_any_element(),
        );
        assert_eq!(kept_for("w1"), vec![("chrome_slots::window_views", 1)]);
        assert_eq!(forget_window("w1"), 1);
        assert_eq!(forget_window("w1"), 0);
        assert_eq!(kept_for("w1"), vec![("chrome_slots::window_views", 0)]);
        cx.run_until_parked();
        let alive = |window: &str| {
            made.borrow()
                .iter()
                .find(|(made_for, _)| made_for == window)
                .is_some_and(|(_, view)| view.upgrade().is_some())
        };
        assert!(!alive("w1"), "the closed window's view is released");
        assert!(alive("w2"), "other windows keep theirs");
        cx.update(|cx| assert!(handle.dispose(cx)));
        cx.run_until_parked();
        assert!(!alive("w2"), "disposing the contribution drops the rest");
    }
}
