use std::cell::RefCell;

use engine::macos::menu::{HeldMenu, SharedBookmarks, bookmark_folders};
use ui::i18n::Locale;

struct Last {
    bookmarks: SharedBookmarks,
    locale: Locale,
    menus: [HeldMenu; 2],
}

thread_local! {
    static LAST: RefCell<Option<Last>> = const { RefCell::new(None) };
}

pub(super) fn bookmark_menus(bookmarks: &SharedBookmarks) -> [HeldMenu; 2] {
    let locale = ui::i18n::active();
    LAST.with_borrow_mut(|last| {
        if let Some(last) = last
            && last.locale == locale
            && last.bookmarks.same_rows(bookmarks)
        {
            return last.menus.clone();
        }
        let mut folders = bookmark_folders(bookmarks);
        super::localize_menus(&mut folders);
        let before = last.take().map(|last| last.menus);
        let mut at = 0;
        let menus = folders.map(|menu| {
            let same = before.as_ref().map(|menus| &menus[at]);
            at += 1;
            match same {
                Some(held) if *held.menu() == menu => held.clone(),
                _ => HeldMenu::new(menu),
            }
        });
        *last = Some(Last {
            bookmarks: bookmarks.clone(),
            locale,
            menus: menus.clone(),
        });
        menus
    })
}
