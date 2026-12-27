use std::sync::Arc;

use ardia_state::omnibox::suggest::Suggestion;
use ardia_state::omnibox::url::display_url;
use ardia_state::windows::CommandBarPlacementState;
use ardia_state::{Action, BrowserState, WindowId};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, ClipboardItem, Context, Entity, FontWeight,
    IntoElement, MouseButton, ParentElement, Render, Styled, Subscription, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowKind, WindowOptions, div,
    prelude::*,
};

use crate::host::UiHost;
use crate::look::{Look, ui_font};
use crate::omnibox::labels::{clip_row_text, suggestion_labels};
use crate::omnibox::provider_queries::{
    discover_providers, query_engine, query_providers, window_profile, window_search_engine,
};
use crate::omnibox::{
    CommandPanel, Disposition, IndexReady, Outcome, PanelKey, PanelRequest, SUGGESTION_LIMIT,
    Variant,
};

use crate::primitives::icons::Icon;
use crate::primitives::suggestion;
use crate::primitives::text_input::{AcceptCompletion, Backspace, InputEvent, TextInput};
use crate::scale::px;
use crate::window::opening_display::OpeningDisplay;

pub(crate) mod own_shortcut;

pub const WINDOW_ID: &str = "little-ardia-search";
pub const WINDOW_TITLE: &str = "Search with Little Ardia";
pub const BAR_WIDTH: f32 = 640.0;
pub const FIELD_HEIGHT: f32 = 52.0;
pub use suggestion::ROW_HEIGHT;
pub const LIST_PADDING: f32 = ardia_theme::tokens::space::S;
pub const SHADOW_ROOM: f32 = 28.0;
pub const FROM_TOP: f32 = 0.22;

pub fn window_size(scale: f32) -> [f32; 2] {
    let height = |device| {
        let snap = |points: f32| crate::scale::snap_to_device(points * scale, device);
        let border = snap(crate::primitives::tokens::HAIRLINE).max(1.0 / device);
        let rows = snap(suggestion::ROW_PITCH) * SUGGESTION_LIMIT as f32;
        snap(FIELD_HEIGHT) + rows + 1.0 + 2.0 * (snap(LIST_PADDING) + snap(SHADOW_ROOM) + border)
    };
    [
        (BAR_WIDTH + SHADOW_ROOM * 2.0) * scale,
        height(1.).max(height(2.)).max(height(3.)).ceil(),
    ]
}

pub fn panel_width(window: f32) -> f32 {
    let room = window - SHADOW_ROOM * 2.0;
    if room + 1.0 > BAR_WIDTH {
        BAR_WIDTH
    } else {
        room.max(0.0)
    }
}

pub fn placed_origin(display: [f32; 4], size: [f32; 2]) -> [f32; 2] {
    let [left, top, width, height] = display;
    [
        left + ((width - size[0]) / 2.0).max(0.0),
        top + (height * FROM_TOP - SHADOW_ROOM)
            .min(height - size[1])
            .max(0.0),
    ]
}

pub fn row_labels(s: &Suggestion) -> (String, Option<String>) {
    match s {
        Suggestion::Page {
            url,
            title,
            tab_id: Some(_),
            ..
        } => {
            let shown = if title.trim().is_empty() {
                display_url(url)
            } else {
                title.clone()
            };
            (
                clip_row_text(&shown),
                Some(clip_row_text(&display_url(url))),
            )
        }
        other => suggestion_labels(other),
    }
}

pub fn opened_url(outcome: &Outcome) -> Option<&str> {
    match outcome {
        Outcome::Go { url, .. } | Outcome::Switch { url, .. } if !url.trim().is_empty() => {
            Some(url.as_str())
        }
        _ => None,
    }
}

