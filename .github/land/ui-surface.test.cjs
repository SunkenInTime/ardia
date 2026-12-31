const test = require("node:test");
const { runInNewContext } = require("node:vm");
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const uiSurface = require("./ui-surface.cjs");
require("../../scripts/lib/scratch-git.mjs");

const CLI = path.join(__dirname, "ui-surface.cjs");

test("isDesktopUiSurfaceFile matches non-test desktop UI and theme Rust files only", () => {
  const included = [
    "crates/ui/src/omnibox/view.rs",
    "crates/ui/src/settings/rows.rs",
    "crates/theme/src/profile_theme.rs",
    "crates/theme/src/tokens.rs",
  ];
  for (const file of included) assert.equal(uiSurface.isDesktopUiSurfaceFile(file), true, file);

  const excluded = [
    "crates/ui/src/tests/command_bar_theme.rs",
    "crates/ui/src/test/foo.rs",
    "crates/ui/src/onboarding/tests.rs",
    "crates/ui/src/sidebar/row_test.rs",
    "crates/theme/src/command_bar_theme_tests.rs",
    "crates/ui/src/i18n/mod.rs",
    "crates/ui/src/i18n/zh_hans.json",
    "crates/ui/src/settings/whats_sent.json",
    "crates/state/src/tabs.rs",
    "apps/site/src/components/Hero.astro",
    null,
    "",
  ];
  for (const file of excluded) assert.equal(uiSurface.isDesktopUiSurfaceFile(file), false, String(file));
});

test("PR #9499 fixture: adding suggestion-selection vertical pill triggers new_element and new_chrome_shape", () => {
  const omniboxPatch = [
    "@@ -582,7 +580,23 @@ fn suggestion_row(",
    "         .flex()",
    "         .items_center()",
    "-        .when(selected, |this| this.bg(selected_fill(c)))",
    "+        .when(selected, |this| {",
    "+            let fill = theme.command_bar_selected();",
    "+            this.bg(hsla(fill)).child(",
    "+                div()",
    "+                    .debug_selector(|| \"suggestion-selection\".into())",
    "+                    .w(px(3.0))",
    "+                    .h(px(18.0))",
    "+                    .rounded_full()",
    "+                    .bg(hsla(ink)),",
    "+            )",
    "+        })",
  ].join("\n");
  const themePatch = [
    "@@ -42,4 +42,4 @@ fn derive_selection(",
    "-    let lightness = base.l.max(0.12);",
    "+    let lightness = base.l.max(0.18);",
  ].join("\n");
  const testPatch = [
    "@@ -1,3 +1,5 @@",
    "+    let _ = div().rounded_full();",
  ].join("\n");
  const result = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/omnibox/view.rs", patch: omniboxPatch, changes: 11, additions: 10, deletions: 1 },
    { filename: "crates/theme/src/profile_theme.rs", patch: themePatch, changes: 2, additions: 1, deletions: 1 },
    { filename: "crates/ui/src/tests/command_bar_theme.rs", patch: testPatch, changes: 1, additions: 1, deletions: 0 },
  ]);
  assert.equal(result.state, "needs_approval");
  assert.deepEqual(result.files, ["crates/ui/src/omnibox/view.rs"]);
  assert.deepEqual(result.signals, ["new_element", "new_chrome_shape"]);
});

test("PR #9913 fixture: adding a new Settings toggle triggers new_settings_control and settings_row_changed", () => {
  const patch = [
    "@@ -1198,6 +1184,10 @@ pub const ROWS: &[Row] = &[",
    "     row(\"shortcuts.mouseGestures\", Shortcuts, \"Clicks\", \"Mouse gestures\", Toggle(\"mouseGestures\"))",
    "+    row(\"shortcuts.middleClickAutoscroll\", Shortcuts, \"Clicks\", \"Middle-click autoscroll\", Toggle(\"middleClickAutoscroll\"))",
    "+        .explains(\"Press the middle button on a page, then move the pointer to scroll.\")",
    "+        .keys(\"autoscroll middle click\")",
  ].join("\n");
  const result = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/settings/rows.rs", patch, changes: 3, additions: 3, deletions: 0 },
  ]);
  assert.equal(result.state, "needs_approval");
  assert.deepEqual(result.files, ["crates/ui/src/settings/rows.rs"]);
  assert.deepEqual(result.signals, ["new_settings_control", "settings_row_changed"]);
});

test("PR #9819 fixture: moving Settings rows between panes triggers settings_row_changed even with net zero rows", () => {
  const patch = [
    "@@ -900,3 +900,6 @@ pub const ROWS: &[Row] = &[",
    "+    row(\"tabs.ctrlTab\", Tabs, \"Switching tabs\", \"Ctrl+Tab goes to\", CardChoice(\"tabSwitcherOrder\", SWITCHER_ORDERS))",
    "+    row(\"tabs.afterClosingTab\", Tabs, \"Switching tabs\", \"After closing a tab\", Control::Custom(C::AfterClosing))",
    "@@ -1054,6 +1057,3 @@ pub const ROWS: &[Row] = &[",
    "-    row(\"appearance.ctrlTab\", Appearance, \"Switching tabs\", \"Ctrl+Tab goes to\", CardChoice(\"tabSwitcherOrder\", SWITCHER_ORDERS))",
    "-    row(\"appearance.afterClosingTab\", Appearance, \"Switching tabs\", \"After closing a tab\", Control::Custom(C::AfterClosing))",
  ].join("\n");
  const result = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/settings/rows.rs", patch, changes: 4, additions: 2, deletions: 2 },
  ]);
  assert.equal(result.state, "needs_approval");
  assert.deepEqual(result.files, ["crates/ui/src/settings/rows.rs"]);
  assert.deepEqual(result.signals, ["settings_row_changed"]);
});

test("adding an icon, shadow, border or explicit Control variant triggers its signal", () => {
  const icon = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/toolbar/view.rs", patch: "@@ -1,1 +1,2 @@\n+    icon(Icon::Sparkles)" },
  ]);
  assert.equal(icon.state, "needs_approval");
  assert.deepEqual(icon.signals, ["new_icon"]);

  const shadow = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/primitives/glass.rs", patch: "@@ -1,1 +1,2 @@\n+    el.shadow_outside_only().border_1()" },
  ]);
  assert.equal(shadow.state, "needs_approval");
  assert.deepEqual(shadow.signals, ["new_chrome_shape"]);

  const control = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/settings/view.rs", patch: "@@ -1,1 +1,2 @@\n+    let c = Control::Segmented(\"mode\", OPTIONS);" },
  ]);
  assert.equal(control.state, "needs_approval");
  assert.deepEqual(control.signals, ["new_settings_control"]);
});

test("pure removals and reverts pass cleanly", () => {
  const revertPill = [
    "@@ -580,15 +580,3 @@ fn suggestion_row(",
    "-                div()",
    "-                    .debug_selector(|| \"suggestion-selection\".into())",
    "-                    .rounded_full()",
    "-                    .bg(hsla(ink)),",
    "+                this.bg(selected_fill(c))",
  ].join("\n");
  assert.equal(uiSurface.analyzeFiles([{ filename: "crates/ui/src/omnibox/view.rs", patch: revertPill }]).state, "clean");

  const revertRow = [
    "@@ -1184,4 +1184,1 @@ pub const ROWS: &[Row] = &[",
    "-    row(\"shortcuts.middleClickAutoscroll\", Shortcuts, \"Clicks\", \"Middle-click autoscroll\", Toggle(\"middleClickAutoscroll\"))",
  ].join("\n");
  assert.equal(uiSurface.analyzeFiles([{ filename: "crates/ui/src/settings/rows.rs", patch: revertRow }]).state, "clean");
});

