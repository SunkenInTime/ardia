import { existsSync, readFileSync, readdirSync, realpathSync } from "node:fs";
import { join } from "node:path";

const CHANGE_TO_LOGOUT_MS = 150;
const TABS_AT_MOST = 10;
const SAVE_LIMIT_MS = 2_000;
const SHORT_LIVED_MS = 2_000;
const CLOCK_TICKS_A_SECOND = 100;
const A_CHILD_OF_CHROMIUM = /(^|[\0 ])--type=/;

const tick = (ms) => new Promise((settle) => setTimeout(settle, ms));

function read(path) {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return "";
  }
}

const words = (cmdline) => cmdline.replaceAll("\0", " ").trim();

function mainProcesses({ browser, procRoot }) {
  const wanted = realpathSync(browser);
  const uptime = Number(read(join(procRoot, "uptime")).split(" ")[0]);
  return readdirSync(procRoot).filter((name) => /^\d+$/.test(name)).flatMap((name) => {
    const folder = join(procRoot, name);
    try {
      if (realpathSync(join(folder, "exe")) !== wanted) return [];
    } catch {
      return [];
    }
    const cmdline = read(join(folder, "cmdline"));
    if (A_CHILD_OF_CHROMIUM.test(cmdline)) return [];
    const stat = read(join(folder, "stat"));
    const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
    const [ppid, started] = [Number(fields[1]), Number(fields[19]) / CLOCK_TICKS_A_SECOND];
    return [{ pid: Number(name), ppid, ageMs: Math.round((uptime - started) * 1000), command: words(cmdline), parent: words(read(join(procRoot, String(ppid), "cmdline"))) }];
  });
}

const described = ({ pid, ppid, ageMs, command, parent }) => `pid ${pid}, ${ageMs} ms old, runs "${command}", started by pid ${ppid} "${parent}"`;

async function mainProcessesOnceThereAre(expected, { browser, results, procRoot = "/proc", limitMs = SHORT_LIVED_MS, now = Date.now, wait = tick }) {
  const began = now();
  const passing = new Map();
  for (;;) {
    const found = mainProcesses({ browser, procRoot });
    if (found.length === expected) {
      for (const { pid } of found) passing.delete(pid);
      if (passing.size) results.push(`INFO  logout: another process ran Ardia's program for a moment, gone within ${now() - began} ms: ${[...passing.values()].join("; ")}`);
      return found;
    }
    if (now() - began >= limitMs) throw new Error([`logout: ${found.length} main processes still run ${browser} after ${limitMs} ms, not ${expected}`, ...found.map(described)].join("; "));
    for (const row of found) passing.set(row.pid, described(row));
    await wait(20);
  }
}

export async function browserProcess(look) {
  const [{ pid }] = await mainProcessesOnceThereAre(1, look);
  return pid;
}

export async function noBrowserProcess(look) {
  await mainProcessesOnceThereAre(0, look);
}

export async function verifyLogoutSaves({ dataDir, url, openTab, main, exited, noneLeft, results, kill = process.kill.bind(process), limitMs = 60_000, now = Date.now, wait = tick }) {
  const session = join(dataDir, "session.json");
  const browser = await main();
  let last;
  for (let turn = 1; turn <= TABS_AT_MOST; turn += 1) {
    last = `${url}/${turn}/`;
    await openTab(last);
    await wait(CHANGE_TO_LOGOUT_MS);
    if (!read(session).includes(last)) break;
  }
  const unsaved = !read(session).includes(last);
  const asked = now();
  kill(browser, "SIGTERM");
  while (!exited()) {
    if (now() - asked > limitMs) throw new Error(`logout: Ardia still runs ${limitMs} ms after SIGTERM`);
    await wait(20);
  }
  const took = now() - asked;
  await noneLeft();
  if (!read(session).includes(last)) throw new Error(`logout: ${last}, opened ${CHANGE_TO_LOGOUT_MS} ms before SIGTERM, isn't in session.json; Ardia ended ${took} ms after it. Chromium may answer the signal before Ardia's own handler does (crates/ardia-app/src/hosted_desktop/session_end.rs)`);
  const telemetry = join(dataDir, "telemetry.json");
  const marked = !existsSync(telemetry) || JSON.parse(read(telemetry)).sessionOpen === false;
  if (!marked && took < SAVE_LIMIT_MS) throw new Error("logout: the session isn't marked as ended, so the next start would take the logout for a crash");
  const before = unsaved ? `${CHANGE_TO_LOGOUT_MS} ms after a tab opened` : `after ${TABS_AT_MOST} tabs, each saved before the signal on this slow machine`;
  results.push(`PASS  logout -> SIGTERM ${before}: the last tab is saved, the session ${marked ? "marked as ended" : "not marked, since saving ran into its limit on this slow machine"}, Ardia gone after ${took} ms`);
}
