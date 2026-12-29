import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { inflateRawSync } from "node:zlib";

const converter = fileURLToPath(new URL("../../../crates/ardia-app/resources/ubol-webkit.py", import.meta.url));

test("WebKit limits the X startup and Hotstar watch history exceptions to first-party requests in EasyPrivacy", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ubol-webkit-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const lists = ["easyprivacy", "easylist"];
  const paths = ["x.com/i/api/1.1/graphql/app_context.json", "x.com/1.1/graphql/app_context.json"];
  const rules = paths.map((path) => ({ action: { type: "block" }, condition: { urlFilter: "||" + path }, priority: 10 }));
  mkdirSync(join(dir, "rulesets/main"), { recursive: true });
  mkdirSync(join(dir, "js/scripting"), { recursive: true });
  writeFileSync(join(dir, "js/scripting/css-procedural-api.js"), "");
  writeFileSync(join(dir, "rulesets/ruleset-details.json"), JSON.stringify(lists.map((id) => ({ id }))));
  for (const id of lists) writeFileSync(join(dir, "rulesets/main", id + ".json"), JSON.stringify(rules));
  const convert = () => execFileSync(process.platform === "win32" ? "python" : "python3", ["-I", converter, dir, join(dir, "out"), "test"]);
  const readRules = (id) => inflateRawSync(readFileSync(join(dir, "out", id + ".rules"))).toString().trim().split("\n");
  convert();
  for (const id of lists) {
    const lines = readRules(id);
    const allowed = lines.filter((line) => line.startsWith("a")).map((line) => JSON.parse(line.split("\t")[1]));
    assert.equal(lines.filter((line) => line.startsWith("b")).length, 2);
    assert.equal(allowed.length, id === "easyprivacy" ? 5 : 0);
    if (id !== "easyprivacy") continue;
    const [hotstar] = allowed.splice(allowed.findIndex(({ trigger }) => trigger["url-filter"].includes("hotstar")), 1);
    assert.equal(hotstar.action.type, "ignore-previous-rules");
    assert.deepEqual(hotstar.trigger["load-type"], ["first-party"]);
    const watchHistory = new RegExp(hotstar.trigger["url-filter"]);
    assert.ok(watchHistory.test("https://bifrost-api.hotstar.com/v2/heartbeat"));
    assert.ok(!watchHistory.test("https://logs.hotstar.com/event") && !watchHistory.test("https://www.hotstar.com/v1/track"));
    for (const { trigger, action } of allowed) {
      assert.equal(action.type, "ignore-previous-rules");
      assert.deepEqual(trigger["load-type"], ["first-party"]);
      assert.deepEqual(trigger["resource-type"], ["fetch"]);
    }
    for (const path of paths) {
      const matches = (url) => allowed.some(({ trigger }) => new RegExp(trigger["url-filter"]).test("https://" + url));
      assert.ok(matches(path) && matches(path + "?variables=1"));
      assert.ok(!matches(path + "/extra") && !matches(path.replace("app_context", "error_log")));
    }
  }
  for (const rule of rules) rule.condition.resourceTypes = ["object"];
  writeFileSync(join(dir, "rulesets/main/easyprivacy.json"), JSON.stringify(rules));
  convert();
  assert.deepEqual(readRules("easyprivacy").map((line) => line[0]), ["b", "b", "a"]);
});
