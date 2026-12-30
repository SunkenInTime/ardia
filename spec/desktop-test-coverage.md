# Desktop regression tests

These tests cover desktop behavior across the app and engine. Run `node scripts/ci/parity-tests.mjs` to check the links, or add `--list` to see the test names.

| Behavior | Tests |
| --- | --- |
| Toolbar layout and window corners while scrolling on Linux | `engine/linux/tests/test_window_corners.py` and `engine/linux/tests/test_pane_layout.py` |
| The toolbar follows the painted page header and ignores the theme-color meta tag | `engine/windows/tests/page_theme_script.test.mjs`, `crates/engine/tests/page_script.test.mjs#the toolbar takes the header painted under it and ignores the page's theme-color` and `engine/windows/tests/page_theme_script.test.mjs#a theme-color meta is ignored and the page's own colour is sent` |
| The toolbar resamples a picture when its effective opacity changes | `crates/engine/tests/page_script.test.mjs#a picture is reported again when it or an ancestor fades` |
| Ad and tracker blocking | `engine/tests/ubo-scriptlets.test.mjs` and `engine/tests/ubo-ad-shield.test.mjs` |
| Mini player for pinned media tabs | `tools/checks/invariants.test.mjs` |
| Importing spaces and bookmarks | `engine/linux/tests/test_import_zen.py` and `crates/import-core/tests/import-bookmarks/test_import_bookmarks.py` |
