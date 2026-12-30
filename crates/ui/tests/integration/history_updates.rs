use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use state::history::{History, HistoryEntry};
use ui::pages::history_model::{HistoryIndex, HistoryLayout, RowUrls};

struct Counting;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

fn note(size: usize) {
    let _ = ALLOCATED.try_with(|bytes| bytes.set(bytes.get() + size));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note(size);
        unsafe { System.realloc(block, layout, size) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const NOW: i64 = 1_795_000_000_000;
const PAGES: usize = 20_000;
const MOST_BYTES: usize = 16 * 1024;

fn page(at: usize) -> HistoryEntry {
    let last_visit = NOW - at as i64 * 120_000;
    HistoryEntry {
        url: format!("https://page{at}.example/"),
        title: format!("Page {at}"),
        favicon: None,
        visits: 1,
        last_visit,
        visit_times: vec![last_visit],
        earlier_visit: None,
    }
}

#[test]
fn an_open_history_page_does_not_copy_the_history_for_one_change() {
    let mut history = Arc::new(History::from_entries((0..PAGES).map(page)));
    let mut index = HistoryIndex::default();
    let mut layout = HistoryLayout::default();
    index.refresh(&mut layout, Some(&history), "", NOW);
    Arc::make_mut(&mut history).record_visit("https://first.example/", "First", None, NOW + 1);
    index.refresh(&mut layout, Some(&history), "", NOW);
    type Change = fn(&mut History);
    let changes: [(&str, Change); 4] = [
        ("a new page", |history| {
            history.record_visit("https://new.example/", "New", None, NOW + 2);
        }),
        ("a revisit", |history| {
            history.record_visit("https://page9000.example/", "", None, NOW + 3);
        }),
        ("a title", |history| {
            history.set_title("https://page5.example/", "Renamed");
        }),
        ("the oldest page making room for a new one", |history| {
            history.remove("https://page19999.example/");
            history.record_visit("https://newest.example/", "Newest", None, NOW + 4);
        }),
    ];
    for (change, apply) in changes {
        apply(Arc::make_mut(&mut history));
        let before = ALLOCATED.get();
        index.refresh(&mut layout, Some(&history), "", NOW);
        let shown = (8_990..9_020).filter_map(|at| layout.row(at));
        assert_eq!(shown.count(), 30, "{change}");
        let bytes = ALLOCATED.get() - before;
        assert!(bytes < MOST_BYTES, "{change} allocated {bytes} bytes");
        assert_eq!(layout.len(), history.len(), "{change}");
    }
}
