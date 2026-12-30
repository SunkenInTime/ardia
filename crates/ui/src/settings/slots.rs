use super::{Pane, SettingsWindowView, panes, px};
use crate::chrome_slots::{self, SlotId};
use gpui::{AnyElement, App, Context, Entity, Render, WeakEntity, Window, div, prelude::*};

fn pane_key(pane: Pane) -> Option<&'static str> {
    Some(match pane {
        Pane::General => "general",
        Pane::Profiles => "profiles",
        Pane::Tabs => "tabs",
        Pane::Appearance => "appearance",
        Pane::Automations => "automations",
        Pane::Shortcuts => "shortcuts",
        Pane::Advanced => "advanced",
        Pane::Plugins => return None,
    })
}

pub(super) struct PaneScroller {
    owner: WeakEntity<SettingsWindowView>,
    blocks: Entity<PaneBlocks>,
}

struct PaneBlocks {
    owner: WeakEntity<SettingsWindowView>,
}

impl PaneScroller {
    pub(super) fn new(cx: &mut Context<SettingsWindowView>) -> Entity<Self> {
        let owner = cx.weak_entity();
        let blocks = cx.new(|_| PaneBlocks {
            owner: owner.clone(),
        });
        cx.new(|_| PaneScroller { owner, blocks })
    }
}

impl Render for PaneScroller {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _icons = crate::primitives::favicon::readers::begin(cx);
        chrome_slots::sync_thread(cx);
        let owner = self.owner.upgrade();
        let owner = owner.as_ref().map(|owner| owner.read(cx));
        div()
            .id((
                "settings-pane",
                owner.map_or(0, |owner| owner.pane as usize),
            ))
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .children(owner.map(|owner| owner.pane_content(&self.blocks)))
    }
}

impl Render for PaneBlocks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _icons = crate::primitives::favicon::readers::begin(cx);
        chrome_slots::sync_thread(cx);
        let blocks = self
            .owner
            .upgrade()
            .map(|owner| owner.read(cx).pane_blocks());
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .children(blocks.into_iter().flatten())
            .child(div().flex_none().h(px(panes::PANE_BOTTOM)))
    }
}

impl SettingsWindowView {
    fn slot_key(&self) -> Option<&'static str> {
        pane_key(self.pane).filter(|_| self.sub.detail.is_none() && self.query.is_empty())
    }

    pub(super) fn rebuilt_pane(&self, cx: &mut App) -> Entity<PaneScroller> {
        self.pane_scroller
            .update(cx, |scroller, cx| scroller.blocks.update(cx, |_, _| ()));
        self.pane_scroller.clone()
    }

    fn pane_blocks(&self) -> impl Iterator<Item = AnyElement> + use<> {
        let key = self.slot_key();
        let section = key
            .filter(|_| chrome_slots::shown_for(SlotId::SettingsSection, "settings", key))
            .map(|key| {
                chrome_slots::compose(SlotId::SettingsSection, "settings", Some(key), || {
                    div().into_any_element()
                })
            });
        panes::content(self)
            .into_iter()
            .map(|block| block.element)
            .chain(section)
            .map(|element| {
                div()
                    .w_full()
                    .max_w(px(panes::COLUMN_MAX_WIDTH))
                    .px(px(panes::COLUMN_PAD_X))
                    .child(element)
                    .into_any_element()
            })
    }

    fn pane_content(&self, blocks: &Entity<PaneBlocks>) -> AnyElement {
        let key = self.slot_key();
        let stock = |top| {
            let content = div()
                .id("settings-content")
                .debug_selector(|| "settings-content".into())
                .pt(px(top))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(blocks.clone());
            crate::primitives::edge_fade::scroll_edges(
                content,
                &self.scroll,
                px(top),
                px(panes::PANE_BOTTOM),
                self.look.p.canvas(),
                self.look.high_contrast,
            )
            .into_any_element()
        };
        if key.is_none()
            || !matches!(
                self.pane,
                Pane::Tabs | Pane::Appearance | Pane::Shortcuts | Pane::Automations
            )
            || !chrome_slots::shown_for(SlotId::SettingsRoot, "settings", key)
        {
            return stock(super::TITLEBAR);
        }
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .pt(px(super::TITLEBAR))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(chrome_slots::compose(
                SlotId::SettingsRoot,
                "settings",
                key,
                || stock(0.),
            ))
            .into_any_element()
    }
}