fn options(background: bool, cx: &mut App) -> WindowOptions {
    let [width, height] = window_size(crate::scale::current());
    let display = OpeningDisplay::choose(false, cx);
    let primary = cx.primary_display();
    let frame = display
        .map(|display| display.bounds)
        .or_else(|| Some(primary.as_ref()?.bounds()))
        .map(|bounds| {
            [
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            ]
        })
        .unwrap_or([0.0, 0.0, 1512.0, 949.0]);
    let size = [width.min(frame[2]), height.min(frame[3])];
    let [x, y] = placed_origin(frame, size);
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(gpui::Bounds {
            origin: gpui::point(gpui::px(x), gpui::px(y)),
            size: gpui::size(gpui::px(size[0]), gpui::px(size[1])),
        })),
        titlebar: Some(TitlebarOptions {
            title: Some(WINDOW_TITLE.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(WindowDecorations::Client),
        focus: !background,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: primary.map(|display| display.id()),
        app_id: Some(crate::window::WindowClass::Little.app_id()),
        ..WindowOptions::default()
    };
    if let Some(display) = display {
        display.place(&mut options);
    }
    options
}

pub fn open(
    host: Arc<dyn UiHost>,
    background: bool,
    cx: &mut App,
) -> anyhow::Result<AnyWindowHandle> {
    let state = host.store().snapshot();
    crate::scale::sync(&state, cx);
    let regular = !state.last_active_profile().is_incognito();
    let options = options(background, cx);
    let handle = cx.open_window(options, move |window, cx| {
        if regular {
            crate::profiled::watch_window(ardia_profile::FrameSlot::Little, window, cx);
        }
        crate::window_health::watch_frames(window);
        crate::press_telemetry::dead_click::watch(
            window,
            Some(host.store()),
            crate::press_telemetry::dead_click::Surface::LittleSearch,
        );
        crate::platform::set_native_titlebar_visibility(window, false);
        cx.new(|cx| LittleSearchView::new(host, window, cx))
    })?;
    Ok(handle.into())
}

pub fn is_bar(handle: AnyWindowHandle) -> bool {
    handle.downcast::<LittleSearchView>().is_some()
}

pub fn dismiss(handle: AnyWindowHandle, cx: &mut App) -> bool {
    handle
        .update(cx, |view, window, cx| {
            let Ok(search) = view.downcast::<LittleSearchView>() else {
                return false;
            };
            search.update(cx, |search, cx| {
                let shown = !search.dismissed;
                search.dismiss(window, cx);
                shown
            })
        })
        .unwrap_or(false)
}

pub struct LittleSearchView {
    host: Arc<dyn UiHost>,
    state: Arc<BrowserState>,
    look: Look,
    panel: CommandPanel,
    window_id: WindowId,
    was_active: bool,
    dismissed: bool,
    _subscriptions: Vec<Subscription>,
}

impl LittleSearchView {
    pub fn new(host: Arc<dyn UiHost>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = host.store().snapshot();
        crate::scale::sync(&state, cx);
        let window_id = WindowId::new(WINDOW_ID);
        let look = Look::new(&state, window_id.as_str(), window.appearance());
        let panel = CommandPanel::new(cx);
        let subscriptions = vec![
            cx.subscribe_in(&panel.input, window, Self::on_input),
            cx.subscribe_in(&panel.input, window, Self::on_index_ready),
            cx.observe_window_activation(window, Self::on_activation),
            cx.observe_window_appearance(window, |this, window, cx| this.restyle(window, cx)),
        ];
        let mut view = LittleSearchView {
            host,
            state,
            look,
            panel,
            window_id,
            was_active: false,
            dismissed: false,
            _subscriptions: subscriptions,
        };
        view.start(window, cx);
        view
    }

    pub fn panel(&self) -> &CommandPanel {
        &self.panel
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = Arc::clone(&self.state);
        let style = crate::omnibox::view::field_style(&self.look, Variant::Floating);
        self.panel.warm_index(&state, &self.window_id, cx);
        self.panel.prepare_variant(
            &state,
            Variant::Floating,
            PanelRequest {
                text: "",
                new_tab: None,
                placement: CommandBarPlacementState::Centred,
                style,
            },
            window,
            cx,
        );
        cx.notify();
    }

    fn restyle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = self.host.store().snapshot();
        if self
            .look
            .refresh(&self.state, self.window_id.as_str(), window.appearance())
        {
            let style = crate::omnibox::view::field_style(&self.look, Variant::Floating);
            self.panel
                .input
                .update(cx, |input, cx| input.set_style(style, cx));
        }
        cx.notify();
    }

    fn on_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.host.window_activation_changed();
        if window.is_window_active() {
            self.was_active = true;
        } else if self.was_active {
            ardia_telemetry::counts::count("little_ardia_search_bar_left");
            self.dismiss(window, cx);
        }
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dismissed {
            return;
        }
        self.dismissed = true;
        self.panel.close();
        window.remove_window();
        cx.notify();
    }

    fn on_index_ready(
        &mut self,
        _: &Entity<TextInput>,
        _: &IndexReady,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keyword = self.panel.waiting_for_keyword();
        let state = Arc::clone(&self.state);
        let Some(keys) = self.panel.resume_index(&state, &self.window_id, cx) else {
            return;
        };
        if keyword {
            self.request_providers(window, cx);
        }
        for key in keys {
            self.handle_key(key, window, cx);
        }
        cx.notify();
    }

    fn on_input(
        &mut self,
        _: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dismissed {
            return;
        }
        match event {
            InputEvent::Changed { edit } => {
                self.state = self.host.store().snapshot();
                let state = Arc::clone(&self.state);
                self.panel.providers =
                    discover_providers(self.host.as_ref(), &state, &self.window_id);
                self.panel.refresh(
                    &state,
                    &self.window_id,
                    *edit,
                    ardia_state::store::now_ms(),
                    cx,
                );
                self.request_remote(window, cx);
                self.request_providers(window, cx);
                cx.notify();
            }
            InputEvent::Submit(kind) => {
                let engine = window_search_engine(&self.state, &self.window_id);
                let outcome = self.panel.submit_in_place(*kind, &engine, cx);
                self.run_outcome(outcome, window, cx);
            }
            InputEvent::Cancel => {
                ardia_telemetry::counts::count("little_ardia_search_bar_escapes");
                self.dismiss(window, cx);
            }
            InputEvent::Up => self.handle_key(PanelKey::Previous, window, cx),
            InputEvent::Down => self.handle_key(PanelKey::Next, window, cx),
            InputEvent::Tab => self.handle_key(PanelKey::Tab, window, cx),
        }
    }

    fn handle_key(&mut self, key: PanelKey, window: &mut Window, cx: &mut Context<Self>) {
        if self.dismissed || self.panel.queue_key(key) {
            return;
        }
        let state = Arc::clone(&self.state);
        let engine = window_search_engine(&state, &self.window_id);
        let now = ardia_state::store::now_ms();
        let last = self.panel.result.items.len().saturating_sub(1);
        let outcome = match key {
            PanelKey::PageUp => {
                self.panel.page_to(0, cx);
                Outcome::Stay
            }
            PanelKey::PageDown => {
                self.panel.page_to(last, cx);
                Outcome::Stay
            }
            PanelKey::Previous => {
                self.panel.move_by(-1, cx);
                Outcome::Stay
            }
            PanelKey::Next => {
                self.panel.move_by(1, cx);
                Outcome::Stay
            }
            PanelKey::Tab => {
                let before = (self.panel.scope.clone(), self.panel.typed().to_owned());
                self.panel.tab_key(&state, &self.window_id, false, now, cx);
                if (self.panel.scope.clone(), self.panel.typed().to_owned()) != before {
                    self.request_providers(window, cx);
                }
                Outcome::Stay
            }
            PanelKey::LeaveScope => {
                self.panel
                    .backspace_out_of_scope(&state, &self.window_id, now, cx);
                Outcome::Stay
            }
            PanelKey::RemoveSelected => self.panel.remove_selected(),
            PanelKey::Enter {
                meta,
                alt,
                shift,
                ctrl,
            } => self.panel.enter(meta, alt, shift, ctrl, &engine, cx),
        };
        self.run_outcome(outcome, window, cx);
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.dismissed {
            return;
        }
        let engine = window_search_engine(&self.state, &self.window_id);
        let outcome = self
            .panel
            .choose(Some(index), Disposition::Current, &engine, cx);
        self.run_outcome(outcome, window, cx);
    }

    fn run_outcome(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(url) = opened_url(&outcome) {
            ardia_telemetry::counts::count("little_ardia_search_bar_submits");
            self.host.open_in_little_ardia(url.to_owned());
            self.dismiss(window, cx);
            return;
        }
        match outcome {
            Outcome::Close => self.dismiss(window, cx),
            Outcome::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            Outcome::Remove(url) => {
                let profile = window_profile(&self.state, &self.window_id);
                self.host.dispatch(Action::RemoveHistory { profile, url });
                self.state = self.host.store().snapshot();
                let state = Arc::clone(&self.state);
                self.panel
                    .after_removal(&state, &self.window_id, ardia_state::store::now_ms(), cx);
            }
            Outcome::Command(id) => {
                self.dismiss(window, cx);
                self.host.run_app_command(self.window_id.clone(), &id);
            }
            Outcome::Stay
            | Outcome::Go { .. }
            | Outcome::Switch { .. }
            | Outcome::Bookmarklet(_)
            | Outcome::Extension { .. } => {}
        }
        cx.notify();
    }

    fn request_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = Arc::clone(&self.state);
        query_engine(
            &self.host,
            &state,
            &self.window_id,
            &mut self.panel,
            window,
            cx,
            |this: &mut Self, ask, body, cx| {
                if this.dismissed {
                    return;
                }
                let state = Arc::clone(&this.state);
                this.panel.take_remote(
                    ask,
                    body,
                    &state,
                    &this.window_id,
                    ardia_state::store::now_ms(),
                    cx,
                );
                cx.notify();
            },
        );
    }

    fn request_providers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        let profile = window_profile(&self.state, &self.window_id);
        query_providers(
            &host,
            profile,
            &mut self.panel,
            window,
            cx,
            |this: &mut Self, answer, window, cx| {
                if this.dismissed {
                    return;
                }
                let state = Arc::clone(&this.state);
                let chosen = this.panel.take_provider_rows(
                    answer,
                    &state,
                    &this.window_id,
                    ardia_state::store::now_ms(),
                    cx,
                );
                if let Some(outcome) = chosen {
                    this.run_outcome(outcome, window, cx);
                }
                cx.notify();
            },
        );
    }

    fn row(
        &self,
        index: usize,
        s: &Suggestion,
        selected: bool,
        profile: &ardia_state::ProfileId,
        panel: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.look.p;
        let (title, subtitle) = row_labels(s);
        let spoken = suggestion::spoken(&title, subtitle.as_deref());
        suggestion::option(
            ("little-search-row", index),
            crate::i18n::shared(spoken.into()),
            selected,
            &self.look,
        )
        .debug_selector(move || format!("little-search-row-{index}"))
        .mx(px(LIST_PADDING))
        .on_click(cx.listener(move |this, _, window, cx| this.pick(index, window, cx)))
        .child(suggestion::leading(
            self.host.as_ref(),
            &self.window_id,
            profile,
            &p,
            s,
            p.text_secondary,
        ))
        .child(
            suggestion::title(&p, title, subtitle, Some(panel * 0.6))
                .debug_selector(move || format!("little-search-title-{index}")),
        )
        .child(div().flex_1())
        .children(crate::omnibox::labels::row_hint(s).map(|hint| suggestion::hint(&p, hint, false)))
        .into_any_element()
    }
}

