#!/usr/bin/env node
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { GpuiControl, gpuiSeedSession, writeGpuiAccess } from "./benchmarks/desktop/gpui-driver.mjs";
import { devtools, launch, sleep } from "./lib/instance.mjs";
import { judgeRound } from "./lib/page-stretch-verdict.mjs";

const usage = `Checks that a page is never left drawn away from where it takes clicks after a trackpad rubber-band:
the page's elastic stretch must spring back to 0 px, and a click on what is drawn must reach that element.

  node scripts/page-stretch-check.mjs <Ardia.app> [--reps N] [--port CDP] [--page-port HTTP] [--retouch-gap-ms MS]

It opens a hidden instance on a page whose top band is the page's own and whose lower part is a cross-site iframe.
Each round holds a real phased trackpad stretch over the band (scripts/agent/trackpad) and captures the page while
those fingers are still down, then lifts them and puts them straight back down over the iframe for a second scroll,
as a quick second flick does (#6249). The trackpad tool reports when it posted the lift and the second touch, so a
round only counts when that native gap is within 80 ms (Chromium holds a lift for 100 ms), the measured gesture was
stretched before its lift, and the second scroll reached the iframe. A round is ok, failed (left stretched, the click
on the drawn band missed, or the iframe lost part of the scroll posted to it), or not exercised. --retouch-gap-ms adds
a pause before the second touch, to see a round that is not exercised. Prints one JSON line per round. Exits 0 when
every round is ok, 1 when any failed, 3 when none failed but some were not exercised, and 2 on a usage error. The
page port and the port after it serve the two sites, and the CDP port must be neither. macOS only. It reads the
page's own compositor frame over CDP, so it works with the screen locked.`;

const parsed = (() => {
  try {
    return parseArgs({
      allowPositionals: true,
      options: {
        reps: { type: "string", default: "3" },
        port: { type: "string", default: "9761" },
        "page-port": { type: "string", default: "9762" },
        "retouch-gap-ms": { type: "string", default: "0" },
        help: { type: "boolean", short: "h", default: false },
      },
    });
  } catch {
    return null;
  }
})();
const opt = parsed?.values ?? {};
const positionals = parsed?.positionals ?? [];
const whole = (text, low, high) => /^\d+$/.test(text ?? "") && Number(text) >= low && Number(text) <= high ? Number(text) : null;
const reps = whole(opt.reps, 1, 100);
const cdpPort = whole(opt.port, 1024, 65535);
const pagePort = whole(opt["page-port"], 1024, 65534);
const retouchGapMs = whole(opt["retouch-gap-ms"], 0, 1000);
const portsClash = cdpPort !== null && pagePort !== null && (cdpPort === pagePort || cdpPort === pagePort + 1);
if (opt.help) {
  console.log(usage);
  process.exit(0);
}
if (!parsed || positionals.length !== 1 || reps === null || cdpPort === null || pagePort === null || retouchGapMs === null || portsClash) {
  console.log(usage);
  process.exit(2);
}
if (process.platform !== "darwin") {
  console.error("page-stretch-check: macOS only");
  process.exit(2);
}

const app = positionals[0];
const trackpad = join(dirname(fileURLToPath(import.meta.url)), "agent", "trackpad");
const framePort = pagePort + 1;
const BAND_TOP = 120;
const BAND_HEIGHT = 30;
const EXERCISE_GAP_MS = 80;
const STRETCH = { dy: -30, steps: 12 };
const SECOND = { dy: 30, steps: 4 };
const SECOND_POSTED_PX = SECOND.dy * (SECOND.steps + 1);

