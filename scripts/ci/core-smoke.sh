#!/usr/bin/env bash
set -euo pipefail

cargo build --locked --release -p engine-ffi -p import-ffi
ARDIA_REQUIRE_IMPORT_CROSSCHECK=rust,linux python3 -I crates/import-core/tests/import-netscape/test_import_netscape.py -v
ARDIA_REQUIRE_IMPORT_CROSSCHECK=rust python3 -I crates/import-core/tests/import-bookmarks/test_import_bookmarks.py -v
ARDIA_REQUIRE_LINUX_CROSSCHECK=1 python3 -I crates/import-core/tests/linux-sync/test_linux_sync.py -v

flags=(-Wall -Wextra -Werror -pedantic -I crates/engine-ffi/include)
libs=(-lpthread -ldl -lm)
release="${CARGO_TARGET_DIR:-target}/release"
cc -std=c11 "${flags[@]}" crates/import-core/tests/c/smoke.c "$release/libardia_core.a" "${libs[@]}" -o "$RUNNER_TEMP/smoke-c"
"$RUNNER_TEMP/smoke-c"
cc -std=c11 "${flags[@]}" crates/import-core/tests/c/import_smoke.c "$release/libardia_import.a" "${libs[@]}" -o "$RUNNER_TEMP/import_smoke-c"
"$RUNNER_TEMP/import_smoke-c"
c++ -std=c++17 "${flags[@]}" crates/import-core/tests/cpp/smoke.cc "$release/libardia_core.a" "${libs[@]}" -o "$RUNNER_TEMP/smoke-cpp"
"$RUNNER_TEMP/smoke-cpp"
c++ -std=c++17 "${flags[@]}" crates/import-core/tests/cpp/import_smoke.cc "$release/libardia_import.a" "${libs[@]}" -o "$RUNNER_TEMP/import_smoke-cpp"
"$RUNNER_TEMP/import_smoke-cpp"