impl Render for LittleSearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.look.p;
        let panel = panel_width(crate::scale::points(window.viewport_size().width));
        let selected = self.panel.selected_index();
        let profile = window_profile(&self.state, &self.window_id);
        let rows: Vec<AnyElement> = self
            .panel
            .result
            .items
            .iter()
            .take(SUGGESTION_LIMIT)
            .enumerate()
            .map(|(index, s)| self.row(index, s, index == selected, &profile, panel, cx))
            .collect();
        let list = (!rows.is_empty()).then(|| {
            div()
                .id("little-search-list")
                .flex()
                .flex_col()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.panel.scroll)
                .py(px(LIST_PADDING))
                .border_t_1()
                .border_color(p.divider)
                .children(rows.into_iter().map(suggestion::row_slot))
        });
        div()
            .id("little-search")
            .debug_selector(|| "little-search".into())
            .map(|root| own_shortcut::listen(root, cx))
            .capture_action(cx.listener(|this, _: &AcceptCompletion, window, cx| {
                cx.stop_propagation();
                this.handle_key(PanelKey::Tab, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &Backspace, window, cx| {
                if this.panel.scope.is_some() && this.panel.typed().is_empty() {
                    cx.stop_propagation();
                    this.handle_key(PanelKey::LeaveScope, window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event, window, cx| {
                if let Some(key) =
                    crate::omnibox::view::panel_key(event, crate::platform::current(cx))
                {
                    cx.stop_propagation();
                    this.handle_key(key, window, cx);
                }
            }))
            .size_full()
            .p(px(SHADOW_ROOM))
            .font_family(ui_font())
            .text_color(p.text)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
            )
            .child(
                p.command_panel("little-search-card", ardia_theme::tokens::radius::panel())
                    .w(px(panel))
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_none()
                            .h(px(FIELD_HEIGHT))
                            .mx(px(LIST_PADDING))
                            .px(px(suggestion::ROW_PAD_X))
                            .flex()
                            .items_center()
                            .gap(px(suggestion::ROW_GAP))
                            .child(suggestion::glyph_box(Icon::Search, 16.0, p.text_secondary))
                            .child(
                                div()
                                    .debug_selector(|| "little-search-input".into())
                                    .flex_1()
                                    .min_w_0()
                                    .font_weight(FontWeight::NORMAL)
                                    .child(self.panel.input.clone()),
                            ),
                    )
                    .children(list),
            )
    }
}
