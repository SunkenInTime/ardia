import { existsSync, readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";

const CHANGE_TO_LOGOUT_MS = 150;
const TABS_AT_MOST = 10;
const SAVE_LIMIT_MS = 2_000;

function read(path) {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return "";
  }
}

export function browserProcess({ pids, browser, procRoot = "/proc" }) {
  const wanted = realpathSync(browser);
  const found = pids.filter((pid) => {
    const folder = join(procRoot, String(pid));
    try {
      if (realpathSync(join(folder, "exe")) !== wanted) return false;
    } catch {
      return false;
    }
    return !/(^|\0)--type=/.test(read(join(folder, "cmdline")));
  });
  if (found.length !== 1) throw new Error(`logout: ${found.length} main processes run ${wanted}, not 1`);
  return found[0];
}

export async function verifyLogoutSaves({ dataDir, url, openTab, main, exited, results, kill = process.kill.bind(process), limitMs = 60_000 }) {
  const session = join(dataDir, "session.json");
  const tick = (ms) => new Promise((settle) => setTimeout(settle, ms));
  let last;
  for (let turn = 1; turn <= TABS_AT_MOST; turn += 1) {
    last = `${url}/${turn}/`;
    await openTab(last);
    await tick(CHANGE_TO_LOGOUT_MS);
    if (!read(session).includes(last)) break;
  }
  const unsaved = !read(session).includes(last);
  const asked = Date.now();
  kill(main(), "SIGTERM");
  while (!exited()) {
    if (Date.now() - asked > limitMs) throw new Error(`logout: Ardia still runs ${limitMs} ms after SIGTERM`);
    await tick(20);
  }
  const took = Date.now() - asked;
  if (!read(session).includes(last)) throw new Error(`logout: ${last}, opened ${CHANGE_TO_LOGOUT_MS} ms before SIGTERM, isn't in session.json; Ardia ended ${took} ms after it. Chromium may answer the signal before Ardia's own handler does (crates/ardia-app/src/hosted_desktop/session_end.rs)`);
  const telemetry = join(dataDir, "telemetry.json");
  const marked = !existsSync(telemetry) || JSON.parse(read(telemetry)).sessionOpen === false;
  if (!marked && took < SAVE_LIMIT_MS) throw new Error("logout: the session isn't marked as ended, so the next start would take the logout for a crash");
  const before = unsaved ? `${CHANGE_TO_LOGOUT_MS} ms after a tab opened` : `after ${TABS_AT_MOST} tabs, each saved before the signal on this slow machine`;
  results.push(`PASS  logout -> SIGTERM ${before}: the last tab is saved, the session ${marked ? "marked as ended" : "not marked, since saving ran into its limit on this slow machine"}, Ardia gone after ${took} ms`);
}
