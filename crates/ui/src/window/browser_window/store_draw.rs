use std::sync::Arc;
use std::time::Instant;

use gpui::{AppContext as _, Context, Entity, Window};
use state::windows::CommandBarPlacementState;
use state::{BrowserState, ProfileId, TabId, Topics};

use super::BrowserWindowView;
use crate::report::sheet::ReportSheetView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StoreDraw {
    Full,
    Quiet,
    CommandOverlay,
    AlreadyDrawn,
}

impl StoreDraw {
    pub(super) fn quiet(quiet: bool) -> Self {
        if quiet { Self::Quiet } else { Self::Full }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StoreDiff {
    Library,
    TabDetails,
    ActiveTab,
    Other,
}

impl StoreDiff {
    pub(super) fn of(library_only: bool, tab_details_only: bool, active_tab_only: bool) -> Self {
        match (library_only, tab_details_only, active_tab_only) {
            (true, _, _) => Self::Library,
            (_, true, _) => Self::TabDetails,
            (_, _, true) => Self::ActiveTab,
            _ => Self::Other,
        }
    }
}

impl BrowserWindowView {
    pub(super) fn command_draw(
        &mut self,
        keep_sidebar: bool,
        revision: u64,
        next: &Arc<BrowserState>,
        cx: &mut Context<Self>,
    ) -> StoreDraw {
        use crate::omnibox::frame::Variant;
        let id = self.window_id.as_str();
        let leaves_sidebar = match self.panel.variant {
            Variant::Floating => true,
            Variant::Panel => {
                self.state.effective_layout(id) == state::model::EffectiveLayout::Sidebar
            }
            Variant::Hero | Variant::Dropdown => false,
        };
        let request = self.last_bar.as_ref();
        if !keep_sidebar
            || !leaves_sidebar
            || revision != self.applied_revision + 1
            || next.window(id).is_none_or(|w| {
                !w.chrome.command_bar.open || Some(&w.chrome.command_bar) != request
            })
        {
            cx.notify();
            return StoreDraw::Full;
        }
        if self.panel.variant != Variant::Floating
            || request.is_none_or(|bar| {
                bar.new_tab.is_some() || bar.placement != CommandBarPlacementState::Centred
            })
            || self.ui.rename.is_some()
            || self.menu_or_prompt_holds_keys(cx)
            || self.overlay_state.occludes_page
            || self.report_sheet.is_some()
            || self.switch_hold.is_some()
            || self.state.shown_peek(id).is_some()
            || self.state.active_tab(id).is_none()
            || !self.only_command_changed(next)
        {
            return StoreDraw::Quiet;
        }
        self.card_pane.keep_for_command(&self.state, next);
        self.strip_pane.keep_for_command(&self.state, next);
        StoreDraw::CommandOverlay
    }

    fn only_command_changed(&self, next: &BrowserState) -> bool {
        let before = &self.state;
        let id = self.window_id.as_str();
        let (Some(old), Some(new)) = (before.window(id), next.window(id)) else {
            return false;
        };
        if old.chrome.command_bar.open
            || before.windows.len() != next.windows.len()
            || !before.windows.iter().all(|(key, window)| {
                key == &self.window_id
                    || next
                        .windows
                        .get(key)
                        .is_some_and(|other| Arc::ptr_eq(window, other))
            })
        {
            return false;
        }
        new.eq_ignoring_command_bar(old)
            && before.same_apart_from_library_and_windows(next)
            && Arc::ptr_eq(&before.history, &next.history)
            && Arc::ptr_eq(&before.downloads, &next.downloads)
            && Arc::ptr_eq(&before.typed_redirects, &next.typed_redirects)
            && Arc::ptr_eq(&before.air_traffic, &next.air_traffic)
    }

    pub(super) fn lists_a_page_that_started_or_stopped(
        &self,
        next: &BrowserState,
        tabs: &[TabId],
    ) -> bool {
        let runs = |state: &BrowserState, tab: &TabId| {
            state.tab(tab.as_str()).is_some_and(|t| t.page.has_page())
        };
        let changed: Vec<&str> = tabs
            .iter()
            .filter(|tab| runs(&self.state, tab) != runs(next, tab))
            .filter_map(|tab| next.tab(tab.as_str()))
            .map(|t| t.pin_key())
            .collect();
        !changed.is_empty()
            && next.window(self.window_id.as_str()).is_some_and(|w| {
                w.tab_ids
                    .iter()
                    .filter_map(|id| next.tab(id.as_str()))
                    .any(|t| changed.contains(&t.pin_key()))
            })
    }

    pub(super) fn first_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = Arc::clone(&self.state);
        let revision = self.applied_revision;
        self.apply_store(
            state,
            revision,
            Topics::ALL,
            StoreDraw::AlreadyDrawn,
            window,
            cx,
        );
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            window.defer(cx, move |window, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.prepare_sidebar_peek(window, cx);
                    view.warm_active_index(false, cx);
                });
            });
        });
    }

    pub(in crate::window) fn follow_profile(
        &self,
        profile: &ProfileId,
        now: Instant,
        animate: bool,
    ) -> bool {
        let order = &self.state.profile_order;
        let Some(to) = order.iter().position(|p| p == profile) else {
            return false;
        };
        let slide = animate
            && order.contains(&self.shown_profile)
            && self
                .layout
                .is_some_and(|layout| layout.sidebar.is_some() || layout.peek.is_some());
        crate::sidebar::pager::with_pager(self.window_id.as_str(), |pager| {
            pager.follow(profile, to, now, slide)
        });
        slide
    }

    fn prepare_sidebar_peek(&self, window: &Window, cx: &gpui::App) {
        use crate::icon_picker::symbols::SymbolWeight::{Regular, Semibold};
        use crate::primitives::icons::Icon;
        use crate::primitives::symbol_glyphs::{
            MaskSeed, drawn_symbol_name, has_symbol_renderer, prerender_masks,
        };
        use crate::sidebar::{header, row_look};
        use theme::tokens::{icon_button, icon_size};

        let id = self.window_id.as_str();
        if !self.has_sidebar() || !self.state.auto_hides_tabs(id) {
            return;
        }
        if self.look.glass
            && let Some(layout) = &self.layout
            && layout.sidebar_field
        {
            use crate::scale::px;
            let width = crate::sidebar::field_load_width(layout.sidebar_width);
            window.prepare_liquid_glass(
                gpui::size(px(width), px(crate::window::layout::SIDEBAR_FIELD_ROW)),
                px(row_look::chrome_radius()),
            );
        }
        if !has_symbol_renderer() {
            return;
        }
        let toggle = match self.state.sidebar_side(id) {
            state::model::SidebarSide::Left => Icon::SidebarLeft,
            state::model::SidebarSide::Right => Icon::SidebarRight,
        };
        let quiet = self.state.minimalism_in(id);
        let plus = self
            .look
            .points(if quiet { icon_size::S } else { icon_size::XL });
        let globe = (row_look::icon_size_for(&self.look, quiet) - 2.0).max(1.0);
        let icons = [
            (toggle, icon_button::TOOLBAR.glyph, Regular),
            (Icon::ChevronLeft, header::TOOLS_GLYPH, Semibold),
            (Icon::ChevronRight, header::TOOLS_GLYPH, Semibold),
            (Icon::Reload, header::TOOLS_GLYPH, Semibold),
            (Icon::Plus, plus, Regular),
            (Icon::ChevronDown, icon_button::S.glyph, Regular),
            (Icon::Globe, globe, Regular),
            (Icon::XMark, row_look::CLOSE_GLYPH, Regular),
            (Icon::ArrowDown, icon_size::XS, Regular),
            (Icon::Wand, icon_size::L, Regular),
            (Icon::XMark, icon_size::M, Semibold),
        ];
        let scale = window.scale_factor();
        let interface = crate::scale::current();
        cx.background_executor()
            .spawn_with_priority(gpui::Priority::Low, async move {
                let seeds = icons.map(|(icon, size, weight)| MaskSeed {
                    name: drawn_symbol_name(icon.symbol_name()),
                    point_size: size * interface,
                    weight,
                    scale,
                    fit: 1.0,
                });
                prerender_masks(&seeds);
            })
            .detach();
    }

    pub(super) fn redraw_after_store(
        &mut self,
        draw: StoreDraw,
        diff: StoreDiff,
        redraw_card: bool,
        cx: &mut Context<Self>,
    ) {
        match (draw, diff) {
            (StoreDraw::AlreadyDrawn, _) => {}
            (StoreDraw::CommandOverlay, _) => self.root_draw.update(cx, |_, cx| cx.notify()),
            (StoreDraw::Quiet, _) => {
                if redraw_card {
                    self.card_pane.invalidate(cx);
                }
            }
            (StoreDraw::Full, StoreDiff::Library) => {
                telemetry::counts::count("window_library_updates_kept_parts");
                self.sidebar_state = None;
                self.sidebar_pane.redraw_keeping_parts(cx);
                self.strip_pane.redraw_keeping_parts(cx);
                self.card_pane.redraw_keeping_parts(cx);
            }
            (StoreDraw::Full, StoreDiff::TabDetails) => {
                telemetry::counts::count("window_tab_updates_kept_rows");
                self.sidebar_state = None;
                self.sidebar_pane.redraw_keeping_parts(cx);
                self.strip_pane.redraw_keeping_parts(cx);
                if redraw_card {
                    self.card_pane.invalidate(cx);
                }
            }
            (StoreDraw::Full, StoreDiff::ActiveTab) => {
                telemetry::counts::count("window_tab_switches_kept_rows");
                self.sidebar_state = None;
                self.card_pane.invalidate(cx);
                cx.notify();
            }
            (StoreDraw::Full, StoreDiff::Other) => {
                self.sidebar_state = None;
                cx.notify();
            }
        }
    }

    pub fn redraw_page(&mut self, cx: &mut Context<Self>) {
        self.sidebar_pane.redraw_keeping_parts(cx);
        self.strip_pane.redraw_keeping_parts(cx);
        self.card_pane.invalidate(cx);
        cx.notify();
    }

    pub(super) fn redraw_switch_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.redraw_this_turn();
        cx.notify();
    }

    pub(super) fn restyle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.host
            .note_system_dark(crate::look::system_dark(window.appearance()));
        let restyled = self
            .look
            .refresh(&self.state, self.window_id.as_str(), window.appearance());
        let kept_key_look = self.keeps_key_appearance;
        self.sync_key_appearance(window, cx);
        self.backdrop.retarget(self.backdrop_spec(window, cx));
        let decorations = window.window_decorations();
        let redecorated =
            std::mem::replace(&mut self.styled_decorations, decorations) != decorations;
        if !restyled && !redecorated && kept_key_look == self.keeps_key_appearance {
            telemetry::counts::count("window_restyles_skipped_unchanged");
            return;
        }
        self.sync_input_styles(cx);
        cx.notify();
    }

    pub(super) fn restyle_on_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if crate::platform::PlatformProfile::current()
            .capabilities
            .prepares_updates_early()
            && window.is_window_active()
            && self
                .host
                .pending_update()
                .is_some_and(|update| update.downloaded)
        {
            self.host
                .update_command(crate::host::UpdateCommand::PrepareInstall);
        }
        self.restyle(window, cx);
        cx.notify();
    }

    pub(super) fn report_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ReportSheetView>> {
        if self.report_sheet.is_none()
            && self
                .host
                .report()
                .is_some_and(|report| report.window.as_ref() == Some(&self.window_id))
        {
            let host = Arc::clone(&self.host);
            let window_id = self.window_id.clone();
            self.report_sheet =
                Some(cx.new(|cx| ReportSheetView::new(host, window_id, window, cx)));
        }
        self.report_sheet.clone()
    }
}
