import { expect, setDefaultTimeout, test } from "bun:test";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { PROGRAM } from "./m3/daemon-helpers.ts";
import { browserPath, Rig } from "./old-calls/rig.ts";

setDefaultTimeout(120_000);

const STARVED_ON_MAC = 4;

test("every Chrome a test starts keeps its background tabs at normal priority", () => {
  const started: string[] = [];
  const without: string[] = [];
  for (const file of fs.readdirSync(import.meta.dirname, { recursive: true, encoding: "utf8" }).filter((name) => name.endsWith(".ts"))) {
    const source = fs.readFileSync(path.join(import.meta.dirname, file), "utf8");
    for (const found of source.matchAll(/"--headless(?:=\w+)?",\s*("[^"]*")?/gu)) {
      started.push(file);
      if (found[1] !== '"--disable-renderer-backgrounding"') without.push(file);
    }
  }
  expect(started).toContain(path.join("old-calls", "rig.ts"));
  expect(without).toEqual([]);
});

const chrome = browserPath();

test.skipIf(process.platform !== "darwin" || chrome === undefined)("macOS doesn't starve a tab the command opens in the background", async () => {
  const rig = await Rig.open(chrome as string);
  const place = await rig.place("priority", "plain");
  const argv = (...words: string[]) => ["browse", "--port", String(place.port), "--session", "priority", ...words];
  try {
    expect(await rig.run(PROGRAM, argv("open", `${rig.siteUrl}/plain`), place)).toMatchObject({ exit: 0, err: "" });
    const rows = spawnSync("ps", ["-Aeo", "pri=,command="], { encoding: "utf8", timeout: 10_000 }).stdout.split("\n");
    const tabs = rows.filter((row) => row.includes("--type=renderer") && row.includes(path.basename(place.cwd))).map((row) => Number.parseInt(row, 10));
    expect(tabs.length).toBeGreaterThan(0);
    expect(Math.min(...tabs)).toBeGreaterThan(STARVED_ON_MAC);
  } finally {
    await rig.run(PROGRAM, argv("close"), place).catch(() => undefined);
    await place.done();
    rig.close();
  }
});
