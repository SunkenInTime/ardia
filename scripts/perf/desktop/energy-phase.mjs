import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { gpuiSeedSession } from "./driver.mjs";

const ENERGY_TABS = 3;
const PAGE_WAIT_MS = 30_000;
const FULL_TIMING = { settleMs: 20_000, idleSecs: 60, videoSecs: 30 };
const QUICK_UNCOUNTED_TIMING = { settleMs: 10_000, idleSecs: 10, videoSecs: 10 };
const VIDEO_SETTLE_MS = 5000;
const PROBE_ATTEMPTS = 5;
const PROBE_PAUSE_MS = 100;
const PROBE_MIN_CPU_NS = 50e6;

export const energyTiming = ({ quick, energyCounter }) => (quick && energyCounter === "absent" ? QUICK_UNCOUNTED_TIMING : FULL_TIMING);

export async function probeEnergyCounter({ read, work, sleep }) {
  let conclusive = true;
  for (let i = 0; i < PROBE_ATTEMPTS; i++) {
    work();
    await sleep(PROBE_PAUSE_MS);
    const usage = read();
    if (usage?.energyNj > 0) return "present";
    if (usage?.energyNj !== 0 || !(usage.cpuNs >= PROBE_MIN_CPU_NS)) conclusive = false;
  }
  return conclusive ? "absent" : "unknown";
}

export function ownEnergyCounter({ acperf, sleep }) {
  return probeEnergyCounter({
    sleep,
    read: () => {
      try {
        return JSON.parse(acperf("rusage", String(process.pid)).out);
      } catch {
        return null;
      }
    },
    work: () => {
      const from = process.cpuUsage();
      const spent = () => {
        const { user, system } = process.cpuUsage(from);
        return (user + system) * 1000;
      };
      while (spent() < PROBE_MIN_CPU_NS) Math.sqrt(spent());
    },
  });
}

function energySession(side, base) {
  const tabs = Array.from({ length: ENERGY_TABS }, (_, k) => `${base}/static?id=${k ? `e${k}` : "seed"}`);
  const session = gpuiSeedSession(tabs[0]);
  const first = session.tabs[0];
  for (const [k, url] of [...tabs.slice(1), `${base}/video?id=video`].entries())
    session.tabs.push({ ...first, id: `t-energy-${k}`, url, title: `Energy ${k}`, lastActiveAt: 2 + k });
  session.windows[0].tabIds = session.tabs.map((t) => t.id);
  if (!side.gpui) delete session.settings.cliControl;
  return session;
}

async function presentedFrames(app) {
  if (!app.gpui) return NaN;
  const p = await app.ctl.must("profile").catch(() => null);
  return p?.frames?.main?.frames ?? NaN;
}

async function energyWindow({ usage, usageDelta, sleep }, app, secs) {
  const framesBefore = await presentedFrames(app);
  const a = usage(app.pid);
  await sleep(secs * 1000);
  const b = usage(app.pid);
  const framesAfter = await presentedFrames(app);
  return { ...usageDelta(a, b), secs, framesPerSec: (framesAfter - framesBefore) / secs };
}

export async function energyRun(ctx, side, i) {
  const { Instance, freshDir, readyForGpui, acperf, sleep, log, base, opt, ops } = ctx;
  const timing = energyTiming({ quick: opt.quick, energyCounter: ctx.energyCounter });
  const idleSecs = +(opt["energy-idle"] ?? timing.idleSecs);
  const videoSecs = +(opt["energy-video"] ?? timing.videoSecs);
  const dir = freshDir(side, `energy-${i}`);
  writeFileSync(join(dir, "session.json"), JSON.stringify(energySession(side, base())));
  if (side.gpui) readyForGpui(dir);
  const app = new Instance(side, dir);
  app.visible = true;
  const readDisplay = () => {
    try {
      return JSON.parse(acperf("display").out);
    } catch {
      return null;
    }
  };
  const mergeDisplay = (a, b) => (a && b ? { asleep: !!(a.asleep || b.asleep), locked: !!(a.locked || b.locked) } : null);
  const r = { idle: null, video: null, videoPlaying: false, display: null };
  try {
    r.display = readDisplay();
    await app.launch();
    await app.pageState("id=seed", PAGE_WAIT_MS, (s) => s.fcp);
    if (ctx.energyCounter !== "absent")
      for (let k = 1; k < ENERGY_TABS; k++) await app.pageState(`id=e${k}`, PAGE_WAIT_MS, (s) => s.fcp).catch(() => null);
    await sleep(timing.settleMs);
    r.display = mergeDisplay(r.display, readDisplay());
    r.idle = await energyWindow(ctx, app, idleSecs);
    r.display = mergeDisplay(r.display, readDisplay());
    if (opt["video-file"] && videoSecs > 0) {
      const video = (await ops.tabIds(app)).find(([, url]) => url.includes("/video?"));
      if (video) {
        await ops.switchTo(app, video[0]);
        await sleep(VIDEO_SETTLE_MS);
        const target = await app.cdp.find("id=video");
        const playing = target && (await app.cdp.send(target, "Runtime.evaluate", { expression: "(() => { const v = document.querySelector('video'); return !!v && !v.paused && v.currentTime > 1; })()", returnByValue: true }));
        r.videoPlaying = !!playing?.result?.value;
        r.display = mergeDisplay(r.display, readDisplay());
        r.video = await energyWindow(ctx, app, videoSecs);
        r.display = mergeDisplay(r.display, readDisplay());
      }
    }
  } finally {
    await app.done();
  }
  const brief = (w) => w && { cpu: +w.total.cpu.toFixed(2), mW: Math.round(w.total.milliwatts), wakeups: Math.round(w.total.wakeups), browserCpu: +(w.kinds.browser?.cpu ?? 0).toFixed(2), fps: Math.round(w.framesPerSec * 10) / 10 };
  log(`${side.tag}energy ${i}:`, JSON.stringify({ idle: brief(r.idle), video: brief(r.video), videoPlaying: r.videoPlaying, display: r.display }));
  side.results.energy.push(r);
}
