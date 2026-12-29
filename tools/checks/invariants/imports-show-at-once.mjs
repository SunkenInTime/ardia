import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, matches, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const app = "crates/app/src";
const writes = /\.history\(\)\s*\.import\(|\.passwords\(\)\s*\.add\(|\.autofill\(\)\s*\.import\(/;

export function hidden(jobs, loop, landed) {
  const kinds = [...matches(jobs, /\bdefer\(\s*"(\w+)"/g), ...matches(jobs, /^\s*\(?"(\w+)",\s*profile\./gm)];
  const named = matches(functionBody(landed, "show_imported") ?? "", /"(\w+)"(?=\s*(?:\||=>))/g);
  const shown = /Ok\(writes\) => writes\.await,(?:(?!cancel\.load)[\s\S])*?\.show_imported\(&job\.profile, kind\)/.test(loop);
  return { kinds: [...new Set(kinds)], unnamed: kinds.filter((kind) => !named.includes(kind)), shown };
}

test("everything an import brings shows without a restart (#17961)", () => {
  const source = (name) => production(read(`${app}/import_run/${name}.rs`));
  const found = hidden(source("apply/profile"), source("apply/finish"), source("landed"));
  for (const kind of ["bookmarks", "history", "passwords", "cookies", "cards", "autofill"]) assert.ok(found.kinds.includes(kind), `the check no longer sees ${kind}`);
  assert.deepEqual(found.unnamed, [], "say in import_run/landed.rs what has to be read again once this kind is imported");
  assert.ok(found.shown, "call show_imported as soon as a kind's writes end, before looking at cancel: what landed has to show");
  const writers = rust(app).filter((path) => writes.test(production(read(path))));
  assert.deepEqual(writers.sort(), [`${app}/import_run/services.rs`, `${app}/settings_services.rs`], "write imported data through import_run/services.rs, whose jobs show it afterwards, or through a Settings call, which reads its own list again");
});

test("the import rule sees a kind nobody reads again and a missing or late call", () => {
  const jobs = 'defer(\n  "history", false, work);\nfor (kind, found) in [(\n  "cards",\n  profile.cards), \n("autofill", profile.autofill)] { defer(kind, false, work); }';
  const landed = 'fn show_imported(&self) { match kind { "history" => a(), "cards" | "autofill" => {} other => log() } }';
  const loop = "Ok(writes) => writes.await, }; coordinator.show_imported(&job.profile, kind);";
  assert.deepEqual(hidden(jobs, loop, landed), { kinds: ["history", "cards", "autofill"], unnamed: [], shown: true });
  assert.deepEqual(hidden(jobs, loop, landed.replace('"cards" | ', "")).unnamed, ["cards"]);
  assert.equal(hidden(jobs, loop.replace("show_imported", "other"), landed).shown, false);
  assert.equal(hidden(jobs, loop.replace("};", "}; if cancel.load(a) { return; }"), landed).shown, false);
});
