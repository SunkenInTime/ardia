use omnibox::{PageRow, SuggestOptions, SuggestionIndex, build_suggestions, built_in_engines};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn note_allocation() {
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
}

struct CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_allocation();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn a_longer_run_of_the_same_words_prepares_no_more_words() {
    let index = SuggestionIndex::build(
        [PageRow {
            url: "https://example.com/",
            title: "The state of the art",
            favicon: None,
            visits: 3,
            last_visit: 1,
        }],
        [],
    );
    let engines = built_in_engines();
    let options = SuggestOptions::new(&engines[0], 10);
    let allocations = |repeats: usize| {
        let typed = "the of ".repeat(repeats);
        let before = ALLOCATIONS.get();
        let result = build_suggestions(&typed, &index, &[], &options);
        let after = ALLOCATIONS.get();
        assert_eq!(black_box(result).items.len(), 2);
        after - before
    };
    allocations(1_000);
    let (short, long) = (allocations(1_000), allocations(5_000));
    assert!(
        long < short + 1_000,
        "8,000 more repeated words took {short} -> {long} allocations"
    );
}
