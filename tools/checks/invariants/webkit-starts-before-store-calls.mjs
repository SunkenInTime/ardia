import assert from "node:assert/strict";
import { test } from "node:test";
import { files, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

const removal = "crates/webkit/src/page/macos/configuration/removal.rs";
const storeCall = /\b(?:fetchAllDataStoreIdentifiers|removeDataStoreForIdentifier)/;

test("WebKit has started before the app lists or removes its stores, which crashes otherwise (#13527)", () => {
  const sources = ["crates/webkit/src", "crates/app/src"].flatMap((folder) => files(folder, (path) => path.endsWith(".rs")));
  assert.deepEqual(sources.filter((path) => storeCall.test(production(read(path)))), [removal], "remove stores through page::remove_stores");
  const code = production(read(removal));
  const body = functionBody(code, "remove_stores") ?? "";
  const started = body.indexOf("start_webkit_before_store_calls(");
  assert.ok(started > 0 && started < body.search(storeCall), "start WebKit before the first call");
  assert.match(functionBody(code, "start_webkit_before_store_calls") ?? "", /WKWebViewConfiguration::new/);
});
