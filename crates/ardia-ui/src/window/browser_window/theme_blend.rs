use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StyleRefinement, Styled as _, Window, div,
};

use super::BrowserWindowView;
use crate::sidebar::{hover_card, motion_clock, pager};
use crate::window::backdrop::BackdropDriver;
use crate::window::backdrop_fallback::{self, PanelFallback};
use crate::window::layout::ChromeLayout;

pub(super) struct PaintedBackdrop {
    window_id: String,
    #[cfg(test)]
    renders: u64,
}

impl Render for PaintedBackdrop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        div().size_full().children(
            hover_card::painted_backdrop(&self.window_id)
                .map(|PanelFallback { image, grain }| backdrop_fallback::element(image, grain)),
        )
    }
}

pub(super) struct ThemeBlend {
    view: Entity<PaintedBackdrop>,
    scheduled: bool,
    covers_page: bool,
}

impl ThemeBlend {
    pub(super) fn new(window_id: &str, cx: &mut App) -> Self {
        ThemeBlend {
            view: cx.new(|_| PaintedBackdrop {
                window_id: window_id.to_owned(),
                #[cfg(test)]
                renders: 0,
            }),
            scheduled: false,
            covers_page: false,
        }
    }

    fn paint(driver: &mut BackdropDriver, window_id: &str, window: &mut Window) -> bool {
        let painted = driver.painted_fallback(window);
        let shown = painted.is_some();
        hover_card::note_painted_backdrop(window_id, painted);
        shown
    }

    pub(super) fn place(
        &self,
        driver: &mut BackdropDriver,
        window_id: &str,
        window: &mut Window,
    ) -> Option<AnyElement> {
        Self::paint(driver, window_id, window).then(|| {
            window.invalidate_view_cache(self.view.entity_id());
            self.view
                .clone()
                .cached(StyleRefinement::default().absolute().inset_0().size_full())
                .into_any_element()
        })
    }
}

impl BrowserWindowView {
    pub(super) fn follow_theme_blend(
        &mut self,
        layout: &ChromeLayout,
        strip_cover: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme_blend.covers_page = layout.peek.is_some() || strip_cover > layout.card.y;
        if pager::settling(self.window_id.as_str()) {
            window.continue_interactive_motion();
            self.schedule_theme_blend(window, cx);
        }
    }

    fn window_paints_theme_blend(&self, window: &Window) -> bool {
        let key = self.window_id.as_str();
        !window.composites_visual_effects()
            && (self.theme_blend.covers_page
                || crate::sidebar::tab_switcher::is_open(key)
                || hover_card::has_overlay(key))
    }

    fn schedule_theme_blend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.theme_blend.scheduled, true) {
            return;
        }
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |view, cx| view.step_theme_blend(window, cx));
        });
    }

    fn step_theme_blend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_blend.scheduled = false;
        if self.state.window(self.window_id.as_str()).is_none() {
            return;
        }
        let now = motion_clock::now();
        self.pager_tint(window, cx, now);
        if !pager::settling(self.window_id.as_str()) || self.window_paints_theme_blend(window) {
            cx.notify();
            return;
        }
        crate::theme_editor::LiveTheme::apply(
            &mut self.backdrop,
            self.shown_profile.as_str(),
            window,
            cx,
            now,
        );
        if ThemeBlend::paint(&mut self.backdrop, self.window_id.as_str(), window) {
            App::notify(cx, self.theme_blend.view.entity_id());
        }
        window.continue_interactive_motion();
        self.schedule_theme_blend(window, cx);
    }

    #[cfg(test)]
    pub(crate) fn painted_backdrop_renders(&self, cx: &App) -> u64 {
        self.theme_blend.view.read(cx).renders
    }
}