test("moving helper div and chrome shape across two UI files is net zero and passes cleanly", () => {
  const fromPatch = [
    "@@ -10,5 +10,1 @@",
    "-    div().rounded_full().child(svg())",
  ].join("\n");
  const toPatch = [
    "@@ -1,1 +1,5 @@",
    "+    div()",
    "+        .rounded_full()",
    "+        .child(svg())",
  ].join("\n");
  const result = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/sidebar/row.rs", patch: fromPatch },
    { filename: "crates/ui/src/sidebar/badge.rs", patch: toPatch },
  ]);
  assert.equal(result.state, "clean");
});

test("pure color, math, layout and copy bug fixes pass cleanly", () => {
  const colorAndMath = [
    "@@ -40,6 +40,6 @@",
    "-    .border_color(hsla(theme.border()))",
    "-    .px(px(8.0))",
    "+    .border_color(hsla(theme.border_strong()))",
    "+    .px(px(10.0))",
  ].join("\n");
  const copyFix = [
    "@@ -1198,2 +1198,2 @@",
    "-    row(\"tabs.foo\", Tabs, \"General\", \"Old label\", Toggle(\"foo\"))",
    "+    row(\"tabs.foo\", Tabs, \"General\", \"New label\", Toggle(\"foo\"))",
  ].join("\n");
  const wrapFix = [
    "@@ -10,1 +10,2 @@",
    "-    div().child(div())",
    "+    div()",
    "+        .child(div())",
  ].join("\n");
  const result = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/omnibox/view.rs", patch: colorAndMath },
    { filename: "crates/ui/src/settings/rows.rs", patch: copyFix },
    { filename: "crates/ui/src/sidebar/row.rs", patch: wrapFix },
  ]);
  assert.equal(result.state, "clean");
});

test("test-only and non-desktop changes are unneeded", () => {
  const result = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/tests/a11y.rs", patch: "@@ -1,1 +1,2 @@\n+    div().rounded_full()" },
    { filename: "crates/theme/src/tokens_tests.rs", patch: "@@ -1,1 +1,2 @@\n+    Icon::Gear" },
    { filename: "crates/ui/src/i18n/mod.rs", patch: "@@ -1,1 +1,2 @@\n+    div()" },
    { filename: "crates/state/src/tabs.rs", patch: "@@ -1,1 +1,2 @@\n+    div()" },
  ]);
  assert.equal(result.state, "unneeded");
});

test("truncated or missing patches on modified qualifying UI files fail closed as unknown", () => {
  const truncated = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/omnibox/view.rs", status: "modified", changes: 500, additions: 400, deletions: 100 },
  ]);
  assert.equal(truncated.state, "unknown");
  assert.match(truncated.detail, /GitHub omitted the patch for crates\/ui\/src\/omnibox\/view\.rs/);

  const noAdditions = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/omnibox/old.rs", status: "removed", changes: 200, additions: 0, deletions: 200 },
  ]);
  assert.equal(noAdditions.state, "clean");

  const pureRename = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/omnibox/renamed.rs", status: "renamed", changes: 0, additions: 0, deletions: 0 },
  ]);
  assert.equal(pureRename.state, "clean");
});

test("adding an img(source), .rounded(...) or .border(...) triggers its signal while moves, radius edits and border_color stay clean", () => {
  const addedImg = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/content/toolbar.rs", patch: "@@ -1225,1 +1225,2 @@\n+        .child(img(image_source))" },
  ]);
  assert.equal(addedImg.state, "needs_approval");
  assert.deepEqual(addedImg.signals, ["new_element"]);

  const movedImg = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/content/toolbar.rs", patch: "@@ -1225,1 +1225,0 @@\n-        .child(img(image_source))" },
    { filename: "crates/ui/src/content/header.rs", patch: "@@ -10,0 +10,1 @@\n+        .child(ui::img(image_source))" },
  ]);
  assert.equal(movedImg.state, "clean");

  const addedRounded = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/alert.rs", patch: "@@ -220,1 +220,2 @@\n+        .rounded(px(8.))" },
  ]);
  assert.equal(addedRounded.state, "needs_approval");
  assert.deepEqual(addedRounded.signals, ["new_chrome_shape"]);

  const addedBorder = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/alert.rs", patch: "@@ -220,1 +220,2 @@\n+        .border(px(1.))" },
  ]);
  assert.equal(addedBorder.state, "needs_approval");
  assert.deepEqual(addedBorder.signals, ["new_chrome_shape"]);

  const adjusted = uiSurface.analyzeFiles([
    {
      filename: "crates/ui/src/alert.rs",
      patch: [
        "@@ -220,2 +220,3 @@",
        "-        .rounded(px(6.))",
        "-        .border(px(1.))",
        "+        .rounded(px(8.))",
        "+        .border(px(2.))",
        "+        .border_color(hsla(theme.border()))",
      ].join("\n"),
    },
  ]);
  assert.equal(adjusted.state, "clean");
});

test("Settings row keys canonicalize whitespace and catch multi-line pane-only moves without flagging copy edits", () => {
  const wrapped = uiSurface.analyzeFiles([
    {
      filename: "crates/ui/src/settings/rows.rs",
      patch: [
        "@@ -900,1 +900,3 @@ pub const ROWS: &[Row] = &[",
        "-    row(\"tabs.foo\", Tabs, \"General\", \"Label\", Toggle(\"foo\"))",
        "+    row( \"tabs.foo\",",
        "+        Tabs,",
        "+        \"General\", \"Label\", Toggle(\"foo\"))",
      ].join("\n"),
    },
  ]);
  assert.equal(wrapped.state, "clean");
  assert.deepEqual([...uiSurface.settingsRowKeys("row( \"tabs.foo\", Tabs,")], ["tabs.foo:Tabs"]);

  const multilinePaneMove = uiSurface.analyzeFiles([
    {
      filename: "crates/ui/src/settings/rows.rs",
      patch: [
        "@@ -716,6 +716,6 @@ pub const ROWS: &[Row] = &[",
        "     row(",
        "         \"general.defaultBrowser\",",
        "-        General,",
        "+        Appearance,",
        "         \"Default browser\",",
        "         \"Default browser\",",
        "         Button(\"Set Ardia as Default\", Act::Command(\"settings:makeDefaultBrowser\")),",
      ].join("\n"),
    },
  ]);
  assert.equal(multilinePaneMove.state, "needs_approval");
  assert.deepEqual(multilinePaneMove.signals, ["settings_row_changed"]);
  assert.deepEqual(multilinePaneMove.files, ["crates/ui/src/settings/rows.rs"]);

  const multilineCopyEdit = uiSurface.analyzeFiles([
    {
      filename: "crates/ui/src/settings/rows.rs",
      patch: [
        "@@ -716,7 +716,7 @@ pub const ROWS: &[Row] = &[",
        "     row(",
        "         \"general.defaultBrowser\",",
        "         General,",
        "         \"Default browser\",",
        "-        \"Old description\",",
        "+        \"New description\",",
        "         Button(\"Set Ardia as Default\", Act::Command(\"settings:makeDefaultBrowser\")),",
      ].join("\n"),
    },
  ]);
  assert.equal(multilineCopyEdit.state, "clean");
});

