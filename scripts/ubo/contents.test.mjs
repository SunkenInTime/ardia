import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { writeInstalledStamp } from "./fixture.mjs";

const script = fileURLToPath(new URL("../../crates/ardia-app/resources/ubo.sh", import.meta.url));
const unixTest = (name, run) => test(name, { skip: process.platform === "win32" && "the stand-in curl is a shell script" }, run);

function vendorFolder(t) {
  const dir = mkdtempSync(join(tmpdir(), "ubo-contents-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const ubo = join(dir, "vendor/ubo");
  mkdirSync(join(ubo, "ext/js"), { recursive: true });
  writeFileSync(join(ubo, "ext/manifest.json"), "{}");
  writeFileSync(join(ubo, "ext/js/start.js"), "start()");
  const bin = join(dir, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "curl"), "#!/bin/sh\necho asked for a new copy >&2\nexit 22\n");
  chmodSync(join(bin, "curl"), 0o755);
  const run = () => spawnSync("bash", [script], { encoding: "utf8", env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, UBO_LOCKED: "1", UBO_VENDOR_DIR: join(dir, "vendor") } });
  return { ubo, run };
}

const record = (ubo) => writeInstalledStamp(ubo);
const keeps = (run, why) => assert.equal(run().status, 0, why);
const refuses = (run, why) => {
  const result = run();
  assert.notEqual(result.status, 0, why);
  assert.match(result.stderr, /asked for a new copy/, why);
};

unixTest("an unchanged uBlock Origin folder is used again, also after the seed step added to it", (t) => {
  const { ubo, run } = vendorFolder(t);
  record(ubo);
  keeps(run, "unchanged");
  mkdirSync(join(ubo, "ext/ardia-seed"));
  writeFileSync(join(ubo, "ext/ardia-seed/storage.json"), "{}");
  keeps(run, "seeded");
  cpSync(join(ubo, "ext"), join(ubo, "moved"), { recursive: true });
  rmSync(join(ubo, "ext"), { recursive: true });
  cpSync(join(ubo, "moved"), join(ubo, "ext"), { recursive: true });
  keeps(run, "copied from another machine");
});

unixTest("a uBlock Origin folder that changed in any way is unpacked again", (t) => {
  const changes = {
    "an edited file": (ext) => writeFileSync(join(ext, "js/start.js"), "other()"),
    "an added file": (ext) => writeFileSync(join(ext, "js/more.js"), ""),
    "a missing file": (ext) => rmSync(join(ext, "js/start.js")),
    "a renamed file": (ext) => { rmSync(join(ext, "js/start.js")); writeFileSync(join(ext, "js/begin.js"), "start()"); },
    "a link": (ext) => symlinkSync("start.js", join(ext, "js/link.js")),
    "a seed folder below the top": (ext) => { mkdirSync(join(ext, "js/ardia-seed")); writeFileSync(join(ext, "js/ardia-seed/a.js"), ""); },
    "no folder": (ext) => rmSync(ext, { recursive: true }),
  };
  for (const [why, change] of Object.entries(changes)) {
    const { ubo, run } = vendorFolder(t);
    record(ubo);
    change(join(ubo, "ext"));
    refuses(run, why);
  }
});

unixTest("a stamp from before contents were recorded isn't trusted", (t) => {
  const { ubo, run } = vendorFolder(t);
  record(ubo);
  const [version] = readFileSync(join(ubo, ".version"), "utf8").split(" ");
  writeFileSync(join(ubo, ".version"), `${version}\n`);
  refuses(run, "old stamp");
  assert.ok(existsSync(join(ubo, "ext/manifest.json")), "the old copy stays until a new one is ready");
});
