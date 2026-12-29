import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const DEFAULT_MONITOR = "1280x1024";
const NO_WINDOW_IS_PLACED = ["scripts/build/linux/smoke.test.mjs"];
const screens = (text) => [...text.matchAll(/-screen["', ]+\d+["', ]+(\d+x\d+)x\d+((?:(?!-screen\b)[^\n;|&])*)/g)]
  .filter(([, size, rest]) => size !== DEFAULT_MONITOR && !new RegExp(`-crtcs["', ]+1@${size}\\b`).test(rest)).map(([, size]) => size);

test("Xvfb gets a monitor as large as its screen, since 26.1 gives any other screen a 1280x1024 one (#18540)", () => {
  const launchers = execFileSync("git", ["grep", "-lE", "[Xx]vfb", "--", "scripts", ".github"], { cwd: root, encoding: "utf8" }).trim().split("\n");
  assert.ok(launchers.includes("scripts/dev/agent/film-flow-linux.mjs") && launchers.includes("scripts/check.sh"));
  const wrong = launchers.filter((path) => !NO_WINDOW_IS_PLACED.includes(path) && !path.startsWith("tools/checks/invariants/")).flatMap((path) => screens(read(path)).map((size) => `${path} ${size}`));
  assert.deepEqual(wrong, [], "add -crtcs 1@WxH when Xvfb knows it, as film-flow-linux.mjs does");
  const film = read("scripts/dev/agent/film-flow-linux.mjs");
  assert.match(film, /spawn\("Xvfb", screenArgs\(xvfbHelp\(\)\), /);
  assert.match(read("scripts/build/linux/smoke.mjs"), /XVFB_SCREEN = \{ width: 1280, height: 1024 \}/);
});

test("the Xvfb check tells a screen without its monitor from one that has it", () => {
  assert.deepEqual(screens('xvfb-run -a -s "-screen 0 1440x960x24 -nolisten tcp" app'), ["1440x960"]);
  assert.deepEqual(screens('["Xvfb", "-screen", "0", "1920x1080x24"]'), ["1920x1080"]);
  assert.deepEqual(screens('xvfb-run -s "-screen 0 1440x960x24 -crtcs 1@1440x960" app'), []);
  assert.deepEqual(screens("Xvfb :9 -screen 0 1280x1024x24"), []);
  assert.deepEqual(screens("Xvfb :9 -screen 0 1280x1024x24 -screen 1 1440x960x24"), ["1440x960"]);
  assert.deepEqual(screens("Xvfb :9 -screen 0 1440x960x24 -screen 1 1440x960x24 -crtcs 1@1440x960"), ["1440x960"]);
  assert.deepEqual(screens("Xvfb :9 -screen 0 1440x960x24 & Xvfb :8 -crtcs 1@1440x960 -screen 0 1280x1024x24"), ["1440x960"]);
});
