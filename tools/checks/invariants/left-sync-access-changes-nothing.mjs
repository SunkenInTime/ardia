import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

const sync = "crates/sync/src";
const bodyOf = (path, name) => functionBody(production(read(`${sync}/${path}`)), name) ?? assert.fail(`${path} has no function ${name}: name the one that does its work now`);

const ungated = (body, change) => {
  let from = 0;
  let outside = "";
  for (const { index } of body.matchAll(/\baccess\s*\.change\(/g)) {
    outside += body.slice(from, index);
    let at = body.indexOf("(", index);
    for (let depth = 0; at < body.length; at++) {
      if (body[at] === "(") depth++;
      if (body[at] === ")" && --depth === 0) break;
    }
    from = at + 1;
  }
  return (outside + body.slice(from)).match(change)?.[0];
};

test("a change to the sync folder asks whether its sync still waits (#16366)", () => {
  assert.equal(ungated("{ access.change(|| remove_file(a)); remove_file(b) }", /remove_file\(\w\)/), "remove_file(b)");
  assert.equal(ungated("{ access.change(|| remove_file(a(b))) }", /remove_file/), undefined);
  const unix = /std::fs::(?:rename|remove_file|create_dir|write)\(/;
  const windows = /\.(?:create_folder|delete_regular|replace|write_atomic)\(/;
  for (const [path, name, change] of [
    ["vault/unix.rs", "write_local", unix],
    ["vault/unix.rs", "remove_local_files", unix],
    ["vault/windows.rs", "write_local", windows],
    ["vault/windows.rs", "remove_local_files", windows],
    ["vault/changes.rs", "remove_from_drive", /drive\.delete\(/],
    ["drive.rs", "create", /Method::POST/],
  ]) assert.equal(ungated(bodyOf(path, name), change), undefined, `${path}: ${name} changes the folder outside access.change, so it can still land after a quit gave up on it`);
});

test("sync's folder thread hands its access to every change (#16366)", () => {
  const folder = production(read(`${sync}/sync_folder.rs`));
  assert.match(functionBody(folder, "unless_quitting") ?? "", /going\.leave\(\)[\s\S]*return None/, "giving up on the folder has to end its access");
  assert.doesNotMatch(folder, /\bvault\.(?:write|remove|write_with_id|remove_files|delete_chain|create_chain)\(/, "use write_while or remove_while with the access");
});