const rows = (n) => Array.from({ length: n }, (_, i) => `<div style="height:40px;border-bottom:1px solid #ddd">row ${i}</div>`).join("");
const PAGE = `<!doctype html><meta charset=utf-8><title>stretch</title><style>html,body{margin:0;height:100%;background:#fff}
#band{position:absolute;left:0;right:0;top:${BAND_TOP}px;height:${BAND_HEIGHT}px;background:#ff00ff}
iframe{position:absolute;left:0;top:220px;width:100%;height:calc(100% - 220px);border:0}</style>
<div id=band></div><iframe id=frame src="http://localhost:${framePort}/inner"></iframe>
<script>
window.__hits = [];
window.__inner = null;
addEventListener("mousedown", (e) => __hits.push([e.target.id || e.target.tagName, e.clientX, e.clientY]), true);
addEventListener("message", (e) => { if (e.data && e.data.inner) __inner = e.data.inner; });
</script>`;
const INNER = `<!doctype html><meta charset=utf-8><body style="margin:0;background:#f4f4f4">${rows(200)}<script>
scrollTo(0, 1e9);
const state = { wheels: 0, startY: scrollY, y: scrollY };
const report = () => parent.postMessage({ inner: { ...state, y: scrollY } }, "*");
addEventListener("wheel", () => { state.wheels++; report(); }, { passive: true });
addEventListener("scroll", report, { passive: true });
addEventListener("message", (e) => { if (e.data === "reset") { state.wheels = 0; state.startY = scrollY; report(); } });
report();
</script>`;
const serve = (port, host) => new Promise((resolve, reject) => {
  const server = createServer((req, res) => {
    res.writeHead(200, { "content-type": "text/html", "cache-control": "no-store" });
    res.end(req.url.startsWith("/inner") ? INNER : PAGE);
  });
  server.once("error", reject);
  server.listen(port, host, () => {
    server.off("error", reject);
    resolve(server);
  });
});

function windowOf(pid) {
  const all = JSON.parse(execFileSync("osascript", ["-l", "JavaScript", "-e",
    `ObjC.import("CoreGraphics"); JSON.stringify(ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo($.kCGWindowListOptionAll, 0)))
     .filter((w) => w.kCGWindowOwnerPID === ${pid} && w.kCGWindowBounds.Width >= 600).map((w) => ({ id: w.kCGWindowNumber, on: !!w.kCGWindowIsOnscreen, b: w.kCGWindowBounds })))`],
  { encoding: "utf8", timeout: 20000 }));
  return all.find((w) => w.on) ?? all[0];
}

function bandRow(png, x) {
  const bmp = png.replace(/\.png$/, ".bmp");
  const converted = spawnSync("sips", ["-s", "format", "bmp", png, "--out", bmp], { encoding: "utf8", timeout: 20000 });
  if (converted.status !== 0 || !existsSync(bmp)) return null;
  const b = readFileSync(bmp);
  unlinkSync(bmp);
  const off = b.readUInt32LE(10), w = b.readInt32LE(18), hRaw = b.readInt32LE(22), bpp = b.readUInt16LE(28);
  const h = Math.abs(hRaw), stride = Math.floor((bpp * w + 31) / 32) * 4, bytes = bpp / 8;
  const column = Math.min(w - 1, Math.round(x));
  for (let row = 0; row < h; row++) {
    const i = off + (hRaw > 0 ? h - 1 - row : row) * stride + column * bytes;
    if (b[i + 2] > 200 && b[i] > 200 && b[i + 1] < 90) return row;
  }
  return null;
}