test("inline #[cfg(test)] modules are excluded without hiding production additions in the same file", () => {
  const inlineTestPatch = [
    "@@ -78,6 +78,12 @@ fn prod() {",
    " }",
    " ",
    " #[cfg(test)]",
    " mod tests {",
    "     use super::*;",
    "+",
    "+    #[ui::test]",
    "+    fn fixture() {",
    "+        let _ = div().rounded_full().into_any_element();",
    "+    }",
  ].join("\n");
  assert.equal(
    uiSurface.analyzeFiles([{ filename: "crates/ui/src/chrome_slot_conflicts.rs", patch: inlineTestPatch }]).state,
    "clean",
  );

  const headerTestPatch = [
    "@@ -90,4 +90,7 @@ mod tests {",
    "     fn existing() {}",
    "+    #[test]",
    "+    fn added() { let _ = div().border_1(); }",
  ].join("\n");
  assert.equal(
    uiSurface.analyzeFiles([{ filename: "crates/ui/src/chrome_slot_conflicts.rs", patch: headerTestPatch }]).state,
    "clean",
  );

  const sourceWithTopCfgTestImport = [
    "#[cfg(test)]",
    "use std::collections::HashSet;",
    "",
    "fn render() {",
    "    div().rounded_full()",
    "}",
    "",
    "#[cfg(test)]",
    "mod tests {",
    "    fn a() {}",
    "    fn b() {}",
    "    fn c() {",
    "        let _ = div().rounded_full();",
    "    }",
    "}",
  ].join("\n");

  const deepTestHunkWithContent = [
    "@@ -11,3 +11,6 @@ fn b() {}",
    "     fn b() {}",
    "+    fn c() {",
    "+        let _ = div().rounded_full();",
    "+    }",
  ].join("\n");
  assert.equal(
    uiSurface.analyzeFiles([
      { filename: "crates/ui/src/chrome_slot_conflicts.rs", patch: deepTestHunkWithContent, content: sourceWithTopCfgTestImport },
    ]).state,
    "clean",
  );

  const prodAfterTopCfgTestImport = [
    "@@ -1,6 +1,7 @@",
    " #[cfg(test)]",
    " use std::collections::HashSet;",
    " ",
    " fn render() {",
    "+    div().rounded_full()",
    " }",
  ].join("\n");
  const prodResult = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/chrome_slot_conflicts.rs", patch: prodAfterTopCfgTestImport, content: sourceWithTopCfgTestImport },
  ]);
  assert.equal(prodResult.state, "needs_approval");
  assert.deepEqual(prodResult.signals, ["new_element", "new_chrome_shape"]);

  const testDeleteCannotCancelProdAdd = [
    "@@ -4,3 +4,4 @@ fn render() {",
    "+    svg()",
    " }",
    "@@ -8,5 +9,4 @@ #[cfg(test)]",
    " mod tests {",
    "-    fn old() { let _ = svg(); }",
    " }",
  ].join("\n");
  const mixResult = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/chrome_slot_conflicts.rs", patch: testDeleteCannotCancelProdAdd },
  ]);
  assert.equal(mixResult.state, "needs_approval");
  assert.deepEqual(mixResult.signals, ["new_element"]);

  const beforeTestThenProd = [
    "#[cfg(test)]",
    "mod tests {",
    "    fn a() {}",
    "    fn b() {}",
    "    fn c() {}",
    "    fn d() {}",
    "}",
    "",
    "fn helper_1() {}",
    "fn helper_2() {}",
    "fn helper_3() {}",
    "",
    "fn render() {",
    "    div()",
    "}",
  ].join("\n");
  const afterTestThenProd = [
    "#[cfg(test)]",
    "mod tests {",
    "    fn a() { let _ = div(); }",
    "    fn b() {}",
    "    fn c() {}",
    "    fn d() {}",
    "}",
    "",
    "fn helper_1() {}",
    "fn helper_2() {}",
    "fn helper_3() {}",
    "",
    "fn render() {",
    "    div()",
    "        .child(div().rounded_full())",
    "}",
  ].join("\n");
  const testHunkThenProdHunk = [
    "@@ -1,4 +1,4 @@",
    " #[cfg(test)]",
    " mod tests {",
    "-    fn a() {}",
    "+    fn a() { let _ = div(); }",
    "     fn b() {}",
    "@@ -13,3 +13,4 @@ fn render() {",
    " fn render() {",
    "     div()",
    "+        .child(div().rounded_full())",
    " }",
  ].join("\n");

  const patchOnlyGap = uiSurface.analyzeFiles([
    { filename: "crates/ui/src/omnibox/view.rs", patch: testHunkThenProdHunk },
  ]);
  assert.equal(patchOnlyGap.state, "needs_approval");
  assert.deepEqual(patchOnlyGap.signals, ["new_element", "new_chrome_shape"]);

  const withFullSourceGap = uiSurface.analyzeFiles([
    {
      filename: "crates/ui/src/omnibox/view.rs",
      patch: testHunkThenProdHunk,
      beforeContent: beforeTestThenProd,
      content: afterTestThenProd,
    },
  ]);
  assert.equal(withFullSourceGap.state, "needs_approval");
  assert.deepEqual(withFullSourceGap.signals, ["new_element", "new_chrome_shape"]);

  const misleadingHeaderWithFullSource = [
    "@@ -13,3 +13,4 @@ mod tests {",
    " fn render() {",
    "     div()",
    "+        .child(div().rounded_full())",
    " }",
  ].join("\n");
  const authoritativeSource = uiSurface.analyzeFiles([
    {
      filename: "crates/ui/src/omnibox/view.rs",
      patch: misleadingHeaderWithFullSource,
      beforeContent: beforeTestThenProd,
      content: afterTestThenProd,
    },
  ]);
  assert.equal(authoritativeSource.state, "needs_approval");
  assert.deepEqual(authoritativeSource.signals, ["new_element", "new_chrome_shape"]);

  const genuineTestAdditionAfterSource = [
    "#[cfg(test)]",
    "mod tests {",
    "    fn a() { let _ = div().rounded_full(); }",
    "    fn b() {}",
    "    fn c() {}",
    "    fn d() { let _ = div().border_1(); }",
    "}",
    "",
    "fn helper_1() {}",
    "fn helper_2() {}",
    "fn helper_3() {}",
    "",
    "fn render() {",
    "    div()",
    "}",
  ].join("\n");
  const genuineTestAdditionPatch = [
    "@@ -1,4 +1,4 @@",
    " #[cfg(test)]",
    " mod tests {",
    "-    fn a() {}",
    "+    fn a() { let _ = div().rounded_full(); }",
    "     fn b() {}",
    "@@ -6,2 +6,2 @@ mod tests {",
    "-    fn d() {}",
    "+    fn d() { let _ = div().border_1(); }",
    " }",
  ].join("\n");
  assert.equal(
    uiSurface.analyzeFiles([
      { filename: "crates/ui/src/omnibox/view.rs", patch: genuineTestAdditionPatch },
    ]).state,
    "clean",
  );
  assert.equal(
    uiSurface.analyzeFiles([
      {
        filename: "crates/ui/src/omnibox/view.rs",
        patch: genuineTestAdditionPatch,
        beforeContent: beforeTestThenProd,
        content: genuineTestAdditionAfterSource,
      },
    ]).state,
    "clean",
  );
});

