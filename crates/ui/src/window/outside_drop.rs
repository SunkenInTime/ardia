use std::any::Any;

use gpui::{App, ExternalItems, ExternalPaths, InteractiveElement, Window};

pub trait OutsideDrop: InteractiveElement + Sized {
    fn on_dropped_files(
        self,
        drop: impl Fn(&ExternalPaths, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.can_drop(|dragged, _, _| takes(dragged, opens_a_tab))
            .on_drop(drop)
    }

    fn on_dropped_links(
        self,
        drop: impl Fn(&ExternalItems, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dropped_items(opens_a_tab, drop)
    }

    fn on_dropped_items(
        self,
        wanted: fn(&ExternalItems) -> bool,
        drop: impl Fn(&ExternalItems, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.can_drop(move |dragged, _, _| takes(dragged, wanted))
            .on_drop(drop)
    }
}

impl<E: InteractiveElement> OutsideDrop for E {}

fn takes(dragged: &dyn Any, wanted: fn(&ExternalItems) -> bool) -> bool {
    if let Some(files) = dragged.downcast_ref::<ExternalPaths>() {
        return !files.paths().is_empty();
    }
    dragged.downcast_ref::<ExternalItems>().is_none_or(wanted)
}

fn opens_a_tab(items: &ExternalItems) -> bool {
    !crate::sidebar::drag::dropped_item_urls(items).is_empty()
}

pub fn opens_in_tab(items: &ExternalItems) -> bool {
    !items.paths().is_empty()
        || items.text().is_some_and(|text| !text.trim().is_empty())
        || !crate::window::page_overlays::dropped_entries(items, true).is_empty()
}

pub fn web_links(items: &ExternalItems) -> Vec<&String> {
    let is_web = |url: &&String| {
        let lower = url.to_ascii_lowercase();
        lower.starts_with("https://") || lower.starts_with("http://")
    };
    items.urls().iter().filter(is_web).collect()
}

pub fn name_of_only_link(items: &ExternalItems) -> Option<&str> {
    items
        .text()
        .filter(|_| items.urls().len() == 1 && !items.links_left_out)
}

pub fn has_web_link(items: &ExternalItems) -> bool {
    !web_links(items).is_empty()
}

pub fn has_words(items: &ExternalItems) -> bool {
    items.text().is_some_and(|text| !text.is_empty())
        || items.urls().iter().any(|url| !url.is_empty())
}
