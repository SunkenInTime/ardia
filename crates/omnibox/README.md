# omnibox

Shared address bar logic for the desktop app and the phones: URL parsing and safety, search engines, bangs and suggestion ranking.

## Suggestions

- `count_words` counts repeats of the first 8 different words only and keeps later words one by one. That is on purpose: a page or command must match every word to score, so few still match after 8, and counting every word with a map made long texts without repeats 30% slower (#19341).

## Local read cache

`local_store::LocalStore` keeps a profile's history and bookmarks (address, title, visit and typed counts, last visit, bookmark flag, favicon address) in `omnibox-cache.sqlite`, so suggestions can be answered before Chromium starts. It holds no page text. The phone apps don't use it: they already keep their history in `mobile-store`.

The desktop app (`crates/app/src/omnibox_cache.rs`) keeps one in each regular profile's Chromium folder. At launch it hands the pages to `HistoryMap`, whose `suggested` answers the command bar from them until the engine's history has loaded. Only the command bar sees them: the History page, sync and plugins read what this launch has seen. Every later change of the history, deletes included, is copied back on a worker thread that the quit waits for. When an extension clears Chromium history, the History page and command bar drop visits in the reported range, or all visits for a full wipe. The file is emptied at once and holds only later visits until the next launch has loaded the engine's history. Bookmarks aren't sent, because the desktop already reads them from `bookmarks-cache.json` at launch, and typed counts are 0, because the engine's history answer has none.

- `query_instant` reads memory only and never waits for the disk. `open` and every write use the disk, so call them off the main thread.
- The file is a copy that can always be rebuilt. One that is damaged, or that another version wrote, is deleted instead of set aside, so old history isn't left behind.
- When the disk refuses a delete or a bookmark change, the whole file is removed and the cache goes on in memory until the next launch. The call still returns the error. If the file can't be removed either, every later write tries again first and fails until it is gone.
- `replace_history` makes the history exactly the given pages in one transaction, leaves unchanged rows alone, and counts as a delete, also for tickets.
- `replace_bookmarks` takes at most 5,000 bookmarks and refuses a longer list without changing anything, so the caller chooses which ones to send.
- `delete_since` forgets a page's whole count when its last visit is in the range, because the cache doesn't keep single visits. Send that page's remaining history again afterwards.
- `delete_host` covers the host with and without `www.`, not its other subdomains.
- Deletes, `replace_history` and `replace_bookmarks` also clear the write-ahead log. `record_history` doesn't: a page the engine reports with no visits leaves the cache, but its text can stay in the log until the next delete.
- Take a `sync_ticket` before asking the engine for history. If anything was deleted since, or the cache was opened again, `record_history` refuses the answer. Delete from the engine first and then here, so a later answer no longer holds the pages.
- The connection keeps an exclusive lock while it is open. On iPhone, keep the file out of the shared app group container: iOS ends an app that is suspended while it holds a lock there.

`every_reachable_state_survives_every_step` walks every state that two pages, their bookmarks and one waiting engine answer can reach, takes every step from each, and compares memory, the file and a reopened cache with a plain model.

```sh
cargo test -p omnibox --lib local_store
cargo test -p omnibox --test local_store
cargo test -p omnibox --release --test local_store -- --ignored --nocapture
```