test("CLI checks --diff ranges cleanly in a git repository, including custom diff prefixes and out-of-context inline tests", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "ui-surface-test-"));
  const git = (...args) => spawnSync("git", args, { cwd: dir, encoding: "utf8" });
  try {
    git("init", "-q", "-b", "main");
    git("config", "user.email", "test@example.com");
    git("config", "user.name", "Test");
    git("config", "diff.srcPrefix", "old/");
    git("config", "diff.dstPrefix", "new/");
    const uiFile = path.join(dir, "crates/ui/src/omnibox/view.rs");
    fs.mkdirSync(path.dirname(uiFile), { recursive: true });
    fs.writeFileSync(
      uiFile,
      [
        "fn render() { div().px(px(8.0)) }",
        "",
        "#[cfg(test)]",
        "mod tests {",
        "    fn a() {}",
        "    fn b() {}",
        "    fn c() {}",
        "    fn d() {}",
        "    fn e() {}",
        "}",
        "",
      ].join("\n"),
    );
    git("add", ".");
    git("commit", "-q", "-m", "base");

    fs.writeFileSync(
      uiFile,
      [
        "fn render() { div().px(px(10.0)) }",
        "",
        "#[cfg(test)]",
        "mod tests {",
        "    fn a() {}",
        "    fn b() {}",
        "    fn c() {}",
        "    fn d() {}",
        "    fn e() { let _ = div().rounded_full(); }",
        "}",
        "",
      ].join("\n"),
    );
    git("commit", "-q", "-am", "layout tweak and test fixture");
    const clean = spawnSync(process.execPath, [CLI, "--diff", "HEAD~1..HEAD", "--json"], { cwd: dir, encoding: "utf8" });
    assert.equal(clean.status, 0, clean.stdout + clean.stderr);
    assert.equal(JSON.parse(clean.stdout).state, "clean");

    fs.writeFileSync(uiFile, "fn render() { div().px(px(10.0)).child(div().rounded_full()) }\n");
    git("commit", "-q", "-am", "add pill");
    const flagged = spawnSync(process.execPath, [CLI, "--diff", "HEAD~1..HEAD", "--json"], { cwd: dir, encoding: "utf8" });
    assert.equal(flagged.status, 1, flagged.stdout + flagged.stderr);
    const parsed = JSON.parse(flagged.stdout);
    assert.equal(parsed.state, "needs_approval");
    assert.deepEqual(parsed.signals, ["new_element", "new_chrome_shape"]);
    assert.deepEqual(parsed.files, ["crates/ui/src/omnibox/view.rs"]);

    const message = spawnSync(process.execPath, [CLI, "--diff", "HEAD~1..HEAD"], { cwd: dir, encoding: "utf8" });
    assert.equal(message.status, 1, message.stdout + message.stderr);
    assert.match(message.stdout, /Needs human UI sign-off \(ui-approved or current-head review\)/);
    assert.match(message.stdout, /explicitly ask their agent in chat to add it\. Agents must never add it on their own\./);
    assert.match(message.stdout, /Exception: a change under rule 3, 4 or 5 of The Owner's Golden Rules in AGENTS\.md needs the owner's own approval\. Another contributor's approval, or an agent reporting that the owner agreed, is not enough\./);

    const bad = spawnSync(process.execPath, [CLI, "--diff", "--output=/tmp/x"], { cwd: dir, encoding: "utf8" });
    assert.equal(bad.status, 2);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("only the mock host is excluded, onboarding mock scenes draw real UI", () => {
  for (const path of ["mock.rs", "mock/page_slots.rs", "mock/menus/platform.rs"]) {
    assert.equal(uiSurface.isDesktopUiSurfaceFile(`crates/ui/src/${path}`), false);
    assert.equal(uiSurface.isDesktopUiSurfaceFile(`crates/ui/src/onboarding/${path}`), true);
  }
});

test("cfg variants exclude test fixtures and keep the next production item", () => {
  for (const cfg of [
    'all(test, target_os = "macos")', "all(any(test, test), unix)", "all(unix, test)",
    "any(all(test, unix), all(test, windows))", "all(not(unix), test,)",
  ]) {
    const lines = [`#[cfg(${cfg})]`, "mod probes {", "    fn draw() { div().rounded_full(); }", "}", "fn draw() { svg(); }"];
    assert.deepEqual([...uiSurface.inlineTestLines(lines.join("\n"))], [1, 2, 3, 4]);
    const patch = lines.slice(0, 4).map((line) => "+" + line).join("\n");
    assert.equal(uiSurface.analyzeFiles([{ filename: "crates/ui/src/view.rs", patch }]).state, "clean");
  }
  assert.equal(uiSurface.inlineTestLines("#[cfg(not(test))]\nfn draw() { svg(); }").size, 0);
});

test("invisible wrappers, existing menu states and Control patterns add no chrome", () => {
  const filename = "crates/ui/src/settings/view.rs";
  for (const patch of [
    "+div()\n+    .absolute()\n+    .size_0()\n+    .on_mouse_down_out(close_on_press(c))",
    "-.children(still(picture))\n+div().size_full().children(still(Some(last)))",
    "+div().flex_none().h(px(gap))",
    '+let existing = row("general.secureDns");',
    "+Control::Toggle => true,\n+Control::Popup(key, options) => render(key, options),",
    "+let Control::Button(_, action) = control else { return };",
    "+Icon::Gear => true,\n+if glyph == Icon::Pin || Icon::Gear != other {}",
    " MenuItem::new(\"compact\", \"Compact Toolbar\")\n+    .icon(Icon::TopStrip)\n     .checked(compact)",
    "+.when(self.checked, |this| {\n+    this.child(div().child(icon(Icon::Check, size, ink)))\n+})\n-this.child(icon(Icon::Check, size, ink))",
    "-el.rounded(px(r))\n+if tall { el.rounded(px(r)) } else { el.rounded(px(s)) }",
  ]) assert.equal(uiSurface.analyzeFiles([{ filename, patch }]).state, "clean", patch);
});

test("visible additions survive the wrapper, icon and control filters", () => {
  for (const code of [
    'div().child("New")', "div().child(label)", "div().size_full().bg(fill)", "div().rounded_full()", "gradient_fill(color, rows)",
    'IconButton::new("back", Icon::ChevronRight, p)', 'PushButton::new("apply")',
    'MenuItem::new("split", title).icon(if pair { Icon::Split } else { Icon::SplitThree })',
    'icon(Icon::Check, size, ink)', '.child(Icon::Gear)', 'Control::Toggle("compact")',
    'row("tabs.linksOpenInFront", Tabs, "Links", "Open in front", Toggle("linksOpenInFront"))',
  ]) {
    const result = uiSurface.analyzeFiles([{ filename: "crates/ui/src/settings/view.rs", patch: "+" + code }]);
    assert.equal(result.state, "needs_approval", code);
  }
});

test("whole source restores omitted deletions across splits and still catches new rows and chrome", () => {
  const from = "crates/ui/src/settings/subpages.rs";
  const to = "crates/ui/src/settings/subpages/controls.rs";
  const source = 'row("tabs.foo", Tabs, "General", "Foo", Control::Toggle("foo"))\ndiv().rounded_full()';
  const added = { filename: to, status: "added", patch: source.split("\n").map((line) => "+" + line).join("\n") };
  for (const omitted of [
    { filename: from, status: "modified", changes: 4000, additions: 1, deletions: 3999 },
    { filename: from, status: "removed", changes: 4000, additions: 0, deletions: 4000 },
    { filename: from, status: "modified", changes: 4000, additions: 1, deletions: 3999, patch: "@@ -1 +1 @@\n+mod controls;" },
  ]) {
    assert.equal(uiSurface.analyzeFiles([omitted, added]).state, "unknown");
    const restored = { ...omitted, beforeContent: source, content: "mod controls;" };
    assert.equal(uiSurface.analyzeFiles([restored, added]).state, "clean");
    for (const patch of [added.patch + "\n+svg()", added.patch.replace("Tabs,", "Appearance,")]) {
      assert.equal(uiSurface.analyzeFiles([restored, { ...added, patch }]).state, "needs_approval");
    }
  }
});

test("moving paint onto a new scroll wrapper or into a clipping helper leaves no net new element", () => {
  const filename = "crates/ui/src/plugins/inspector/view.rs";
  const scroll = [
    "-div().id(\"inspector\").size_full().bg(panel).overflow_y_scroll().child(header)",
    "+let body = div().flex().flex_col().child(header);",
    "+div().size_full().flex().flex_col().bg(panel).child(window_scroll_body(body))",
  ].join("\n");
  assert.equal(uiSurface.analyzeFiles([{ filename, patch: scroll }]).state, "clean");
  assert.equal(uiSurface.analyzeFiles([{ filename, patch: scroll.replace(".overflow_y_scroll()", "") }]).state, "needs_approval");
  assert.equal(uiSurface.analyzeFiles([{ filename, patch: scroll.replace("window_scroll_body(body)", 'window_scroll_body(SharedString::new_static("New"))') }]).state, "needs_approval");
  checkBothSources('div().child(rows)', 'div().id("list").overflow_y_scroll().child(rows)', "clean");
  const band = "-div().absolute().rounded_tl(left).rounded_tr(right).bg(fill)\n+top_band(div().absolute(), fill)";
  const helper = "+div().overflow_hidden().child(div().rounded_tl(left).rounded_tr(right).bg(fill))";
  assert.equal(uiSurface.analyzeFiles([
    { filename: "crates/ui/src/content/toolbar.rs", patch: band },
    { filename: "crates/ui/src/content/toolbar/band.rs", patch: helper },
  ]).state, "clean");
});

function addedSurface(code, whole = false) {
  const filename = "crates/ui/src/view.rs";
  const patch = code.split("\n").map((line) => "+" + line).join("\n");
  return uiSurface.analyzeFiles([whole ? { filename, content: code, status: "added" } : { filename, patch }]);
}

test("text children make a layout div visible", () => {
  for (const child of [
    "child(SharedString::from(lead))", "child(ui::SharedString::new(value))",
    "child(SharedString::new_static(FIELD_PLACEHOLDER))", "child(String::from(name))",
    "child(self.step.to_string())", "child(super::alert_title(&event).to_owned())",
    'child(format!("{count}"))', 'child("New")', 'child(r#"New"#)', "child(self.title.clone())",
    'child(label("New"))', "child(caption(p, detail))", 'child(progress.notes.join(" "))',
    "child(crate::i18n::shared(detail))", "child(crate::i18n::text(key))", "child(value.into())",
    "children([SharedString::from(lead)])", 'children(Some("New"))', 'children(vec!["New"])',
  ]) assert.deepEqual(addedSurface("div().truncate()." + child).signals, ["new_element"], child);
  for (const child of ["child(body)", "child(body.into())", "children(rows)", "child(measured(ANCHOR.to_owned()))", "child(div().child(body))"]) {
    assert.equal(addedSurface("let body = div();\ndiv().flex()." + child).state, "needs_approval", child);
  }
});

test("PillButton leading and trailing icons need approval", () => {
  for (const method of ["leading", "trailing"]) {
    assert.deepEqual(addedSurface(`.${method}(Icon::Search)`).signals, ["new_icon"]);
  }
});

test("icon values count in helpers, data and match results unless used as patterns or comparisons", () => {
  for (const code of [
    ".child(suggestion::glyph_box(Icon::Search, suggestion::ROW_ICON, p.text_secondary))",
    "Suggestion::Search { .. } => glyph_box(Icon::Search, side, ink),",
    'IconButton::new(\n    row_id("refresh", &folder.id),\n    Icon::Sync, p)',
    'glyph_button(view, format!("edit:{id}"), Icon::Pencil, title, action)',
    "list::empty_state(Icon::Search, title)", "symbol_icon(name.to_owned(), Icon::Link, side, ink)",
    "panel::icon_tile(crate::primitives::icons::Icon::Pin, color)", "svg(Icon::XMark.svg())",
    'MenuEntry::submenu("id", "Title", Some(Icon::Folder), items)',
    ".data(Icon::XMark.svg().as_bytes())", "IconTile::new(Icon::Link)", ".trailing_icon(Icon::Pin)",
    ".icon(if pinned { Icon::PinSlash } else { Icon::Pin })", ".option(name, Some(Icon::Link))",
    "glyph_layer(symbol, Icon::Link, color)", "toast_icon_frame(Icon::Link, ink)",
    "Mode::Pinned => Icon::Pin,", "Icon::Gear => Some(Icon::Settings),", "return Icon::Pin;", "map_icon(Icon::Pin)",
    ".child(Entry { glyph: Icon::Link })", "pick(if pinned { Icon::Pin } else { Icon::Link })",
    "let icon = Icon::Pin;", "let pair = (Icon::Pin, Icon::Gear);", "Entry { glyph: Icon::Link }",
    "self.trailing_icon = Some(Icon::ChevronRight);", 'sf("link", Icon::Link)', "icon_for(mode).unwrap_or(Icon::Laptop)",
  ]) assert.ok(addedSurface(code).signals.includes("new_icon"), code);
  for (const code of [
    "map(Icon::from_symbol)", "match icon { Icon::Pin => true, _ => false }",
    "if x == Icon::Pin {}", "if Icon::Gear != x {}", 'let text = "Icon::Gear";',
  ]) assert.equal(addedSurface(code).state, "clean", code);
});

test("cfg expressions with a production assignment preserve chrome in patches and source", () => {
  for (const cfg of [
    "any(test, unix)", 'any(test, target_os = "macos")', 'any(test, feature = "fixtures")', "not(test)",
    'any(test, all(feature = "a", not(feature = "b")))', 'not(all(test, unix))',
    'any(all(test, unix), all(not(test), windows))', 'any(test, feature = "a,b(c)")',
  ]) {
    const code = `#[cfg(${cfg})]\nfn draw() { div().rounded_full(); }`;
    for (const whole of [false, true]) assert.equal(addedSurface(code, whole).state, "needs_approval", cfg);
    assert.deepEqual([...uiSurface.inlineTestLines(code)], [], cfg);
  }
});

test("multiline cfg and hunk headers keep production alternatives visible", () => {
  for (const [op, expected] of [["all", "clean"], ["any", "needs_approval"]]) {
    const code = "#[cfg(" + op + "(\n    test,\n    unix,\n))]\nfn draw() { svg(); }";
    for (const whole of [false, true]) assert.equal(addedSurface(code, whole).state, expected);
    const patch = "@@ -8,1 +8,2 @@ #[cfg(" + op + "(test, unix))] mod tests {\n+svg()";
    assert.equal(uiSurface.analyzeFiles([{ filename: "crates/ui/src/view.rs", patch }]).state, expected);
  }
});

test("cfg exclusion never drops a production assignment of two independent flags", () => {
  const atoms = ["test", "unix", "feature", "not(test)", "not(unix)", "not(feature)"];
  const assignments = [[], ["unix"], ["feature"], ["unix", "feature"]];
  const value = (atom, flags) => atom.startsWith("not(") ? !flags.includes(atom.slice(4, -1)) : flags.includes(atom);
  for (const a of atoms) for (const b of atoms) for (const c of atoms) {
    const cfg = "all(any(" + a + ", " + b + "), " + c + ")";
    const production = assignments.some((flags) => (value(a, flags) || value(b, flags)) && value(c, flags));
    const excluded = addedSurface("#[cfg(" + cfg + ")]\nfn draw() { svg(); }").state === "clean";
    assert.equal(excluded, (a === "test" && b === "test") || c === "test", cfg);
    assert.ok(!production || !excluded, cfg);
  }
});

test("icon bindings count once per variant independently of subsequent references", () => {
  assert.deepEqual(addedSurface("let glyph = Icon::Gear;\nicon(glyph)").signals, ["new_icon"]);
  for (const expr of ["Icon::Gear", "match mode { Mode::Pinned => Icon::Pin, _ => Icon::Gear }"]) {
    const binding = "let selected = " + expr + ";\n";
    const count = expr.startsWith("match") ? 2 : 1;
    assert.equal(addedSurface(binding + "save(selected)").counts.new_icon.added, count);
    for (const render of ["icon(selected)", "suggestion::glyph_box(selected, side, color)", "button.leading(selected)"]) {
      assert.equal(addedSurface(binding + render).counts.new_icon.added, count, render);
    }
  }
});

test("visible div methods after balanced callback bodies still count", () => {
  const start = 'div().when(active, |this| { log!(")"); this.opacity(amount(0.5)) })';
  for (const end of ['.child("New")', ".bg(fill)"]) {
    assert.deepEqual(addedSurface(start + end).signals, ["new_element"]);
    assert.deepEqual(addedSurface("div().when(active, |this| { this.opacity(0.5) })" + end).signals, ["new_element"]);
  }
  assert.equal(addedSurface(start + ".size_full()").state, "needs_approval");
  assert.notEqual(addedSurface("div().when(active, |this| {").state, "clean");
});

test("renaming text bindings does not hide or reveal a div", () => {
  for (const id of ["message", "label", "arbitrary", "body"]) {
    for (const value of ['"New"', "SharedString::from(lead)", 'format!("{value}")']) {
      const code = "let " + id + " = " + value + ";\ndiv().child(" + id + ")";
      assert.deepEqual(addedSurface(code).signals, ["new_element"], code);
    }
    assert.equal(addedSurface("let " + id + " = div();\ndiv().child(" + id + ")").state, "needs_approval");
  }
  assert.notEqual(addedSurface("div().child(unknown)").state, "clean");
});

test("conditional paint and unfamiliar builders need sign-off", () => {
  for (const chain of [
    ".w(px(3.0)).h(px(18.0)).when(selected, |el| el.bg(fill))",
    ".when_some(color, |el, color| el.bg(color))", ".map(style)", ".custom_style()", ".custom::<Style>()",
    ".child(div()).when(selected, |el| el.bg(fill))",
  ]) assert.deepEqual(addedSurface("div()" + chain).signals, ["new_element"], chain);
});

test("match arms in icon calls and leading slots count even behind unknown helpers", () => {
  for (const code of [
    ".child(icon(match side { Side::Above => Icon::ArrowUp, Side::Below => Icon::ArrowDown }, ARROW, ink))",
    "button.leading(match mode { Mode::Pinned => Icon::Pin, _ => Icon::Gear })",
    "new_helper(Icon::Pin, Icon::Gear)",
  ]) assert.equal(addedSurface(code).counts.new_icon.added, 2, code);
});

test("removing paint from text cannot offset a new SVG", () => {
  const filename = "crates/ui/src/view.rs";
  const beforeContent = 'div().bg(fill).child("Old")';
  const content = 'div().child("Old"); svg()';
  for (const file of [{ patch: "-" + beforeContent + "\n+" + content }, { beforeContent, content }]) {
    assert.deepEqual(uiSurface.analyzeFiles([{ filename, ...file }]).signals, ["new_element"]);
  }
});

test("conditional children and shadowed bindings remain potentially visible", () => {
  for (const code of [
    'div().flex().child(if c { "A" } else { "B" })',
    'div().child(match m { Mode::A => "A", _ => "B" })',
    "fn a() { let body = div(); drop(body); }\nfn b(body: SharedString) -> impl IntoElement { div().child(body) }",
    'fn a() { let body = div(); drop(body); }\nfn b() { let body = "New"; div().child(body) }',
  ]) for (const whole of [false, true]) assert.deepEqual(addedSurface(code, whole).signals, ["new_element"], code);
});

function timedSource(source, expected, limit) {
  const start = performance.now();
  const result = runInNewContext("analyze()", { analyze: () => addedSurface(source, true) }, { timeout: 2000 });
  const elapsed = performance.now() - start;
  assert.ok(elapsed < limit, `analysis took ${elapsed} ms, budget ${limit} ms`);
  assert.equal(result.state, expected);
}

test("nested containers take linear work", () => {
  timedSource("div().child(".repeat(20000) + 'div().child("A")' + ")".repeat(20000), "needs_approval", 500);
});

test("semicolon-free source takes linear work", () => {
  timedSource("let a = ".repeat(50000), "clean", 500);
});

test("contradictory cfg terms take linear work", () => {
  const terms = Array.from({ length: 31 }, (_, i) => `all(f${i},not(f${i}))`);
  timedSource(`#[cfg(any(${terms.join(",")}))]\nfn draw() { svg(); }`, "needs_approval", 50);
});

test("deep cfg nesting uses an explicit stack", () => {
  const cfg = "all(".repeat(10000) + "test" + ")".repeat(10000);
  assert.equal(addedSurface(`#[cfg(${cfg})]\nfn draw() { svg(); }`).state, "clean");
});

test("only an unchanged returned list can move into a layout wrapper", () => {
  const filename = "crates/ui/src/settings/view.rs";
  const patch = "-    fields\n+    div()\n+        .flex_wrap()\n+        .max_w(px(WIDTH))\n+        .children(fields)\n }";
  assert.equal(uiSurface.analyzeFiles([{ filename, patch }]).state, "clean");
  for (const edit of [
    patch.replace("children(fields)", "children(message)"),
    patch.replace("flex_wrap()", "when(selected, |el| el.bg(fill))"),
    patch + "\n+svg()", patch.replace("max_w(px(WIDTH))", "bg(fill)"),
  ]) assert.equal(uiSurface.analyzeFiles([{ filename, patch: edit }]).state, "needs_approval", edit);
});

test("new menu states count unless the hunk already contains the menu or check", () => {
  const slot = ".when(self.checked, |this| { this.child(div().child(icon(Icon::Check, size, ink))) })";
  for (const code of [slot, 'MenuItem::new("compact", title).icon(Icon::TopStrip).checked(value)']) {
    assert.ok(addedSurface(code).signals.includes("new_icon"), code);
  }
  const patch = " this.child(icon(Icon::Check, size, ink))\n+" + slot.replace("div()", "div().bg(fill)");
  assert.equal(uiSurface.analyzeFiles([{ filename: "crates/ui/src/menu.rs", patch }]).state, "needs_approval");
});

test("uncertain test predicates retain production signals", () => {
  for (const cfg of ["not(not(test))", "any()", "any(test, all(unix, not(unix)))", "all(any(test, unix), not(unix))"]) {
    assert.equal(addedSurface("#[cfg(" + cfg + ")]\nfn draw() { svg(); }").state, "needs_approval", cfg);
  }
});

function checkBothSources(beforeContent, content, state, patch) {
  const filename = "crates/ui/src/view.rs";
  patch ??= [beforeContent && beforeContent.replace(/^/gm, "-"), content.replace(/^/gm, "+")].filter(Boolean).join("\n");
  for (const input of [{ patch }, { beforeContent, content }]) {
    assert.equal(uiSurface.analyzeFiles([{ filename, ...input }]).state, state, JSON.stringify(input));
  }
}

test("painted helpers and helpers accepting arbitrary children require approval", () => {
  for (const child of [
    'surface_popover("new-panel", false, 200.0, p)',
    'window_scroll_body("panel", 8.0, scroll, canvas, false, window, SharedString::new_static("New"))',
    "still(Some(last))", "div(model)", "helper(body)",
  ]) checkBothSources("", "div().child(" + child + ")", "needs_approval");
  checkBothSources("div().child(label)", 'div().child(label).child(surface_popover("more", false, 200., p))', "needs_approval");
  for (const call of ["svg()", "img(data)", "gradient_fill(color, rows)", 'IconButton::new("x", glyph, p)', 'PillButton::new("x", title, p)']) {
    checkBothSources(call, "div().child(" + call + ")", "clean");
  }
});

test("sizing, spacing and flex methods alone pass, and never hide what they wrap", () => {
  const layout = ["flex_1()", "flex_row()", "flex_grow()", "flex_shrink_0()", "p(px(4.0))", "p_2()", "pt(px(4.0))", "px_1p5()", "pb_4()",
    "m_auto()", "mt_neg_1()", "gap_x_2()", "gap_y(px(2.0))", "w_full()", "h_full()", "min_h_0()", "max_w_full()", "size(px(8.0))", "size_4()",
    "items_start()", "justify_between()", "content_center()", "self_end()", "top_0()", "bottom(px(1.0))", "w_1_2()"];
  for (const method of layout) {
    checkBothSources("div().flex()", "div().flex()." + method, "clean");
    checkBothSources("div().flex()." + method, "div().flex()." + method + ".child(label)", "needs_approval");
  }
  for (const method of ["top_bar()", "p_badge()", "flex_card()", "items(rows)", "size_label()", "text_color(ink)", "opacity(0.5)"]) {
    checkBothSources("div().flex()", "div().flex()." + method, "needs_approval");
  }
});

test("div IDs are metadata and cannot mask visible children", () => {
  const wrapper = 'div().id("wrapper").size_full()';
  checkBothSources(wrapper, wrapper + '.child("New")', "needs_approval");
  checkBothSources("div().size_full()", wrapper, "clean");
  checkBothSources("", wrapper + ".bg(fill)", "needs_approval");
});

test("matches patterns exclude icons only between the outer comma and guard", () => {
  const patch = "@@ -1 +1 @@\n+matches!(x, Icon::Pin |\n@@ -40 +40 @@\n+draw(Icon::Gear)";
  checkBothSources("", "matches!(x, Icon::Pin | Icon::Link); draw(Icon::Gear)", "needs_approval", patch);
  for (const pattern of ["Icon::SpeakerSlash", "Icon::Pin | Icon::Gear", "Some((Icon::Pin, Icon::Gear))"]) {
    checkBothSources("", "let muted = matches!(get(a, b), " + pattern + ");", "clean");
  }
  for (const code of [
    "matches!((a, Icon::Pin), (_, Icon::Gear))", "matches!([a, Icon::Pin], [_, Icon::Gear])",
    "matches!(x, Icon::Pin if check(Icon::Gear))", "matches!(x, Icon::Pin); draw(Icon::Gear)",
    "matches!(x, Icon::Pin if matches!(y, Icon::Gear) && check(Icon::Link))",
    "matches!(matches!(x, Icon::Pin), true); draw(Icon::Gear)",
  ]) for (const whole of [false, true]) assert.equal(addedSurface(code, whole).counts.new_icon.added, 1, code);
});

test("multiline Rust strings preserve following code and incomplete fragments stay conservative", () => {
  checkBothSources("", 'let s = "first\nsecond"; div().child("New");\nlet broken = "unfinished', "needs_approval");
  for (const literal of ['"first\nsecond"', '"first\\\nsecond"', 'r"first\nsecond"', 'r##"first " Icon::Pin "#\nsecond"##']) {
    checkBothSources("", 'let s = ' + literal + '; div().child("New")', "needs_approval");
    checkBothSources("", 'let s = ' + literal + ';', "clean");
  }
  for (const start of ['"first', 'r###"first']) {
    checkBothSources("", start + '\ndiv().child("New")', "needs_approval");
    checkBothSources("", start + '\ndiv().child(label)', "needs_approval");
  }
});

test("unchanged checks cannot erase additional check slots", () => {
  const direct = "this.child(icon(Icon::Check, size, ink))";
  const old = "fn old() { " + direct + " }";
  const slot = ".when(self.checked, |this| { this.child(div().child(icon(Icon::Check, size, ink))) })";
  const added = "fn new() { div()" + slot + " }";
  checkBothSources(old, old + "\n" + added, "needs_approval", " " + old + "\n+" + added);
  checkBothSources(direct, slot, "clean");
  checkBothSources(direct, slot + "\n" + slot, "needs_approval");
  checkBothSources(old + "\n" + slot, slot + "\nsvg()", "needs_approval");
  const column = "let check_in_slot = self.checked && !self.check_column;";
  const trailing = "let trailing_check = self.check_slot == CheckSlot::Trailing;";
  const placed = ".when(trailing_check, |this| { this.child(div()" + slot + ") })";
  checkBothSources(column, trailing + placed, "needs_approval");
  checkBothSources(column, trailing + placed + placed, "needs_approval");
  checkBothSources(column, column + trailing + placed, "needs_approval");
  checkBothSources(column, trailing + added, "needs_approval");
});

test("each unchanged returned list can acquire a wrapper in the same source", () => {
  const before = (fn) => "fn " + fn + "() {\n    fields\n}";
  const after = (fn) => before(fn).replace("fields", "div()\n        .flex_wrap()\n        .max_w(px(WIDTH))\n        .children(fields)");
  const hunk = (fn, n) => "@@ -" + n + ",3 +" + n + ",6 @@\n fn " + fn + "() {\n-    fields\n+    div()\n+        .flex_wrap()\n+        .max_w(px(WIDTH))\n+        .children(fields)\n }";
  const from = before("a") + "\n" + before("b");
  const to = after("a") + "\n" + after("b");
  checkBothSources(from, to, "clean", hunk("a", 1) + "\n" + hunk("b", 20));
  checkBothSources(from, to, "clean");
  checkBothSources(from, after("a") + "\n" + after("b").replace("fields", "other"), "needs_approval");
  checkBothSources(from, to + "\nsvg()", "needs_approval");
});

test("long multiline and unterminated literals take linear work", () => {
  timedSource('let s = r##"' + 'Icon::Pin "#\n'.repeat(20000) + '"##;', "clean", 500);
  timedSource('let s = "' + "word\n".repeat(50000) + 'div().child(label)', "needs_approval", 500);
  timedSource('r###"fragment\n'.repeat(20000) + 'div().child(label)', "needs_approval", 500);
});

test("escaped quotes without a closing quote take linear work", () => {
  timedSource('\\"'.repeat(240000), "clean", 500);
});

test("quotes inside block comments cannot hide intervening chrome", () => {
  for (const comment of ['/* " */', "/* x */", '/* /* nested */ " */', '// "']) {
    checkBothSources("", comment + "\ndiv().rounded_full()\n" + comment, "needs_approval");
  }
  checkBothSources("", "/* /* nested */ Icon::Gear */", "clean");
  for (const literal of ['br##"/* " Icon::Pin */"##', 'b"// Icon::Pin"', "'\"'", "b'\"'", "'🦀'", "'\\''", "b'\\x22'", "'\\u{22}'"]) {
    checkBothSources("", "fn f<'a>(s: &'a str) { let c = " + literal + "; draw(Icon::Gear); }", "needs_approval");
    checkBothSources("", "let c = " + literal + ";", "clean");
  }
  checkBothSources("", "/* incomplete\ndiv().rounded_full()", "needs_approval");
});

test("all matches delimiters isolate patterns from values and guards", () => {
  for (const [open, close] of ["[]", "{}", "()"]) {
    const macro = (body) => "matches!" + open + body + close;
    checkBothSources("", macro("x, Icon::Pin"), "clean");
    for (const code of [macro("draw(Icon::Gear), Icon::Pin"), macro("x, Icon::Pin if draw(Icon::Gear)"), macro("x, Icon::Pin") + "; draw(Icon::Gear)"]) {
      for (const whole of [false, true]) assert.equal(addedSurface(code, whole).counts.new_icon.added, 1, code);
    }
  }
});

test("generic argument commas stay in the matches scrutinee", () => {
  for (const types of ["u8, u16", "Map<A, B>, Vec<C>", "fn() -> A, B", "A, [u8; 2]"]) {
    checkBothSources("", "matches!(make::<" + types + ">(Icon::Gear), Some(_))", "needs_approval");
    checkBothSources("", "matches![make::<" + types + ">(x), Some(Icon::Gear)]", "clean");
  }
  checkBothSources("", "matches!(a < b, Icon::Gear)", "clean");
  checkBothSources("", "matches!(<Map<A, B> as Trait>::make(Icon::Gear), Some(_))", "needs_approval");
});

test("returned lists still match after inserted lines within their function", () => {
  const old = "fn a() {\n    fields\n}";
  const wrapped = "fn a() {\n    let extra = 1;\n    div()\n        .flex_wrap()\n        .children(fields)\n}";
  checkBothSources(old, wrapped, "clean");
  checkBothSources(old, wrapped.replace("fn a", "fn b"), "needs_approval");
  checkBothSources(old, old + "\n" + wrapped.replace("fn a", "fn b"), "needs_approval");
  checkBothSources(old, wrapped.replace("fields", "other"), "needs_approval");
});

test("an unchanged list wrapper cannot cancel a new element", () => {
  const before = [
    "fn render() {", "    let fields = match ready {", "        true => {", "            fields", "        }", "        false => fallback,",
    "    };", "    div()", "        .children(fields)", "}",
  ].join("\n");
  checkBothSources(before, before + "\nfn icon() { svg() }", "needs_approval");
});

test("returned lists cannot move between same-named methods", () => {
  const render = (owner, body) => ["impl " + owner + " {", "    fn render(&self) {", ...body, "    }", "}"].join("\n");
  const a = render("A", ['        let fields = div().child("Existing");', "        fields"]);
  const b = render("B", ["        div()"]);
  const wrapped = render("B", ['        let fields = ["New"];', "        div()", "            .children(fields)"]);
  const before = a + "\n" + b;
  const after = a.replace("Existing", "Updated") + "\n" + wrapped;
  const patch = [
    "@@ -1,11 +1,13 @@", " impl A {", "     fn render(&self) {",
    '-        let fields = div().child("Existing");', '+        let fields = div().child("Updated");',
    "         fields", "     }", " }", " impl B {", "     fn render(&self) {",
    '+        let fields = ["New"];', "         div()", "+            .children(fields)", "     }", " }",
  ].join("\n");
  checkBothSources(before, after, "needs_approval", patch);
  checkBothSources(render("A", ["        fields"]), wrapped, "needs_approval");
});

test("renaming a check declaration alone cannot offset the first rendered check", () => {
  const column = "let check_in_slot = self.checked && !self.check_column;";
  const trailing = "let trailing_check = self.check_slot == CheckSlot::Trailing;";
  const placed = ".when(trailing_check, |this| { this.child(div().when(self.checked, |this| { this.child(div().child(icon(Icon::Check, size, ink))) })) })";
  const old = column + '\nsave(check_in_slot);\ndiv().child("Existing")';
  const next = trailing + '\nsave(trailing_check);\ndiv().child("Existing")' + placed;
  checkBothSources(old, next, "needs_approval");
  const check = ".when(check_in_slot && has_glyph, |this| { this.child(icon(Icon::Check, size, ink)) })";
  const inline = "let check_in_slot = self.checked && self.check_slot == CheckSlot::Inline;";
  checkBothSources(column + check, trailing + placed, "clean");
  checkBothSources(column + check, trailing + placed + "; draw(Icon::Gear)", "needs_approval");
  checkBothSources(column + check, trailing + inline + placed + check, "clean");
  checkBothSources(column + check, trailing + inline + placed + check + placed, "needs_approval");
  checkBothSources(column + check, trailing + placed + check, "needs_approval");
});
