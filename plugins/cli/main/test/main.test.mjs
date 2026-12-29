import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { fileURLToPath } from "node:url";

const distEntry = fileURLToPath(new URL("../dist/main.js", import.meta.url));
const manifest = JSON.parse(readFileSync(new URL("../../plugin.json", import.meta.url), "utf8"));

const linked = { state: "linked", linked: ["ardia"], failed: [], binDir: "/Users/someone/.local/bin" };
const failed = {
  state: "failed",
  linked: [],
  failed: [{ name: "ardia", reason: "~/.local/bin/ardia is someone else's; remove it to use this one" }],
  binDir: "/Users/someone/.local/bin",
};
const linking = { state: "linking", linked: [], failed: [], binDir: null };
const none = { state: "none", linked: [], failed: [], binDir: null };

let mockStatus = linked;
let relinkCalls = 0;

globalThis.__cliTestHost = {
  status: async () => mockStatus,
  relink: async () => {
    relinkCalls += 1;
    mockStatus = linked;
    return mockStatus;
  },
};

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "ardia/programs") {
      return { url: "data:text/javascript,export const status = () => globalThis.__cliTestHost.status(); export const relink = () => globalThis.__cliTestHost.relink();", shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});

const built = await import(new URL("../dist/main.js", import.meta.url).href);

describe("manifest v3", () => {
  test("declares manifest 3 with official metadata and programs capability", () => {
    assert.equal(manifest.manifest, 3);
    assert.equal(manifest.id, "cli");
    assert.equal(manifest.name, "Command Line");
    assert.equal(manifest.official, true);
    assert.equal(manifest.alwaysOn, true);
    assert.equal(manifest.main, "dist/main.js");
    assert.deepEqual(manifest.capabilities, { programs: true });
    assert.equal(manifest.contributes.programs.length, 1);
    assert.equal(manifest.contributes.programs[0].name, "ardia");
    assert.equal(manifest.contributes.programs[0].claim, true);
    assert.ok(manifest.telemetry.items.every((item) => Buffer.byteLength(item, "utf8") <= 800));
  });

  test("dist/main.js imports ardia/programs cleanly as ESM", () => {
    const source = readFileSync(distEntry, "utf8");
    assert.match(source, /["']ardia\/programs["']/);
    assert.equal(typeof built.activate, "function");
    built.activate();
  });
});

describe("Command Line status helpers", () => {
  test("linked state reports PATH location and suppresses retry", async () => {
    mockStatus = linked;
    const current = await built.readStatus();
    assert.equal(built.isLinked(current), true);
    assert.equal(built.canRetry(current), false);
    const md = built.statusMarkdown(current);
    assert.match(md, /`ardia` is on your PATH/);
    assert.match(md, /\/Users\/someone\/\.local\/bin\/ardia/);
    assert.ok(md.includes(manifest.contributes.programs[0].example));
    assert.match(md, /skills status/);
    assert.deepEqual(
      built.statusMetadata(current).map((item) => [item.label, item.text]),
      [
        ["Command", "ardia"],
        ["Status", "Linked"],
        ["Location", "/Users/someone/.local/bin/ardia"],
        ["Try", "ardia browse script --close -e \"return await withTab('https://example.com', p => p.title())\""],
      ],
    );
  });

  test("failed state explains the refusal and relink recovers", async () => {
    mockStatus = failed;
    relinkCalls = 0;
    const before = await built.readStatus();
    assert.equal(built.isLinked(before), false);
    assert.equal(built.canRetry(before), true);
    assert.match(built.statusMarkdown(before), /someone else's/);
    const after = await built.retryLink();
    assert.equal(relinkCalls, 1);
    assert.equal(built.isLinked(after), true);
  });

  test("linking and unlinked states format clearly", () => {
    assert.equal(built.canRetry(linking), false);
    assert.match(built.statusMarkdown(linking), /Putting `ardia` on your PATH/);
    assert.equal(built.canRetry(none), true);
    assert.match(built.statusMarkdown(none), /isn't on your PATH yet/);
    assert.match(built.statusMarkdown(failed, "still blocked"), /Try Again didn't work/);
  });
});
