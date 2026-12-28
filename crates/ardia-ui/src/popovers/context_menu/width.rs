use super::{MENU_MARGIN, MENU_WIDTH, MenuColumns, MenuEntry, SUBMENU_OVERLAP};
use crate::primitives::controls::{MENU_ROW_CHECK_GAP, POPOVER_BORDER};
use crate::primitives::tokens::{space, type_size};
use ardia_theme::layout::panel;
use ardia_theme::tokens::system::TEXT_MEASUREMENT;
use gpui::{FontWeight, SharedString, TextRun, Window};

const MAX_WIDTH: f32 = 320.0;
const SHORTCUT_GAP: f32 = space::XXXL;
const TRAILING_ICON: f32 = panel::ICON_GAP + panel::ICON_SIZE;
const ROUNDING: f32 = 4.0;
const SUBMENU_INSET: f32 = panel::ROW_INSET + SUBMENU_OVERLAP;

fn text_width(text: &SharedString, size: f32, weight: FontWeight, window: &Window) -> f32 {
    let text = SharedString::from(text.replace('\n', " "));
    let run = TextRun {
        len: text.len(),
        font: gpui::Font {
            weight,
            ..window.text_style().font()
        },
        color: crate::primitives::theme_bridge::hsla(TEXT_MEASUREMENT),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window.text_system().shape_line(
        text,
        crate::scale::px(size),
        std::slice::from_ref(&run),
        None,
    );
    crate::scale::points(shaped.width).ceil()
}

pub(super) fn title_width(title: &SharedString, verbatim: bool, window: &Window) -> f32 {
    let title = title.clone();
    let shown = if verbatim {
        title
    } else {
        crate::i18n::shared(title)
    };
    text_width(
        &shown,
        type_size::body(),
        window.text_style().font_weight,
        window,
    )
}

fn leading_width(columns: MenuColumns) -> f32 {
    match (columns.check, columns.icon) {
        (true, true) => panel::ICON_SIZE + MENU_ROW_CHECK_GAP + panel::ICON_SLOT + panel::ICON_GAP,
        (true, false) => panel::ICON_SIZE + panel::ICON_GAP,
        (false, true) => panel::ICON_SLOT + panel::ICON_GAP,
        (false, false) => 0.0,
    }
}

fn entry_width(entry: &MenuEntry, columns: MenuColumns, window: &Window) -> f32 {
    let weight = window.text_style().font_weight;
    let row = match entry {
        MenuEntry::Item(item) => std::iter::once(item)
            .chain(item.alternate.as_deref())
            .map(|form| {
                let icon = form.icon.is_some() || form.image.is_some();
                let check = form.checked && icon && !columns.check;
                let shortcut = form.shortcut.as_ref().map_or(0.0, |keys| {
                    let keys = SharedString::from(keys.clone());
                    SHORTCUT_GAP + text_width(&keys, type_size::small(), weight, window)
                });
                title_width(&form.title, form.verbatim, window)
                    + if check { TRAILING_ICON } else { 0.0 }
                    + form.trailing_icon.map_or(0.0, |_| TRAILING_ICON)
                    + shortcut
            })
            .fold(0.0, f32::max),
        MenuEntry::Submenu(sub) => title_width(&sub.title, sub.verbatim, window) + TRAILING_ICON,
        MenuEntry::Header(title) => {
            let title = crate::i18n::shared(title.clone());
            return text_width(&title, type_size::caption(), FontWeight::SEMIBOLD, window);
        }
        MenuEntry::Separator => return 0.0,
    };
    row + leading_width(columns)
}

pub(super) fn needed_width(entry: &MenuEntry, columns: MenuColumns, window: &Window) -> f32 {
    let edges = 2.0 * (POPOVER_BORDER + panel::ROW_INSET + panel::ROW_PADDING) + ROUNDING;
    entry_width(entry, columns, window) + edges
}

pub(super) fn level_width(entries: &[MenuEntry], room: f32, window: &Window) -> f32 {
    let columns = MenuColumns::of(entries);
    let widest = MAX_WIDTH.min(room.max(MENU_WIDTH));
    let mut width = MENU_WIDTH;
    for entry in entries {
        if width >= widest {
            break;
        }
        width = width.max(needed_width(entry, columns, window));
    }
    width.min(widest)
}

pub(super) fn submenu_lefts(anchor_x: f32, viewport: f32, scale: f32, widths: &[f32]) -> Vec<f32> {
    let lo = MENU_MARGIN * scale;
    let hi = |width: f32| (viewport - lo - width * scale).max(lo);
    let root = widths.first().copied().unwrap_or(MENU_WIDTH);
    let root_left = anchor_x.clamp(lo, hi(root));
    let mut parent = root_left;
    let mut leftward: Option<bool> = None;
    widths
        .windows(2)
        .map(|pair| {
            let hi = hi(pair[1]);
            let right = parent + (pair[0] - SUBMENU_INSET) * scale;
            let left = parent - (pair[1] - SUBMENU_INSET) * scale;
            let going_left =
                *leftward.get_or_insert(right > hi && (left >= lo || parent - lo > hi - parent));
            parent = if going_left {
                left.clamp(lo, parent.max(lo))
            } else {
                right.clamp(parent.min(hi), hi)
            };
            (parent - root_left) / scale
        })
        .collect()
}

pub(super) fn stacked_levels(lefts: &[f32], widths: &[f32]) -> Vec<bool> {
    let mut parent = 0.0;
    lefts
        .iter()
        .zip(widths.windows(2))
        .map(|(&left, pair)| {
            let moved = left - parent;
            parent = left;
            let beside = if moved < 0.0 { pair[1] } else { pair[0] };
            moved.abs() < beside - SUBMENU_INSET - 0.5
        })
        .collect()
}
