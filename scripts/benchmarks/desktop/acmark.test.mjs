import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const marker = join(here, "acmark.m");
const layers = join(here, "acmark-layers.m");

test("a window's first shown frame is marked once, however it is shown", { skip: process.platform !== "darwin" && "needs macOS" }, async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "acmark-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const contents = join(dir, "Layers.app/Contents"), app = join(contents, "MacOS/Layers"), library = join(dir, "acmark.dylib");
  mkdirSync(dirname(app), { recursive: true });
  writeFileSync(join(contents, "Info.plist"), `<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.ardia.bench.layers</string><key>CFBundleExecutable</key><string>Layers</string><key>LSUIElement</key><true/></dict></plist>`);
  const frameworks = ["AppKit", "ApplicationServices", "QuartzCore", "Metal"].flatMap((name) => ["-framework", name]);
  execFileSync("clang", ["-dynamiclib", "-fobjc-arc", ...frameworks, marker, "-o", library]);
  execFileSync("clang", ["-fobjc-arc", ...frameworks, "-framework", "IOSurface", layers, "-o", app]);
  const launch = (way, data, background) => {
    const env = { ...process.env, ARDIA_DATA_DIR: data, AC_MARK_METAL: "1", DYLD_INSERT_LIBRARIES: library };
    if (background === undefined) delete env.ARDIA_BACKGROUND;
    else env.ARDIA_BACKGROUND = background;
    const run = spawnSync(app, [way], { encoding: "utf8", timeout: 30_000, env });
    assert.equal(run.status, 0, `${way}: ${run.stderr}`);
    return run.stdout.trim();
  };
  await t.test("only hidden benchmarks start with activation prohibited, even before the app sets its own policy", () => {
    assert.equal(launch("policy", dir), "accessory");
    assert.equal(launch("policy", dir, "0"), "accessory");
    assert.equal(launch("policy", dir, "1"), "prohibited");
  });
  const shown = (way) => {
    const data = join(dir, way);
    mkdirSync(data);
    const window = +launch(way, data, "1");
    assert.ok(window > 0, `${way}: its window has no number`);
    const file = join(data, "bench-marks.jsonl");
    assert.ok(existsSync(file), `${way}: the marker wasn't loaded`);
    const marks = readFileSync(file, "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line));
    return { window, marks: marks.filter((m) => m.content || m.committed) };
  };
  for (const way of ["surface", "surface-off-main", "drawable"]) {
    await t.test(`${way} is marked`, () => {
      const { window, marks } = shown(way);
      assert.deepEqual(marks.map((m) => [Object.keys(m)[0], m.window]), [["content", window], ["committed", window]]);
      assert.ok(marks[1].committed >= marks[0].content);
    });
  }
  for (const way of ["picture", "other-layer"]) await t.test(`${way} is not the interface`, () => assert.deepEqual(shown(way).marks, []));
});
