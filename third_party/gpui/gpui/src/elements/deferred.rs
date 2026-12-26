use crate::{
    AnyElement, App, Bounds, Element, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    Pixels, Window,
};

/// Builds a `Deferred` element, which delays the layout and paint of its child.
pub fn deferred(child: impl IntoElement) -> Deferred {
    Deferred {
        child: Some(child.into_any_element()),
        priority: 0,
        fast_beyond_window: false,
    }
}

/// An element which delays the painting of its child until after all of
/// its ancestors, while keeping its layout as part of the current element tree.
pub struct Deferred {
    child: Option<AnyElement>,
    priority: usize,
    pub(crate) fast_beyond_window: bool,
}

impl Deferred {
    /// Sets the `priority` value of the `deferred` element, which
    /// determines the drawing order relative to other deferred elements,
    /// with higher values being drawn on top.
    pub fn with_priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }
}

impl Element for Deferred {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<crate::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout_id = self.child.as_mut().unwrap().request_layout(window, cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let child = self.child.take().unwrap();
        let element_offset = window.element_offset();
        window.defer_draw(child, element_offset, self.priority, None);
        crate::fast::beyond_window::opt_in(window, self.fast_beyond_window, _bounds.origin);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

impl Deferred {
    /// Sets a priority for the element. A higher priority conceptually means painting the element
    /// on top of deferred draws with a lower priority (i.e. closer to the viewer).
    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use crate::{
        AnyElement, App, AvailableSpace, Bounds, ContentMask, Context, Element, Entity,
        GlobalElementId, InspectorElementId, LayoutId, Modifiers, MouseButton, Pixels,
        StyleRefinement, TestAppContext, Window, anchored, canvas, deferred, div, point,
        prelude::*, px, size,
    };

    struct SubscriptionLeaf {
        value: usize,
        output: Rc<Cell<usize>>,
    }

    struct SubscriptionPanel {
        leaf: Entity<SubscriptionLeaf>,
        deferred_child: bool,
        renders: Rc<Cell<usize>>,
    }

    impl Render for SubscriptionPanel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            let leaf = self.leaf.clone();
            let child = crate::canvas(
                |_, _, _| {},
                move |_, _, _, cx| {
                    let leaf = leaf.read(cx);
                    leaf.output.set(leaf.value);
                },
            )
            .size(px(50.));
            if self.deferred_child {
                deferred(child).into_any_element()
            } else {
                child.into_any_element()
            }
        }
    }

    struct SubscriptionRoot {
        panel: Entity<SubscriptionPanel>,
        deferred_panel: bool,
        renders: Rc<Cell<usize>>,
    }

