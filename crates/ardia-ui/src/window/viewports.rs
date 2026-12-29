use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ardia_state::TabId;
use gpui::{
    AnyElement, App, Bounds, Corners, Element, Focusable as _, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, NativeView, ParentElement, Pixels, SharedString,
    Styled, Window, div, prelude::*,
};

use crate::content::web_slot::PageSlots;

#[derive(Default)]
struct Mounts {
    declared: Vec<(TabId, Corners<f32>)>,
    previous: Vec<(TabId, Corners<f32>)>,
    views: HashMap<TabId, NativeView>,
    drawn: HashMap<TabId, AnyElement>,
    drawn_ids: HashSet<TabId>,
    allowed: HashSet<TabId>,
    taken: Vec<TabId>,
    background: Option<Hsla>,
    private: bool,
    bounds: HashMap<TabId, Measure>,
    measured: HashMap<TabId, Measure>,
    duplicates: u64,
    foreign: u64,
    capped: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Measure {
    laid_out: Bounds<Pixels>,
    shown: Bounds<Pixels>,
}

pub fn shown_part(bounds: Bounds<Pixels>, mask: Bounds<Pixels>) -> Bounds<Pixels> {
    bounds.intersect(&mask)
}

pub const MAX_VIEWPORTS_PER_WINDOW: usize = 16;
pub const MIN_AWAKE_EDGE: f32 = 1.0;

thread_local! {
    static MOUNTS: RefCell<HashMap<gpui::WindowId, Mounts>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewportReport {
    pub mounted: Vec<TabId>,
    pub live: Vec<TabId>,
    pub duplicates: u64,
    pub foreign: u64,
    pub capped: u64,
}

pub fn on_screen(bounds: Option<Bounds<Pixels>>, viewport: gpui::Size<Pixels>) -> bool {
    let Some(bounds) = bounds else {
        return false;
    };
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if !(width.is_finite() && height.is_finite())
        || width < MIN_AWAKE_EDGE
        || height < MIN_AWAKE_EDGE
    {
        return false;
    }
    let left = f32::from(bounds.origin.x);
    let top = f32::from(bounds.origin.y);
    left < f32::from(viewport.width)
        && top < f32::from(viewport.height)
        && left + width > 0.0
        && top + height > 0.0
}

pub(crate) fn awake(
    window: gpui::WindowId,
    mounted: &[TabId],
    viewport: gpui::Size<Pixels>,
) -> Vec<TabId> {
    mounted
        .iter()
        .filter(|tab| on_screen(shown(window, tab), viewport))
        .take(MAX_VIEWPORTS_PER_WINDOW)
        .cloned()
        .collect()
}

pub(crate) struct Frame {
    pub mounted: Vec<(TabId, Corners<f32>)>,
    pub unmounted: Vec<TabId>,
}

pub(crate) fn begin_frame(
    window: gpui::WindowId,
    allowed: impl IntoIterator<Item = TabId>,
    taken: Vec<TabId>,
    background: Hsla,
    private: bool,
) -> Frame {
    MOUNTS.with_borrow_mut(|all| {
        let Some(mounts) = all.get_mut(&window) else {
            return Frame {
                mounted: Vec::new(),
                unmounted: Vec::new(),
            };
        };
        let next_allowed: HashSet<TabId> = allowed.into_iter().collect();
        let mut declared = std::mem::take(&mut mounts.declared);
        declared.retain(|(tab, _)| next_allowed.contains(tab));
        if !mounts.bounds.is_empty() {
            mounts.measured = std::mem::take(&mut mounts.bounds);
        }
        mounts
            .measured
            .retain(|tab, _| declared.iter().any(|(kept, _)| kept == tab));
        let unmounted = mounts
            .previous
            .iter()
            .filter(|(tab, _)| !declared.iter().any(|(kept, _)| kept == tab))
            .map(|(tab, _)| tab.clone())
            .collect();
        mounts.previous = declared;
        mounts.allowed = next_allowed;
        mounts.taken = taken;
        mounts.background = Some(background);
        mounts.private = private;
        mounts.drawn.clear();
        mounts.drawn_ids.clear();
        Frame {
            mounted: mounts.previous.clone(),
            unmounted,
        }
    })
}

pub(crate) fn idle(window: gpui::WindowId) -> bool {
    MOUNTS.with_borrow(|all| {
        all.get(&window)
            .is_none_or(|mounts| mounts.declared.is_empty() && mounts.previous.is_empty())
    })
}

pub(crate) fn open(window: gpui::WindowId) {
    MOUNTS.with_borrow_mut(|all| {
        all.entry(window).or_default();
    });
}

pub(crate) fn publish(window: gpui::WindowId, views: HashMap<TabId, NativeView>) {
    MOUNTS.with_borrow_mut(|all| {
        if let Some(mounts) = all.get_mut(&window) {
            mounts.views = views;
        }
    });
}

pub(crate) fn publish_drawn(window: gpui::WindowId, drawn: HashMap<TabId, AnyElement>) {
    MOUNTS.with_borrow_mut(|all| {
        if let Some(mounts) = all.get_mut(&window) {
            mounts.drawn_ids = drawn.keys().cloned().collect();
            mounts.drawn = drawn;
        }
    });
}

fn measure(window: gpui::WindowId, tab: &TabId) -> Option<Measure> {
    MOUNTS.with_borrow(|all| {
        let mounts = all.get(&window)?;
        mounts
            .measured
            .get(tab)
            .or_else(|| mounts.bounds.get(tab))
            .copied()
    })
}

pub(crate) fn measured(window: gpui::WindowId, tab: &TabId) -> Option<Bounds<Pixels>> {
    measure(window, tab).map(|measure| measure.laid_out)
}

fn shown(window: gpui::WindowId, tab: &TabId) -> Option<Bounds<Pixels>> {
    measure(window, tab).map(|measure| measure.shown)
}

pub(crate) fn shown_rect(
    window: gpui::WindowId,
    tab: &TabId,
) -> Option<crate::window::layout::Rect> {
    let bounds = shown(window, tab)?;
    Some(crate::window::layout::Rect::new(
        crate::scale::points(bounds.origin.x),
        crate::scale::points(bounds.origin.y),
        crate::scale::points(bounds.size.width),
        crate::scale::points(bounds.size.height),
    ))
}

fn record_bounds(
    window: gpui::WindowId,
    tab: &TabId,
    laid_out: Bounds<Pixels>,
    mask: Bounds<Pixels>,
) -> bool {
    MOUNTS.with_borrow_mut(|all| {
        let Some(mounts) = all.get_mut(&window) else {
            return false;
        };
        let measure = Measure {
            laid_out,
            shown: shown_part(laid_out, mask),
        };
        let moved = mounts
            .measured
            .get(tab)
            .is_none_or(|known| *known != measure);
        mounts.bounds.insert(tab.clone(), measure);
        moved
    })
}

fn redeclare(window: gpui::WindowId, tab: &TabId, corners: Corners<f32>) {
    MOUNTS.with_borrow_mut(|all| {
        if let Some(mounts) = all.get_mut(&window)
            && mounts.allowed.contains(tab)
            && mounts.declared.len() < MAX_VIEWPORTS_PER_WINDOW
            && !mounts.declared.iter().any(|(kept, _)| kept == tab)
        {
            mounts.declared.push((tab.clone(), corners));
        }
    });
}

fn undeclared(window: gpui::WindowId) -> Vec<(TabId, Corners<f32>, Option<NativeView>)> {
    MOUNTS.with_borrow(|all| {
        let Some(mounts) = all.get(&window) else {
            return Vec::new();
        };
        mounts
            .previous
            .iter()
            .filter(|(tab, _)| !mounts.declared.iter().any(|(kept, _)| kept == tab))
            .map(|(tab, corners)| (tab.clone(), *corners, mounts.views.get(tab).cloned()))
            .collect()
    })
}

pub(crate) fn sweep() -> impl IntoElement {
    gpui::canvas(
        |_, window, cx| {
            let id = window.window_handle().window_id();
            let missing = undeclared(id);
            if !missing.is_empty() {
                window.defer(cx, move |window, cx| {
                    let mut detached = false;
                    for (tab, radius, view) in missing {
                        if view.is_some_and(|view| view.focus_handle(cx).is_rendered(window)) {
                            redeclare(id, &tab, radius);
                        } else {
                            detached = true;
                        }
                    }
                    if detached {
                        ardia_telemetry::counts::count("tab_viewports_swept_after_layout");
                        window.refresh();
                    }
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0()
}

pub(crate) fn forget(window: gpui::WindowId) {
    crate::window::viewport_devtools::forget(window);
    MOUNTS.with_borrow_mut(|all| all.remove(&window));
}

pub fn report(window: gpui::WindowId) -> ViewportReport {
    MOUNTS.with_borrow(|all| {
        all.get(&window)
            .map(|mounts| ViewportReport {
                mounted: mounts.previous.iter().map(|(tab, _)| tab.clone()).collect(),
                live: mounts
                    .previous
                    .iter()
                    .filter(|(tab, _)| {
                        mounts.views.contains_key(tab) || mounts.drawn_ids.contains(tab)
                    })
                    .map(|(tab, _)| tab.clone())
                    .collect(),
                duplicates: mounts.duplicates,
                foreign: mounts.foreign,
                capped: mounts.capped,
            })
            .unwrap_or_default()
    })
}

enum Placement {
    Live {
        view: Option<NativeView>,
        drawn: Option<AnyElement>,
        fresh: bool,
        background: Option<Hsla>,
    },
    Duplicate,
    Foreign,
    Capped,
}

fn place(window: gpui::WindowId, tab: &TabId, corners: Corners<f32>) -> Placement {
    MOUNTS.with_borrow_mut(|all| {
        let Some(mounts) = all.get_mut(&window) else {
            return Placement::Foreign;
        };
        if mounts.private || !mounts.allowed.contains(tab) {
            mounts.foreign += 1;
            return Placement::Foreign;
        }
        if mounts.taken.contains(tab) || mounts.declared.iter().any(|(mounted, _)| mounted == tab) {
            mounts.duplicates += 1;
            return Placement::Duplicate;
        }
        if mounts.declared.len() >= MAX_VIEWPORTS_PER_WINDOW {
            if mounts.capped == 0 {
                ardia_telemetry::counts::count("tab_viewports_capped");
            }
            mounts.capped += 1;
            return Placement::Capped;
        }
        mounts.declared.push((tab.clone(), corners));
        Placement::Live {
            view: mounts.views.get(tab).cloned(),
            drawn: mounts.drawn.remove(tab),
            fresh: !mounts.previous.iter().any(|(mounted, _)| mounted == tab),
            background: mounts.background,
        }
    })
}

pub struct TabViewport {
    tab: TabId,
    corners: Corners<f32>,
    explicit_corners: bool,
    child: Option<AnyElement>,
    live: bool,
    pane: Option<gpui::EntityId>,
    parts: Vec<gpui::EntityId>,
}

pub fn tab_viewport(tab: TabId) -> TabViewport {
    TabViewport {
        tab,
        corners: Corners::default(),
        explicit_corners: false,
        child: None,
        live: false,
        pane: crate::window::panes::drawing_pane(),
        parts: crate::window::parts::enclosing_parts(),
    }
}

fn clamp_corner(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 64.0)
    } else {
        0.0
    }
}

impl TabViewport {
    pub fn radius(mut self, radius: f32) -> Self {
        self.corners = Corners::all(clamp_corner(radius));
        self.explicit_corners = true;
        self
    }

    pub fn corners(mut self, corners: Corners<f32>) -> Self {
        self.corners = corners.map(|r| clamp_corner(*r));
        self.explicit_corners = true;
        self
    }

    fn effective_corners(&self) -> Corners<f32> {
        let host = crate::primitives::plugin_surface::current_host_corners();
        crate::primitives::plugin_surface::merge_corners(
            self.explicit_corners.then_some(self.corners),
            host,
        )
    }

    fn keep_across_reuse(&self, window: gpui::WindowId, corners: Corners<f32>) {
        crate::window::panes::note_hole_in(self.pane);
        crate::window::parts::note_hole_in(&self.parts);
        let tab = self.tab.clone();
        crate::window::parts::on_reuse(|| {
            Rc::new(move |_: &mut Window, _: &mut App| redeclare(window, &tab, corners))
        });
    }

    fn build(&mut self, window: &mut Window) -> AnyElement {
        let id = window.window_handle().window_id();
        let corners = self.effective_corners();
        let placement = place(id, &self.tab, corners);
        self.live = matches!(placement, Placement::Live { .. });
        if self.live {
            self.keep_across_reuse(id, corners);
        }
        let kind = match placement {
            Placement::Live { .. } => "tab-viewport",
            Placement::Duplicate => "tab-viewport-duplicate",
            Placement::Foreign => "tab-viewport-unavailable",
            Placement::Capped => "tab-viewport-capped",
        };
        let selector = format!("{kind}:{}", self.tab);
        let shell = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .size_full()
            .relative()
            .overflow_hidden()
            .rounded_tl(crate::scale::px(corners.top_left))
            .rounded_tr(crate::scale::px(corners.top_right))
            .rounded_bl(crate::scale::px(corners.bottom_left))
            .rounded_br(crate::scale::px(corners.bottom_right));
        match placement {
            Placement::Live {
                view,
                drawn,
                fresh,
                background,
            } => {
                if fresh {
                    window.request_animation_frame();
                    crate::window::root_wake::wake_next_frame(window);
                }
                let shell = shell.when_some(background, |shell, fill| shell.bg(fill));
                let docked = crate::window::viewport_devtools::docked_split(
                    id,
                    &self.tab,
                    measured(id, &self.tab),
                );
                match (drawn, docked) {
                    (Some(drawn), _) => {
                        crate::window::viewport_focus::activates_on_press(shell, &self.tab)
                            .child(crate::primitives::plugin_surface::rounded_clip_frame(
                                corners, drawn,
                            ))
                            .into_any_element()
                    }
                    (None, Some((docked, split))) => shell
                        .child(crate::window::viewport_devtools::panes(
                            &self.tab,
                            view,
                            docked,
                            split,
                            PageSlots::current(window),
                        ))
                        .into_any_element(),
                    (None, None) => {
                        shell
                            .when_some(PageSlots::current(window), |shell, slots| {
                                shell.child(slots.measure_shaped(
                                    &self.tab,
                                    corners.map(|r| crate::scale::px(*r)),
                                ))
                            })
                            .when_some(view, |shell, view| {
                                shell.child(div().size_full().child(view))
                            })
                            .into_any_element()
                    }
                }
            }
            Placement::Duplicate | Placement::Foreign | Placement::Capped => {
                shell.into_any_element()
            }
        }
    }
}

impl Element for TabViewport {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut element = self.build(window);
        let layout = element.request_layout(window, cx);
        self.child = Some(element);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if self.live
            && record_bounds(
                window.window_handle().window_id(),
                &self.tab,
                bounds,
                window.content_mask().bounds,
            )
        {
            window.defer(cx, |window, _| window.refresh());
        }
        if let Some(child) = self.child.as_mut() {
            child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = self.child.as_mut() {
            child.paint(window, cx);
        }
    }
}

#[cfg(test)]
#[path = "viewports_tests.rs"]
mod tests;
