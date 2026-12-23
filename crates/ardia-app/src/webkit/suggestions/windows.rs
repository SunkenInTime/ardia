use std::sync::{Mutex, Weak};

use ardia_engine::Rect;
use ardia_state::{TabId, WindowId};
use ardia_ui::host_data::HostTopics;
use ardia_ui::popovers::web_page::{PageSuggestion, PageSuggestions};
use ardia_webkit::dropdown::{Row, next_selection};

use crate::coordinator::AppCoordinator;
use crate::webkit::services;

struct Shown {
    app: Weak<AppCoordinator>,
    tab: TabId,
    rows: Vec<Row>,
    field: (f64, f64, f64, f64),
    selected: Option<usize>,
    pick: fn(&AppCoordinator, &TabId, Row),
    sync: fn(&TabId),
    dismiss: fn(),
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

fn with_shown<R>(run: impl FnOnce(&mut Option<Shown>) -> R) -> R {
    run(&mut SHOWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()))
}

fn redraw(app: &Weak<AppCoordinator>) {
    if let Some(app) = app.upgrade() {
        app.signal.emit(HostTopics::PAGE);
    }
}

pub(crate) fn close() {
    if let Some(shown) = with_shown(Option::take) {
        redraw(&shown.app);
    }
}

pub(crate) fn frame_secure(tab: &TabId, key: &str) -> bool {
    services::frame_is_secure(tab, key)
        && services::page_url(tab).is_some_and(|url| url.starts_with("https:"))
}

pub(crate) fn state() -> (bool, bool) {
    with_shown(|shown| {
        shown
            .as_ref()
            .map_or((false, false), |shown| (true, shown.selected.is_some()))
    })
}

pub(crate) fn show(
    app: &AppCoordinator,
    tab: &TabId,
    rows: Vec<Row>,
    rect: (f64, f64, f64, f64),
    pick: fn(&AppCoordinator, &TabId, Row),
    sync: fn(&TabId),
    dismiss: fn(),
) -> Result<(), ()> {
    with_shown(|shown| {
        *shown = Some(Shown {
            app: app.weak(),
            tab: tab.clone(),
            rows,
            field: rect,
            selected: None,
            pick,
            sync,
            dismiss,
        });
    });
    app.signal.emit(HostTopics::PAGE);
    sync(tab);
    Ok(())
}

fn select(choose: impl FnOnce(&Shown) -> Option<usize>) {
    let changed = with_shown(|shown| {
        let shown = shown.as_mut()?;
        let next = choose(shown).filter(|at| shown.rows.get(*at).is_some_and(|row| row.enabled));
        if shown.selected == next {
            return None;
        }
        shown.selected = next;
        Some((shown.app.clone(), shown.sync, shown.tab.clone()))
    });
    if let Some((app, sync, tab)) = changed {
        redraw(&app);
        sync(&tab);
    }
}

pub(crate) fn key(key: &str, pick: impl FnOnce(Row), close: impl FnOnce()) {
    if !state().0 {
        return;
    }
    match key {
        "down" => select(|shown| next_selection(&shown.rows, shown.selected, 1)),
        "up" => select(|shown| next_selection(&shown.rows, shown.selected, -1)),
        "enter" => {
            let chosen = with_shown(|shown| {
                let shown = shown.as_ref()?;
                shown.rows.get(shown.selected?).cloned()
            });
            match chosen {
                Some(row) => pick(row),
                None => close(),
            }
        }
        _ => close(),
    }
}

impl AppCoordinator {
    pub(crate) fn shown_page_suggestions(&self, window: &WindowId) -> Option<PageSuggestions> {
        let (tab, rows, field, selected) = with_shown(|shown| {
            let shown = shown.as_ref()?;
            std::ptr::eq(shown.app.as_ptr(), self).then(|| {
                (
                    shown.tab.clone(),
                    shown.rows.clone(),
                    shown.field,
                    shown.selected,
                )
            })
        })?;
        let slot = self.webkit_page_slot(window, &tab)?;
        let zoom = self.store().snapshot().tab(tab.as_str())?.zoom;
        Some(PageSuggestions {
            tab,
            slot,
            field: Rect::new(
                field.0 * zoom,
                field.1 * zoom,
                field.2 * zoom,
                field.3 * zoom,
            ),
            rows: rows
                .into_iter()
                .map(|row| PageSuggestion {
                    title: row.title,
                    detail: row.detail,
                    symbol: row.symbol,
                    enabled: row.enabled,
                })
                .collect(),
            selected,
        })
    }

    pub(crate) fn hover_shown_suggestion(&self, index: usize) {
        select(|_| Some(index));
    }

    pub(crate) fn pick_shown_suggestion(&self, index: usize) {
        let chosen = with_shown(|shown| {
            let shown = shown.as_ref()?;
            let row = shown.rows.get(index)?.clone();
            Some((shown.pick, shown.tab.clone(), row))
        });
        let Some((pick, tab, row)) = chosen.filter(|(_, _, row)| row.enabled) else {
            return;
        };
        self.post(move |app| {
            pick(app, &tab, row);
            let _ = crate::webkit::page::focus(&tab);
        });
    }

    pub(crate) fn dismiss_page_suggestions(&self, tab: &TabId) {
        let gone = with_shown(|shown| {
            shown
                .as_ref()
                .is_some_and(|shown| shown.tab == *tab)
                .then(|| shown.take())
                .flatten()
        });
        if let Some(shown) = gone {
            (shown.sync)(&shown.tab);
            (shown.dismiss)();
            redraw(&shown.app);
        }
    }
}
