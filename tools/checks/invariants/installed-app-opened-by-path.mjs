import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("a remembered web app is checked before it is opened by its path, and a short scan merges with the current list (#17621)", () => {
  const source = production(read(`${app}/installed_apps.rs`));
  assert.match(functionBody(source, "open_installed_app") ?? "", /open_if_the_same\(app, url, \|path\| self\.open_file_path_or\(path, failed\)\)/, "an app is opened by its path only after the check");
  assert.match(functionBody(source, "open_if_the_same") ?? "", /if !shims::is_still\(app, url\) \{[\s\S]*return false;[\s\S]*open\(/, "another app may have taken its place");
  const commit = functionBody(production(read(`${app}/installed_apps/shims.rs`)), "commit") ?? "";
  assert.match(commit, /CACHE\.with\(\|cache\| \{[\s\S]*reading\.keep_unchecked\(&cache\.apps\)/, "an older copy of the list could bring back an app that another scan has forgotten");
});
