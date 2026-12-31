# Security tests

These tests guard the places where data the user didn't type reaches a privileged part of the browser: a page's
messages and events, values a page returns from evaluated script, other devices' sync records, links from other apps,
plugin calls and the control socket. They run in the normal checks (`pnpm run test:root`, the packages'
portable tests and CI on every pull request) and add about 9 seconds. [Outbound secrets](#outbound-secrets) covers
the reverse: secrets Ardia holds never leaving through telemetry, logs, sync files or the control socket.

0.2.48 fixed a picked selector with a line break in it, which the content blocker stored as an extra filter line. The
value had passed a check that was right for the input it expected. These tests check what the privileged
sink finally receives, for every input shape in one shared list, so a check that is right for the expected input but
wrong for an awkward one fails here and not in a release.

## The layers

| Layer | File | What it checks |
| --- | --- | --- |
| Boundary table | `tools/checks/security/boundaries.json`, `tools/checks/security/boundaries.test.mjs` | Entry points written in the forms listed under [What the table detects](#what-the-table-detects), plus hand-kept rows for native gates. Each row names its source and its guard, and the files and symbols it cites must still exist. A new entry point in a detected form with no row fails, so does a changed call count, and so does a page script listening for a custom DOM event |
| Hostile inputs | `tools/checks/security/hostile-inputs.mjs` | One shared list: CR, LF, CRLF, FF, VT, NEL, U+2028/2029, NUL, BOM, lone surrogates, overlong strings, uBlock filter syntax (scriptlets, exceptions, HTML and header filters, network options, preparser directives, procedural and action operators), script, data, file and engine URL schemes, path traversal, Object prototype keys and wrong types |
| uBlock compile | `apps/browser/src/state/site/hidingRuleSink.test.mjs`, `scripts/lib/ublock-pinned.mjs` | Uses the uBlock Origin release `crates/app/resources/ubo.sh` pins. It appends each rule the picker could save to a user list as `appendUserFilters` does, runs Ardia's shipped cleanup from `ubo.sh` in Chromium, then parses as a trusted source (as uBlock treats My filters) and compiles with uBlock's own cosmetic engine. Each rule adds exactly one host-specific plain cosmetic record, or one line uBlock refuses that the blockers' own `querySelector` check refuses too; existing rules compile as before |
| Real browser | `apps/browser/src/state/site/elementPicker.test.mjs`, `engine/tests/page-script-synthetic-input.test.mjs` | Headless Chromium. Every element the real picker picks on a varied page (ids, test ids, classes, custom and non-ASCII tag names, tables, deep paths) saves; the picker refuses a planted picker object and ignores synthetic input; a page that rewrites the helpers the picker calls still gets only inert rules saved. The real `page_script.js`, with the screen-share picker shim on, sends no gesture-gated message (new-tab link notes, Peek, link drops, screen share) or Hide Element message for dispatched events, scripted clicks, `window.open` or `getDisplayMedia` without activation, or the old Hide Element event; the same harness sees a real click, a real share request and a real link drag get through |

`scripts/lib/test-chromium.mjs` finds the browser: `ARDIA_TEST_CHROMIUM`, a headless shell in Playwright's cache, or the
system Chrome GitHub's Linux runners ship. It needs no npm package. `scripts/lib/ublock-pinned.mjs` keeps only the uBlock zip in its cache (CI caches
the same zip), checks its SHA-256 on every run, unpacks it into a fresh temporary folder that the test removes when it
ends, and retries a download that fails on the network. Locally, a missing browser or no network skips those cases. A
checksum mismatch, a broken archive or an import error fails everywhere, and in CI everything fails.

## What the table detects

The table catches entry points added in the forms below, the way this codebase writes them. It's a tripwire for review,
not a proof: code written to slip past the detector is a review problem, not something the test tries to win.

Anything written another way isn't guaranteed to be found: give it a hand-kept row (`"detected": false`) or rewrite it
in a detected form. `boundaries.test.mjs` has one fixture per form below; each must raise a missing row, a changed
count or a grammar failure, and the shadowing fixture must raise nothing.

**Kind grammar.** A message kind, a literal event name and a plugin method name are one or more of `A–Z a–z 0–9 _ . : -`.
The test fails, naming the value, when a detected kind is outside that, including an empty kind or one with a space.

**TypeScript in `apps/browser/src`**, parsed by `tools/checks/security/boundary-detectors.mjs` with the TypeScript compiler,
which also resolves each name to its declaration, so a local that happens to share an alias's name doesn't count.
Generics (including an instantiation expression held in a variable), optional chaining, casts and parentheses don't
matter. Calls to `evaluate` as a member (`web.evaluate(…)`, `web?.evaluate(…)`, `web.evaluate?.(…)`,
`web["evaluate"](…)`), through `.call`/`.apply`, and through an alias bound in the same file: a variable set to
`….evaluate`, a destructured `{ evaluate }` or `{ evaluate: run }`, a property of a locally declared object literal
(`kit.look(…)`, or destructured from it), or a key of an object literal passed elsewhere and destructured by that key.
Counted per file.

**`page_script.js`, parsed the same way:**
- listeners: `addEventListener` called as a member, optionally, as the global `addEventListener(…)`, or through an
  alias bound as above (for example `const { addEventListener: listen } = EventTarget.prototype`), called directly, with
  `.call`, or with `apply(alias, target, [name, …])`/`Reflect.apply`. A literal event name gets its own row.
  The table counts aliases destructured from object arguments separately, whether the caller passes the object
  inline or through a variable. Both counts include computed names.
- messages: calls to a function named `send` or `post`, or to an alias of one bound as above, including a property of
  a locally declared object (`const bridge = { publish: send }; bridge.publish(…)`). A literal kind (string or template
  literal without substitutions) gets its own row; every call counts toward the pinned total.

**Objective-C++ (`.mm` files that receive page messages), by pattern:** `[kind isEqualToString:@"…"]` on one line.

**Swift, by pattern** (WebKit's page scripts are JavaScript inside Swift strings, so they aren't parsed):
`post(`/`send(` with a single- or double-quoted kind on one line in `WebKit*.swift`; `case "…":` in
`WebKitTab.pageMessage`, `WebKitTab+Site.swift` and `WebKitTab+FieldProviders.swift`; a per-script count of
`addEventListener(` and of `apply(alias, …)` for the aliases a script binds to `EventTarget.prototype.addEventListener` by
assignment (plus `listen` and `addListener`); every `userContentController(` handler. Names here are matched by text, not
resolved, and destructured aliases and computed names in these scripts are not guaranteed.

**Rust in `crates/` (the GPUI port), by pattern**, outside `tests/` folders and `tests.rs` files: per file, a count of
WebKit script message handlers (`method(userContentController:didReceiveScriptMessage:…)` or the same selector in
`sel!(…)`), of URL scheme handlers (`webView:startURLSchemeTask:`) and of `ExternalPaths`/`ExternalItems` and
`.on_dropped_files`/`.on_dropped_links`/`.on_dropped_items` (files, links and text dropped or pasted from another app); a row per `impl Adapter for <Type>` sync adapter; and per area, a count
of the control socket's `MethodSpec` entries in `control_protocol.rs` and its `SocketMethod` table
entries in `control_ops/` (by the area before the first dot of the method name). The test also counts direct
`import_readers::<module>::read(…)` calls per file and module. Aliased readers, other import functions, plugin
channel methods, page message kinds inside a handler and Apple Events need hand-kept rows.

**Other tables, by pattern:** `ShellEvents.Channel` cases, exported sync adapters, `case "…":` in the plugin channel,
`SOCKET_FAMILIES`, and spreads of the settings object outside the settings writer.

## Adding an entry point

When code starts taking data from a page, a frame, another device, another app, a plugin or the socket in one of the
detected forms, the boundary test names it. Anything else needs a hand-kept row. Then:

1. Add its row to `tools/checks/security/boundaries.json`: `id` as the failure printed it, `source` (one of `sources`),
   `guard` (what refuses bad input, in a sentence) and `checks` (`path#symbol` of the guard, so the row can't outlive
   it). Keep `count` equal to the call count the test reports. Rows for entry points no detector finds carry
   `"detected": false`.
2. Run the shared list through the new guard in `hostileInputs.test.mjs` and assert on what the sink receives, not on
   the guard's return value alone. A guard that should refuse everything in a class needs a positive control too, so
   the test can't pass because nothing ran.
3. If the guard lets something through, write the failing case. Fix it in the same change when the fix is small and
   clearly right; otherwise open an issue and mark the case `{ todo: "@<owner> until <YYYY-MM-DD>: <finding> open, #<issue>" }` so it
   runs, shows up and turns green when fixed; once the date passes the conventions check warns about it
   (`.agents/guides/conventions.md` › Skips and accepted risks carry an expiry).

A regression case is named after the finding it guards (`A1`, `D5`) and should fail with the fix reverted. Check that
once by reverting the fix's lines in your checkout before you commit the case.

## Outbound secrets

The table above guards what comes in. Secrets need the opposite guard: a password, a token or a recovery phrase that
Ardia holds must never go out through telemetry, a log line, a crash report, a sync file or the control socket.

**The rule.** A secret stays in a type that hides it from the moment it enters until the one call that needs the
plaintext. None of these types implements `Serialize`, so putting one in a payload struct doesn't compile. All but
`Zeroizing<String>` write their own `Debug`, so a log line that prints one doesn't show the secret.

| Type | Holds |
| --- | --- |
| `SecretValue` (`crates/engine/src/services.rs`) | The engine's answer to a secret call, such as a revealed password. Its text is wiped when it is dropped. `expose` and deref give the plain JSON value, which can be serialized, so keep that inside the call that needs it |
| `Secret` (`crates/ui/src/settings/data/secret.rs`) | A password or card number on its way from a Settings field |
| `PhraseText` (`crates/ui/src/sync_api.rs`) | The recovery phrase in the sync sheets |
| `SyncKeys` (`crates/mobile-sync/src/keys.rs`) | Sync keys |
| `Zeroizing<String>` | Plaintext in transit, wiped when it is dropped. Its `Debug` **does** print the text, so a struct with such a field writes its own `Debug`, as `ImportedCard` and `Cookie` do in `crates/import-readers` |

**Text that may hold a secret.** A provider can echo a credential in an error message, where no type protects it.
- Telemetry: `clean_properties` and `scrub_text` (`crates/telemetry/src/sanitize.rs`) take out GitHub, GitLab, OpenAI
  and Anthropic (`sk-`), Stripe, Slack, Google (`AIza`, `ya29.`, `1//0`) and AWS keys, JWTs, Bearer and Basic
  credentials, `password=`-style pairs, private key blocks and long random runs. The tests are in the same file.
- Control socket: `crates/app/src/control_ops/redact.rs` scrubs page console text and addresses with its own
  redaction rules (separate from telemetry's `sanitize.rs`, so unlabeled tokens such as bare `sk-` keys are covered by
  telemetry rather than the socket redactor), with its cases in `control_ops/fixtures/redaction.json`.

Passwords and recovery phrases have no shape a scrubber can find, so for them the type is the only guard.

**A new secret.** Give it one of these types where it enters, or a new type with a hand-written `Debug` and no
`Serialize`, and unwrap it only in the call that needs the plaintext.

## What it doesn't cover

These need a running app or a native build and are left to `.agents/guides/testing.md`'s acceptance runs and the Swift and C++
tests:

- Native gates: the Mac's pick confirmation (`ArdiaWebView+ContextMenu.mm`), main-frame and origin checks in
  `ArdiaWebView+PageMessages.mm`, WebKit's `frameInfo` checks, the control socket's peer check, plugin pin and archive
  verification (`packages/shell/plugin-tests`), import readers (`packages/import`), native messaging cleanup and the
  launch environment. The boundary table lists them so a change there is still reviewed.
- Linux's and Windows' native sinks. The Linux C++ guard has its own scenarios in `engine/linux/tests`;
  on Windows only the pure policies in `engine/windows/tests` (the updater, window policy and `tab.command`
  `evaluate` reply) run here, from `hostileInputs.test.mjs`, and the rest of the host needs a Windows build.
- Anything that needs a real origin, such as the Chrome Web Store helper, or an OS prompt.
- Timing: races between a check and a use, and stale state across navigations.

Open findings from the 0.2.48 review that these tests mark but don't fix are listed in the rows that cite them
(`findings`) and as `todo` cases.
