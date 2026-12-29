import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const SHIM = "crates/app/swift/translate";
const HARMLESS = /try\?\s+(?:JSONSerialization\.(?:data|jsonObject)\(|await Task\.sleep\()/g;
const dropped = (source) => source.split("\n").filter((line) => /\btry\?/.test(line.replace(HARMLESS, ""))).map((line) => line.trim());

test("the Mac's translation shim never drops an error, so a failed translation can say why (#19044)", () => {
  assert.equal(dropped("guard let t = try? await run(a, { try await $0.translate(b) }) else { return nil }").length, 1);
  assert.deepEqual(dropped("try? await Task.sleep(for: .seconds(1))\nlet d = try? JSONSerialization.data(withJSONObject: v)"), []);
  assert.equal(dropped("let d = try? JSONSerialization.data(withJSONObject: v); let t = try? await run(a)").length, 1);
  const files = readdirSync(join(root, SHIM)).filter((name) => name.endsWith(".swift"));
  assert.ok(files.includes("TranslationSessions.swift"));
  assert.deepEqual(files.flatMap((name) => dropped(read(`${SHIM}/${name}`)).map((line) => `${name}: ${line}`)), [], "note the error with answer(...) or pass it on, instead of try?");
});
