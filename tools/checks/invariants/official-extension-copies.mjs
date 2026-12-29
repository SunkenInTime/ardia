import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, maskLiterals, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const plugins = `${app}/plugins/v3`;
const code = (path) => maskLiterals(production(read(path)));

test("a bundled extension is compared with the checked files before anything else touches its copy (#17619)", () => {
  const stage = functionBody(code(`${plugins}/pillars.rs`), "stage_all");
  const prepare = stage.slice(stage.indexOf("staging::stage_prepared("));
  const compared = prepare.indexOf("is_what_was_copied(&decl.stored_as, next)");
  assert.ok(compared > 0, "the copy is compared, not the folder it came from");
  for (const step of ["extension_access::permissions(", "bridge_shim::inject(", "extensions::vet("]) {
    assert.ok(prepare.indexOf(step) > compared, `${step} runs after the comparison`);
  }
});

test("a plugin's folder is copied in one place, and every start of an official plugin keeps what its check saw", () => {
  const copies = rust(plugins).filter((path) => !/tests?\.rs$|\/staging\.rs$/.test(path) && /\b(?:staging::stage|stage_prepared)\s*\(/.test(code(path)));
  assert.deepEqual(copies, [`${plugins}/pillars.rs`]);
  const check = functionBody(code(`${plugins}/manager_catalog.rs`), "runtime_manifest");
  assert.match(check, /official::verified_copy\([\s\S]*loaded\.passed_its_check\(&pinned\);[\s\S]*Ok\(\(manifest, /);
  assert.match(functionBody(code(`${plugins}/hot_reload/mod.rs`), "missed"), /if started\.official \{\s*changed\.extend\(loaded\.changed_since_its_check\(dir\)\);/);
});