const data = mkdtempSync(join(homedir(), ".psc-"));
const servers = [];
let inst = null;
let control = null;
const tally = { ok: 0, failed: 0, "not-exercised": 0 };
try {
  chmodSync(data, 0o700);
  writeGpuiAccess(data);
  servers.push(await serve(pagePort, "127.0.0.1"));
  servers.push(await serve(framePort, "::"));
  inst = await launch(app, {
    data, port: cdpPort, onboarded: true,
    session: gpuiSeedSession(`http://127.0.0.1:${pagePort}/`, { warnBeforeQuitting: false }),
    files: { "telemetry.json": { sharing: false, installId: null, decidedAt: 1, askDoneAt: 1 } },
    env: { ARDIA_TEST_INPUT: "1" },
  });
  control = await GpuiControl.open(data, { timeoutMs: 60000 });
  let target = null;
  for (const end = Date.now() + 30000; !target && Date.now() < end; await sleep(200)) {
    target = (await inst.targets()).find((t) => t.type === "page" && t.url.startsWith(`http://127.0.0.1:${pagePort}/`));
  }
  if (!target) throw new Error("the seeded tab never loaded");
  const page = await devtools(target);
  const windows = await control.call("windows", {}, 15000);
  const windowId = (windows.result?.windows ?? windows.result)?.[0]?.id;
  let win = null;
  for (const end = Date.now() + 15000; !win && Date.now() < end; await sleep(500)) win = windowOf(inst.pid);
  if (!win || !windowId) throw new Error("no window");
  const capture = async (name) => {
    const png = join(data, `${name}.png`);
    const shot = await page.send("Page.captureScreenshot", { format: "png", fromSurface: true }, { timeout: 15000 });
    writeFileSync(png, Buffer.from(shot.data, "base64"));
    const { width, scale } = await page.eval("({ width: innerWidth, scale: devicePixelRatio })");
    const row = bandRow(png, width * 0.75 * scale);
    unlinkSync(png);
    return row === null ? null : Math.round(row / scale);
  };
  const settle = async (name, rest, ms) => {
    let row = null;
    for (const end = Date.now() + ms; row !== rest && Date.now() < end; await sleep(100)) row = await capture(name);
    return row;
  };
  const click = async (x, y) => {
    await page.eval("__hits.length = 0");
    await control.call("input", { window: windowId, actions: [{ type: "click", x: Math.round(x), y: Math.round(y), native: true }] }, 15000);
    for (const end = Date.now() + 5000; Date.now() < end; await sleep(50)) {
      const hit = await page.eval("__hits[0] || null");
      if (hit) return hit;
    }
    return null;
  };
  const scroll = (args) => {
    const run = spawnSync(trackpad, [inst.pid, win.id, ...args].map(String), { encoding: "utf8", timeout: 60000 });
    if (run.status !== 0) throw new Error(`trackpad ${args.join(" ")}: ${run.stderr || run.error}`);
    return run.stdout;
  };
  for (let round = 0; round < reps; round++) {
    const url = `http://127.0.0.1:${pagePort}/?round=${round}`;
    const nav = await page.send("Page.navigate", { url });
    if (nav.errorText) throw new Error(`could not navigate to ${url}: ${nav.errorText}`);
    const ready = `location.href === ${JSON.stringify(url)} && document.readyState === "complete" && Array.isArray(window.__hits) && !!window.__inner`;
    let loaded = false;
    for (const end = Date.now() + 15000; Date.now() < end; await sleep(150)) {
      loaded = await page.eval(ready).catch(() => false);
      if (loaded) break;
    }
    if (!loaded) throw new Error(`round fixture did not load: ${url}`);
    let calibration = null;
    for (let attempt = 0; attempt < 3 && !calibration; attempt++) calibration = await click(win.b.Width * 0.6, 150);
    if (!calibration) throw new Error("a native click never reached the page");
    const origin = { x: win.b.Width * 0.6 - calibration[1], y: 150 - calibration[2] };
    const width = await page.eval("innerWidth");
    const header = [Math.round(origin.x + width * 0.75), Math.round(origin.y + 60)];
    const frame = [Math.round(origin.x + width * 0.5), Math.round(origin.y + 500)];
    const rest = await settle("rest", BAND_TOP, 5000);
    await page.eval("document.getElementById('frame').contentWindow.postMessage('reset', '*')");
    for (const end = Date.now() + 2000; Date.now() < end; await sleep(50)) {
      if (await page.eval("!!__inner && __inner.wheels === 0")) break;
    }
    scroll([...header, STRETCH.dy, STRETCH.steps, "hold"]);
    const held = await capture("held");
    const posted = JSON.parse(scroll([...header, 0, 0, "retouch", ...frame, SECOND.dy, SECOND.steps, retouchGapMs]).trim().split("\n").at(-1));
    const after = await settle("after", rest, 2500);
    let inner = null;
    for (const end = Date.now() + 2000; Date.now() < end; await sleep(100)) {
      inner = await page.eval("__inner");
      if (inner && inner.startY - inner.y >= SECOND_POSTED_PX) break;
    }
    const hit = after === null ? null : await click(origin.x + width * 0.75, origin.y + after + BAND_HEIGHT / 2);
    const measured = {
      heldPx: held !== null && rest !== null ? held - rest : null,
      leftPx: after !== null && rest !== null ? after - rest : null,
      hit: hit?.[0] ?? null,
      nativeGapMs: Math.round((posted.mayBeginPostedNs - posted.liftPostedNs) / 1e5) / 10,
      innerWheels: inner?.wheels ?? 0,
      innerScrolledPx: inner ? Math.round(inner.startY - inner.y) : null,
    };
    const verdict = judgeRound(measured, { exerciseGapMs: EXERCISE_GAP_MS, postedPx: SECOND_POSTED_PX });
    tally[verdict.status]++;
    console.log(JSON.stringify({ round, ...verdict, ...measured }));
  }
  page.close();
} catch (error) {
  tally.failed++;
  console.log(JSON.stringify({ error: String(error?.message || error) }));
} finally {
  control?.close();
  if (inst) await inst.quit().catch(() => inst.kill());
  for (const server of servers) server.close();
  rmSync(data, { recursive: true, force: true });
}
console.log(JSON.stringify({ check: "page-stretch", rounds: reps, ...tally }));
process.exit(tally.failed ? 1 : tally["not-exercised"] ? 3 : 0);