    impl Render for SubscriptionRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            let panel = self
                .panel
                .clone()
                .cached(StyleRefinement::default().size(px(100.)));
            if self.deferred_panel {
                deferred(panel).into_any_element()
            } else {
                panel.into_any_element()
            }
        }
    }

    #[gpui::test]
    fn test_cached_reuse_keeps_entity_subscriptions(cx: &mut TestAppContext) {
        for deferred_child in [true, false] {
            for deferred_panel in [false, true] {
                let output = Rc::new(Cell::new(0));
                let renders = Rc::new(Cell::new(0));
                let root_renders = Rc::new(Cell::new(0));
                let leaf = cx.new(|_| SubscriptionLeaf {
                    value: 1,
                    output: output.clone(),
                });
                let panel = cx.new(|_| SubscriptionPanel {
                    leaf: leaf.clone(),
                    deferred_child,
                    renders: renders.clone(),
                });
                let window = cx.open_window(size(px(800.), px(600.)), |_, _| SubscriptionRoot {
                    panel,
                    deferred_panel,
                    renders: root_renders.clone(),
                });
                cx.run_until_parked();
                assert_eq!(output.get(), 1);
                let initial_renders = renders.get();
                for _ in 0..2 {
                    window
                        .update(cx, |_, _, cx| cx.notify())
                        .expect("notify root");
                    cx.run_until_parked();
                    assert_eq!(
                        renders.get(),
                        initial_renders,
                        "panel should reuse its cache"
                    );
                }

                let renders_before_notify = root_renders.get();
                leaf.update(cx, |leaf, cx| {
                    leaf.value = 2;
                    cx.notify();
                });
                cx.run_until_parked();
                let context =
                    format!("deferred child {deferred_child}, deferred panel {deferred_panel}");
                // gpui-fast's retained mode redraws only the view that read the leaf.
                let fast_redrew_panel = renders.get() > initial_renders;
                assert!(
                    root_renders.get() > renders_before_notify || fast_redrew_panel,
                    "leaf notification should redraw: {context}"
                );
                // A plain entity read has no dispatch-tree path to invalidate the
                // cached panel, so refresh to run the paint callback again.
                window
                    .update(cx, |_, window, _| window.refresh())
                    .expect("refresh canvas");
                cx.run_until_parked();
                assert_eq!(output.get(), 2, "{context}");
            }
        }
    }

    /// A stand-in for a dock panel hosting a popover (deferred draw) whose
    /// content opens another popover (a deferred draw created while
    /// prepainting the first one's content).
    struct PanelView;

    impl Render for PanelView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().key_context("Panel").size_full().child(
                deferred(
                    anchored().position(point(px(10.), px(10.))).child(
                        div().key_context("Popover").w(px(200.)).h(px(200.)).child(
                            deferred(
                                anchored().position(point(px(30.), px(30.))).child(
                                    div()
                                        .key_context("NestedMenu")
                                        .debug_selector(|| "NESTED_MENU".into())
                                        .w(px(50.))
                                        .h(px(50.)),
                                ),
                            )
                            .with_priority(2),
                        ),
                    ),
                )
                .with_priority(1),
            )
        }
    }

    struct RootView {
        panel: Entity<PanelView>,
    }

    impl Render for RootView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().key_context("Root").size_full().child(
                self.panel
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
        }
    }

    /// Regression test for a crash with nested deferred draws (e.g. a popover
    /// menu inside a popover hosted by a cached dock panel). Prepaint indices
    /// recorded during the deferred draw rounds must index the same
    /// `deferred_draws` vector that `reuse_prepaint` slices on the next frame;
    /// previously they were measured against a transient per-round vector, so
    /// reusing the panel's subtree grafted the wrong deferred draws and
    /// panicked in the dispatch tree.
    #[gpui::test]
    fn test_nested_deferred_draws_with_reused_views(cx: &mut TestAppContext) {
        let window = cx.open_window(size(px(800.), px(600.)), |_, cx| {
            let panel = cx.new(|_| PanelView);
            RootView { panel }
        });
        cx.run_until_parked();

        let menu_bounds = window
            .update(cx, |_, window, _| {
                window
                    .rendered_frame
                    .debug_bounds
                    .get("NESTED_MENU")
                    .copied()
            })
            .unwrap()
            .expect("NESTED_MENU debug bounds not found");
        assert_eq!(menu_bounds.size, size(px(50.), px(50.)));

        // Re-render only the root view; the panel is cached, so its subtree -
        // including both deferred draw records - is reused from the previous
        // frame.
        window.update(cx, |_, _, cx| cx.notify()).unwrap();
        cx.run_until_parked();

        // Reuse the subtree a second time, exercising ranges that were
        // themselves recorded during a reused frame.
        window.update(cx, |_, _, cx| cx.notify()).unwrap();
        cx.run_until_parked();

        // Re-render the panel itself again to prove the popovers still draw.
        window
            .update(cx, |root, _, cx| {
                root.panel.update(cx, |_, cx| cx.notify());
            })
            .unwrap();
        cx.run_until_parked();

        window
            .update(cx, |_, window, _| {
                assert_eq!(window.rendered_frame.deferred_draws.len(), 2);
                assert!(
                    window
                        .rendered_frame
                        .debug_bounds
                        .contains_key("NESTED_MENU")
                );
            })
            .unwrap();
    }

    struct MaskedOverlayView(Rc<Cell<usize>>);

    impl Render for MaskedOverlayView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.0.clone();
            let on_click = move |_: &_, _: &mut _, _: &mut _| clicks.set(clicks.get() + 1);
            let overlay = |bounds: Bounds<_>, window: &mut Window, cx: &mut _| {
                let mut overlay = div().size(px(200.)).occlude().into_any_element();
                overlay.layout_as_root(AvailableSpace::min_size(), window, cx);
                let mask = ContentMask {
                    bounds: Bounds::new(bounds.origin, size(px(100.), px(200.))),
                };
                window.defer_draw(overlay, bounds.origin, 1, Some(mask));
            };
            div()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .size(px(200.))
                        .on_mouse_down(MouseButton::Left, on_click),
                )
                .child(canvas(overlay, |_, _, _, _| {}).size_full())
        }
    }

    #[gpui::test]
    fn test_deferred_content_mask_clips_hitboxes(cx: &mut TestAppContext) {
        let clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let clicks = clicks.clone();
            |_, _| MaskedOverlayView(clicks)
        });
        cx.run_until_parked();

        cx.simulate_click(point(px(50.), px(50.)), Modifiers::none());
        assert_eq!(clicks.get(), 0, "the visible overlay should block clicks");

        cx.simulate_click(point(px(150.), px(50.)), Modifiers::none());
        assert_eq!(clicks.get(), 1, "the clipped area should not block clicks");
    }

    struct CapElement {
        cap: Option<usize>,
        child: AnyElement,
    }

    impl Element for CapElement {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn request_layout(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            window: &mut Window,
            cx: &mut App,
        ) -> (LayoutId, ()) {
            (self.child.request_layout(window, cx), ())
        }

        fn prepaint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            _: &mut (),
            window: &mut Window,
            cx: &mut App,
        ) {
            match self.cap {
                Some(cap) => window.with_deferred_priority_cap(cap, |window| {
                    self.child.prepaint(window, cx);
                }),
                None => window.without_deferred_priority_cap(|window| {
                    self.child.prepaint(window, cx);
                }),
            }
        }

        fn paint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            _: &mut (),
            _: &mut (),
            window: &mut Window,
            cx: &mut App,
        ) {
            self.child.paint(window, cx);
        }
    }

    struct CappedOverlayView {
        plugin_clicks: Rc<Cell<usize>>,
        chrome_clicks: Rc<Cell<usize>>,
    }

    impl Render for CappedOverlayView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let plugin_direct = self.plugin_clicks.clone();
            let plugin_nested = self.plugin_clicks.clone();
            let chrome = self.chrome_clicks.clone();
            let plugin_tree = div()
                .size_full()
                .child(
                    deferred(
                        div()
                            .absolute()
                            .left(px(10.))
                            .top(px(10.))
                            .size(px(100.))
                            .bg(crate::rgb(0x111111))
                            .occlude()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                plugin_direct.set(plugin_direct.get() + 1);
                            })
                            .child(
                                deferred(
                                    div()
                                        .absolute()
                                        .left(px(10.))
                                        .top(px(10.))
                                        .size(px(100.))
                                        .bg(crate::rgb(0x222222))
                                        .occlude()
                                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                            plugin_nested.set(plugin_nested.get() + 1);
                                        }),
                                )
                                .with_priority(999),
                            ),
                    )
                    .with_priority(999),
                )
                .child(CapElement {
                    cap: None,
                    child: deferred(
                        div()
                            .absolute()
                            .left(px(10.))
                            .top(px(10.))
                            .size(px(100.))
                            .bg(crate::rgb(0x333333))
                            .occlude()
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                chrome.set(chrome.get() + 1);
                                cx.stop_propagation();
                            }),
                    )
                    .with_priority(3)
                    .into_any_element(),
                })
                .into_any_element();
            div().size_full().child(CapElement {
                cap: Some(0),
                child: plugin_tree,
            })
        }
    }

    #[gpui::test]
    fn deferred_priority_cap_clamps_direct_and_nested_paint_and_hit_order(cx: &mut TestAppContext) {
        let plugin_clicks = Rc::new(Cell::new(0));
        let chrome_clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let plugin_clicks = plugin_clicks.clone();
            let chrome_clicks = chrome_clicks.clone();
            |_, _| CappedOverlayView {
                plugin_clicks,
                chrome_clicks,
            }
        });
        cx.run_until_parked();

        cx.simulate_click(point(px(50.), px(50.)), Modifiers::none());
        assert_eq!(chrome_clicks.get(), 1);
        assert_eq!(plugin_clicks.get(), 0);

        cx.update(|window, _| {
            let scene = window.rendered_scene();
            let order_of = |hex: u32| {
                let target = crate::Hsla::from(crate::rgb(hex));
                scene
                    .quads
                    .iter()
                    .find(|q| q.background.solid == target)
                    .map(|q| q.order)
                    .expect("quad painted")
            };
            let direct = order_of(0x111111);
            let nested = order_of(0x222222);
            let chrome = order_of(0x333333);
            assert!(direct < chrome);
            assert!(nested < chrome);
        });
    }

    struct CachedPluginChild {
        tick: usize,
    }

    impl Render for CachedPluginChild {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let color = if self.tick % 2 == 0 {
                0x112233
            } else {
                0x223344
            };
            div().size(px(80.)).child(
                deferred(
                    crate::anchored()
                        .position(point(px(10.), px(10.)))
                        .child(div().size(px(60.)).bg(crate::rgb(color))),
                )
                .with_priority(999),
            )
        }
    }

    struct CachedExemptChild;

    impl Render for CachedExemptChild {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size(px(80.)).child(CapElement {
                cap: None,
                child: deferred(
                    crate::anchored()
                        .position(point(px(10.), px(10.)))
                        .child(div().size(px(60.)).bg(crate::rgb(0x445566))),
                )
                .with_priority(3)
                .into_any_element(),
            })
        }
    }

    struct CachedCappedHost {
        plugin: Entity<CachedPluginChild>,
        exempt: Entity<CachedExemptChild>,
        tick: usize,
    }

    impl Render for CachedCappedHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let _ = self.tick;
            div()
                .size_full()
                .child(CapElement {
                    cap: Some(0),
                    child: div()
                        .size_full()
                        .child(
                            self.plugin
                                .clone()
                                .cached(StyleRefinement::default().size(px(80.))),
                        )
                        .child(
                            self.exempt
                                .clone()
                                .cached(StyleRefinement::default().size(px(80.))),
                        )
                        .into_any_element(),
                })
                .child(
                    deferred(
                        crate::anchored()
                            .position(point(px(10.), px(10.)))
                            .child(div().size(px(60.)).bg(crate::rgb(0x778899))),
                    )
                    .with_priority(2),
                )
        }
    }

    #[gpui::test]
    fn retained_splice_and_cached_reuse_preserve_priority_cap_and_exemption(
        cx: &mut TestAppContext,
    ) {
        let plugin = cx.new(|_| CachedPluginChild { tick: 0 });
        let exempt = cx.new(|_| CachedExemptChild);
        let (host, cx) = cx.add_window_view({
            let plugin = plugin.clone();
            let exempt = exempt.clone();
            |_, _| CachedCappedHost {
                plugin,
                exempt,
                tick: 0,
            }
        });
        cx.run_until_parked();

        let assert_order = |cx: &mut crate::VisualTestContext, plugin_hex: u32| {
            cx.update(|window, _| {
                let scene = window.rendered_scene();
                let order_of = |hex: u32| {
                    let target = crate::Hsla::from(crate::rgb(hex));
                    scene
                        .quads
                        .iter()
                        .find(|q| q.background.solid == target)
                        .map(|q| q.order)
                        .expect("quad painted")
                };
                let plugin_order = order_of(plugin_hex);
                let mid_chrome = order_of(0x778899);
                let exempt_order = order_of(0x445566);
                assert!(plugin_order < mid_chrome);
                assert!(mid_chrome < exempt_order);
            });
        };

        assert_order(cx, 0x112233);

        plugin.update(cx, |child, cx| {
            child.tick += 1;
            cx.notify();
        });
        cx.run_until_parked();
        assert_order(cx, 0x223344);

        host.update(cx, |host, cx| {
            host.tick += 1;
            cx.notify();
        });
        cx.run_until_parked();
        assert_order(cx, 0x223344);
    }

    struct NestedCappedOverlayHost {
        host_clicks: Rc<Cell<usize>>,
        plugin_clicks: Rc<Cell<usize>>,
    }

    impl Render for NestedCappedOverlayHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let host_clicks = self.host_clicks.clone();
            let plugin_clicks = self.plugin_clicks.clone();
            let mut fillers = Vec::new();
            for index in 0..20 {
                fillers.push(
                    div()
                        .absolute()
                        .left(px(200. + (index as f32) * 4.))
                        .top(px(200.))
                        .size(px(4.))
                        .occlude(),
                );
            }
            div().size_full().children(fillers).child(
                deferred(
                    crate::anchored().position(point(px(10.), px(10.))).child(
                        div()
                            .size(px(80.))
                            .bg(crate::rgb(0x11aa22))
                            .occlude()
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                host_clicks.set(host_clicks.get() + 1);
                                cx.stop_propagation();
                            })
                            .child(CapElement {
                                cap: Some(0),
                                child: deferred(
                                    crate::anchored().position(point(px(10.), px(10.))).child(
                                        div()
                                            .size(px(80.))
                                            .bg(crate::rgb(0xaa1122))
                                            .occlude()
                                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                                plugin_clicks.set(plugin_clicks.get() + 1);
                                                cx.stop_propagation();
                                            }),
                                    ),
                                )
                                .with_priority(999)
                                .into_any_element(),
                            }),
                    ),
                )
                .with_priority(3),
            )
        }
    }

    #[gpui::test]
    fn lower_priority_deferred_child_inside_higher_priority_overlay_stays_below_in_paint_and_hit_order(
        cx: &mut TestAppContext,
    ) {
        let host_clicks = Rc::new(Cell::new(0));
        let plugin_clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let host_clicks = host_clicks.clone();
            let plugin_clicks = plugin_clicks.clone();
            |_, _| NestedCappedOverlayHost {
                host_clicks,
                plugin_clicks,
            }
        });
        cx.run_until_parked();

        cx.simulate_click(point(px(40.), px(40.)), Modifiers::none());
        cx.simulate_click(point(px(45.), px(45.)), Modifiers::none());
        assert_eq!(host_clicks.get(), 2);
        assert_eq!(plugin_clicks.get(), 0);

        cx.update(|window, _| {
            let scene = window.rendered_scene();
            let order_of = |hex: u32| {
                let target = crate::Hsla::from(crate::rgb(hex));
                scene
                    .quads
                    .iter()
                    .find(|q| q.background.solid == target)
                    .map(|q| q.order)
                    .expect("quad painted")
            };
            assert!(order_of(0xaa1122) < order_of(0x11aa22));
        });
    }
}
