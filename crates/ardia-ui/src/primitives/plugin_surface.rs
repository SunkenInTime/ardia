use std::cell::RefCell;

use gpui::{
    AnyElement, App, Bounds, ContentMask, Corners, Element, GlobalElementId, InspectorElementId,
    LayoutId, LiquidGlassStyle, ParentElement, Pixels, SharedString, Styled, Window, div,
    liquid_glass, prelude::*,
};

use crate::look::Palette;
use crate::scale::px;

pub(crate) const HOST_BORDER: f32 = 1.0;

thread_local! {
    static HOST_CORNERS: RefCell<Vec<Corners<f32>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn inner_radius(radius: f32) -> f32 {
    if radius.is_finite() {
        (radius - HOST_BORDER).max(0.0)
    } else {
        0.0
    }
}

pub(crate) fn bottom_corners(radius: f32) -> Corners<f32> {
    let r = if radius.is_finite() {
        radius.clamp(0.0, 64.0)
    } else {
        0.0
    };
    Corners {
        top_left: 0.0,
        top_right: 0.0,
        bottom_left: r,
        bottom_right: r,
    }
}

pub(crate) fn current_host_corners() -> Option<Corners<f32>> {
    HOST_CORNERS.with_borrow(|stack| stack.last().copied())
}

pub(crate) fn merge_corners(
    explicit: Option<Corners<f32>>,
    inherited: Option<Corners<f32>>,
) -> Corners<f32> {
    let clamp = |value: f32| {
        if value.is_finite() {
            value.clamp(0.0, 64.0)
        } else {
            0.0
        }
    };
    match (explicit, inherited) {
        (Some(raw), Some(host)) => Corners {
            top_left: clamp(raw.top_left).max(host.top_left),
            top_right: clamp(raw.top_right).max(host.top_right),
            bottom_right: clamp(raw.bottom_right).max(host.bottom_right),
            bottom_left: clamp(raw.bottom_left).max(host.bottom_left),
        },
        (Some(raw), None) => raw.map(|r| clamp(*r)),
        (None, Some(host)) => host,
        (None, None) => Corners::default(),
    }
}

fn with_host_corners<R>(corners: Corners<f32>, run: impl FnOnce() -> R) -> R {
    HOST_CORNERS.with_borrow_mut(|stack| stack.push(corners));
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            HOST_CORNERS.with_borrow_mut(|stack| {
                stack.pop();
            });
        }
    }
    let _pop = Pop;
    run()
}

struct RoundedClipFrame {
    corners: Corners<f32>,
    child: AnyElement,
}

impl Element for RoundedClipFrame {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout = with_host_corners(self.corners, || self.child.request_layout(window, cx));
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
        with_host_corners(self.corners, || {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                self.child.prepaint(window, cx);
            });
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let radii = self.corners.map(|r| px(*r));
        with_host_corners(self.corners, || {
            window.with_rounded_clip(bounds, radii, |window| {
                self.child.paint(window, cx);
            });
        });
    }
}

pub(crate) fn rounded_clip_frame(corners: Corners<f32>, child: AnyElement) -> AnyElement {
    let wrapped = div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .rounded_tl(px(corners.top_left))
        .rounded_tr(px(corners.top_right))
        .rounded_bl(px(corners.bottom_left))
        .rounded_br(px(corners.bottom_right))
        .child(child)
        .into_any_element();
    RoundedClipFrame {
        corners,
        child: wrapped,
    }
    .into_any_element()
}

pub(crate) fn host_surface_backing(
    glass_id: SharedString,
    radius: f32,
    p: &Palette,
) -> Option<AnyElement> {
    p.glass.then(|| {
        liquid_glass()
            .id(glass_id)
            .absolute()
            .inset_0()
            .corner_radius(px(radius))
            .style(LiquidGlassStyle::Regular)
            .tint(p.glass_panel_tint)
            .into_any_element()
    })
}

pub(crate) fn host_border_overlay(radius: f32, p: &Palette) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .rounded(px(radius))
        .border_1()
        .border_color(p.card_edge)
        .into_any_element()
}

struct PluginLayerCap {
    max_priority: Option<usize>,
    child: AnyElement,
}

impl Element for PluginLayerCap {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        match self.max_priority {
            Some(max_priority) => window.with_deferred_priority_cap(max_priority, |window| {
                self.child.prepaint(window, cx);
            }),
            None => window.without_deferred_priority_cap(|window| {
                self.child.prepaint(window, cx);
            }),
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
        self.child.paint(window, cx);
    }
}

pub(crate) fn plugin_layer_cap(max_priority: usize, child: AnyElement) -> AnyElement {
    PluginLayerCap {
        max_priority: Some(max_priority),
        child,
    }
    .into_any_element()
}

pub(crate) fn uncapped_chrome(child: AnyElement) -> AnyElement {
    PluginLayerCap {
        max_priority: None,
        child,
    }
    .into_any_element()
}

pub(crate) fn dock_card(
    glass_id: SharedString,
    radius: f32,
    p: &Palette,
    header: AnyElement,
    body: Option<AnyElement>,
) -> AnyElement {
    let inner = bottom_corners(inner_radius(radius));
    let content = div().size_full().children(body).into_any_element();
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .rounded(px(radius))
        .overflow_hidden()
        .when(!p.glass, |this| this.bg(p.card))
        .text_color(p.text)
        .children(host_surface_backing(glass_id, radius, p))
        .child(header)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .relative()
                .child(rounded_clip_frame(inner, content)),
        )
        .child(host_border_overlay(radius, p))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_corners_inherits_host_and_clamps_against_square_bleed() {
        let host = bottom_corners(11.0);
        assert_eq!(merge_corners(None, Some(host)), host);
        assert_eq!(
            merge_corners(Some(Corners::all(0.0)), Some(host)),
            Corners {
                top_left: 0.0,
                top_right: 0.0,
                bottom_left: 11.0,
                bottom_right: 11.0,
            }
        );
        assert_eq!(
            merge_corners(Some(Corners::all(14.0)), Some(host)),
            Corners::all(14.0)
        );
        assert_eq!(
            merge_corners(Some(Corners::all(8.0)), None),
            Corners::all(8.0)
        );
        assert_eq!(merge_corners(None, None), Corners::default());
        assert_eq!(inner_radius(12.0), 11.0);
        assert_eq!(inner_radius(0.5), 0.0);
    }
}
