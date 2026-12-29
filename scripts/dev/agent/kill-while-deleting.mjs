#!/usr/bin/env node
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { isMainThread, parentPort, workerData } from "node:worker_threads";

import { Ardia, Case, LONGEST_SOCKET_PATH, addFiles, changedFiles, cookieFolder, cookies, copyCase, countFiles, files, inOwnThread, mentions, socketOf, stamp, stopAll, sums, until, visits, wait, whyNotSafe } from "./kill-while-deleting-lib.mjs";

const USAGE = `usage: node scripts/dev/agent/kill-while-deleting.mjs --app PATH [--jobs N] [--only TEXT] [--report FILE] [--keep]

Deletes made-up profiles in the real Ardia, kills Ardia with SIGKILL on the way, starts it again and looks at what is left.
PATH is Ardia.app on a Mac, or the ardia binary of an unpacked Linux build (under xvfb-run and scripts/build/linux/keyring-session
when there is no desktop). An old Linux build that ignores the throwaway folder is refused before it starts. A build signed for distribution refuses the test hook that answers the question.

Everything happens in a throwaway folder in the home folder. Ardia runs hidden, and no real profile is read or written.

Two deletions, each from a copy of the same prepared folder, with a neighbour profile beside them:
  own     a profile with its own data. The neighbour must stay the same byte for byte.
  shared  a profile that shares the neighbour's data and has a container. The container's cookies must go, and the
          neighbour's cookies, history and own container must stay.
First it only restarts Ardia twice and deletes nothing: no file in either profile may change, since neither is open. A
failure there means Ardia opens a profile it doesn't use, and that every own case will fail on the neighbour too.
Kill points: 0 to 400 ms after the question is confirmed, during the save, right after the save, and while the data goes.

After the next start a deletion whose save was finished must have left no name and no data. One whose save wasn't finished
must have left the profile whole. Older copies of the session, such as the daily backup, may still
hold the name (#14035) and are only listed.

  --jobs N       cases at a time (default 3)
  --only TEXT    only cases whose name contains TEXT, such as shared, saving or restarts
  --report FILE  also write every case as JSON
  --keep         keep the throwaway folder; it is always kept when a case fails

KILL_WHILE_DELETING_PACE (default 1) scales the waits and the number of made-up files, for the script's own test.

Exit status: 0 every case passed and every kind of kill was reached, 1 a case failed, 2 a kind of kill was never reached,
64 wrong usage.
`;

const self = fileURLToPath(import.meta.url);
const NEIGHBOUR = { id: "neighbour", name: "Neighbour-q7x" };
const SCENARIOS = {
  own: { id: "gone", names: ["Gone-q7x", "Gonebox-q7x", "gone-page-q7x"], cookies: ["gone_plain", "gone_box"] },
  shared: { id: "guest", names: ["Guest-q7x", "Guestbox-q7x"], cookies: ["guest_box"] },
};
const RESTARTS = "ordinary restarts";
const NEIGHBOUR_COOKIES = ["neighbour_box", "neighbour_plain"];
const OLDER_COPY = /^session-(backup|premigration|unreadable)-/;
const FOLDERS = 100;
const PACE = Number(process.env.KILL_WHILE_DELETING_PACE ?? 1);
const EACH = Math.ceil(300 * PACE);
const settle = (ms) => wait(ms * PACE);

const POINTS = [
  { name: "confirmed+0ms", wants: "before the save", tries: 5, reach: () => wait(0) },
  ...[10, 50, 400].map((ms) => ({ name: `confirmed+${ms}ms`, reach: () => wait(ms) })),
  { name: "saving", wants: "during the save", tries: 5, reach: ({ home }) => until(() => home.staged().length > 0, 20, "a save", 0) },
  { name: "saved", wants: "after the save", tries: 5, reach: ({ home, id }) => until(() => { try { return !home.session().profiles[id]; } catch { return false; } }, 20, "the finished save", 0) },
  { name: "removing", wants: "while the data went", tries: 5, many: true, reach: ({ going }) => until(going, 40, "the removal", 0) },
  { name: "removing-later", many: true, reach: async ({ going }) => { await until(going, 40, "the removal", 0); await wait(60); } },
];

const profile = (id, name, createdAt, more = {}) => ({ id, name, color: "green", icon: null, createdAt, containers: [], ...more });
const box = (id, name) => ({ id, name, color: "green", icon: "symbol:creditcard.fill" });
const SESSION = {
  version: 11,
  profiles: {
    default: profile("default", "Personal", 1),
    neighbour: profile("neighbour", NEIGHBOUR.name, 2, { containers: [box("neighbour-box", "Neighbourbox-q7x")] }),
    gone: profile("gone", "Gone-q7x", 3, { containers: [box("gone-box", "Gonebox-q7x")] }),
    guest: profile("guest", "Guest-q7x", 4, { dataId: "neighbour", containers: [box("guest-box", "Guestbox-q7x")] }),
  },
  profileOrder: ["default", "neighbour", "gone", "guest"],
  windows: [], windowOrder: [], focusedWindowId: null,
  tabs: [], groups: [], splits: [], closedTabs: [], closedWindows: [], closedGroups: [], cleanedTabs: [],
  settings: {
    defaultProfileId: "default", onboardingCompleted: true, cliControl: true, restoreSession: true, warnBeforeQuitting: false,
    warnBeforeClosingWindow: false, warnBeforeClosingLastTab: false,
  },
};
const PAGES = [
  { profile: "neighbour", page: "neighbour-page", cookie: "neighbour_plain" },
  { profile: "neighbour", page: "neighbour-box-page", cookie: "neighbour_box", container: "neighbour-box" },
  { profile: "gone", page: "gone-page-q7x", cookie: "gone_plain" },
  { profile: "gone", page: "gone-page-q7x-box", cookie: "gone_box", container: "gone-box" },
  { profile: "guest", page: "guest-page", cookie: "guest_box", container: "guest-box" },
];

async function prepare(app, root) {
  const home = new Case(join(root, "p"));
  writeFileSync(join(home.data, "session.json"), JSON.stringify(SESSION));
  const server = createServer((request, response) => {
    const made = PAGES.find(({ page }) => request.url === `/${page}`);
    if (made) response.setHeader("set-cookie", `${made.cookie}=made-up; Max-Age=864000; Path=/`);
    response.setHeader("content-type", "text/html; charset=utf-8");
    response.end(`<!doctype html><title>${made?.page ?? "nothing"}</title>Made up`);
  });
  await new Promise((done) => { server.listen(0, "127.0.0.1", done); });
  const site = `http://127.0.0.1:${server.address().port}`;
  const ardia = await Ardia.start(app, home, join(root, "prepare.log"));
  try {
    const windows = [];
    for (const { profile: owner, page, container } of PAGES) {
      windows.push(await ardia.ask("windows.create", { profile: owner, url: `${site}/${page}`, ...(container ? { container } : {}) }));
    }
    await until(async () => {
      const tabs = await ardia.ask("list_tabs");
      return PAGES.every(({ page }) => tabs.some((tab) => tab.url === `${site}/${page}` && tab.title === page && !tab.loading));
    }, 60, "every made-up page", 200);
    await settle(1500);
    for (const window of windows) await ardia.ask("windows.close", { window: window.id ?? window.window });
    await settle(500);
    await ardia.quit();
  } finally {
    if (!ardia.ended) await ardia.kill();
    server.close();
  }
  const folders = {};
  for (const folder of new Set(files(home.engine).filter((file) => file.endsWith("/History")).map((file) => file.slice(home.engine.length + 1).split("/")[0]))) {
    const held = cookies(join(home.engine, folder), root);
    if (held.includes("neighbour_plain")) folders.neighbour = folder;
    if (held.includes("gone_plain")) folders.gone = folder;
  }
  if (!folders.neighbour || !folders.gone || folders.neighbour === folders.gone) throw new Error(`the made-up data isn't where it should be: ${JSON.stringify(folders)}`);
  const together = cookies(join(home.engine, folders.neighbour), root);
  for (const name of [...NEIGHBOUR_COOKIES, "guest_box"]) if (!together.includes(name)) throw new Error(`the neighbour's folder has no cookie ${name}: ${together}`);
  if (!cookies(join(home.engine, folders.gone), root).includes("gone_box")) throw new Error("the deleted profile's container has no cookie");
  return { home, folders };
}

export function landed({ named, noted, staged, whole }) {
  if (named) return staged ? "during the save" : "before the save";
  if (!noted) return "after everything";
  return whole ? "after the save" : "while the data went";
}

async function restarted({ app, prepared, folders, root, keep }) {
  const home = copyCase(prepared.root, join(root, "restarts"));
  const unused = Object.values(folders);
  const now = () => unused.map((folder) => sums(join(home.engine, folder)));
  const before = now();
  const problems = [];
  for (let start = 1; start <= 2; start += 1) {
    const ardia = await Ardia.start(app, home, join(home.root, "ardia.log"));
    try {
      await settle(1500);
      await ardia.quit();
      if (ardia.exit !== 0) problems.push(`start ${start} didn't quit cleanly: ${ardia.exit}`);
    } finally {
      if (!ardia.ended) await ardia.kill();
    }
  }
  const after = now();
  for (const [at, folder] of unused.entries()) {
    const changed = changedFiles(before[at], after[at]);
    if (changed.length) problems.push(`two restarts changed ${changed.length} files in ${folder}, which no window uses: ${changed.slice(0, 8).join(", ")}`);
  }
  if (problems.length) problems.push(`its folder: ${home.root}`);
  else if (!keep) rmSync(home.root, { recursive: true, force: true });
  return { case: RESTARTS, outcome: "restarted", problems };
}

async function attempt({ app, prepared, folders, root, scenario, name, number, folder, keep }) {
  const point = POINTS.find((one) => one.name === name);
  const { id, names, cookies: own } = SCENARIOS[scenario];
  const label = `${scenario} ${point.name}${number ? ` try ${number + 1}` : ""}`;
  const home = copyCase(prepared, join(root, folder));
  const log = join(home.root, "ardia.log");
  const problems = [];
  const expect = (good, problem) => { if (!good) problems.push(problem); };
  const near = join(home.engine, folders.neighbour);
  const mine = scenario === "own" ? join(home.engine, folders.gone) : near;
  const madeUp = join(mine, "Made up");
  const extra = point.many && scenario === "own" ? FOLDERS * EACH : 0;
  if (extra) addFiles(madeUp, FOLDERS, EACH);
  const before = { near: sums(near), mine: sums(mine), visits: visits(near, home.root), own: visits(mine, home.root), saved: home.session().profiles[id] };
  const container = scenario === "shared" ? cookieFolder(near, "guest_box", home.root) : null;
  const held = () => cookies(mine, home.root).filter((name) => own.includes(name));

  let ardia = await Ardia.start(app, home, log);
  let after;
  try {
    await settle(1500);
    const quiet = container && stamp(container);
    const going = scenario === "own"
      ? () => (extra ? countFiles(madeUp, FOLDERS) < extra : home.gone(folders.gone))
      : () => stamp(container) !== quiet;
    const question = join(home.data, "dialog.json");
    rmSync(question, { force: true });
    writeFileSync(`${question}.pick`, "confirm");
    const answer = ardia.send("profiles.delete", { profile: id });
    const refused = answer.then((reply) => { if (reply.error && !existsSync(question)) throw new Error(`Ardia never asked: ${reply.error.message}`); });
    refused.catch(() => {});
    await Promise.race([until(() => existsSync(question), 20, "the question", 0), refused.then(() => new Promise(() => {}))]);
    let unreached = null;
    await point.reach({ home, id, going }).catch((problem) => { unreached = problem.message; });
    await ardia.kill();
    rmSync(question, { force: true });
    const session = home.session();
    const named = Boolean(session.profiles[id]);
    const left = held();
    const whole = left.length === own.length && (scenario === "shared" || changedFiles(before.mine, sums(mine)).length === 0);
    after = { named, noted: (session.profileDataToDelete ?? []).some((note) => note.profile === id), staged: home.staged().length > 0, whole, unreached };
    expect(!named || whole, `the save wasn't finished, but data of ${id} was already gone`);
  } finally {
    if (!ardia.ended) await ardia.kill();
  }

  ardia = await Ardia.start(app, home, log);
  try {
    const listed = (await ardia.ask("profiles.list")).map((one) => one.id);
    expect(listed.includes(id) === after.named, `after the next start Ardia ${after.named ? "doesn't list" : "still lists"} ${id}`);
    expect(listed.includes("neighbour") && listed.includes("default"), `Ardia lists only ${listed}`);
    if (!after.named) {
      const settled = () => { try { return !home.session().profileDataToDelete?.length; } catch { return false; } };
      await until(() => settled() && (scenario === "shared" || home.gone(folders.gone)), 20 * PACE, "the end of the deletion", 200).catch((problem) => problems.push(problem.message));
    }
    await settle(1000);
    await ardia.quit();
  } finally {
    if (!ardia.ended) await ardia.kill();
  }

  const session = home.session();
  const left = held();
  const named = mentions(home.data, names);
  if (after.named) {
    expect(session.profiles[id], `${id} was whole after the kill and is gone now`);
    expect(left.length === own.length, `${id} came back without its data`);
    const again = visits(mine, home.root);
    expect(before.own.every((url) => again.includes(url)), `${id} came back without its history`);
    const boxes = (one) => (one?.containers ?? []).map((container) => container.id).sort().join();
    expect(boxes(session.profiles[id]) === boxes(before.saved), `${id} came back without its container`);
    expect((session.profiles[id]?.dataId ?? id) === (before.saved.dataId ?? id), `${id} came back with other data`);
  } else {
    expect(!session.profiles[id], `${id} is saved again`);
    expect(!session.profileDataToDelete?.length, "the deletion is still noted");
    expect(left.length === 0, `cookies left: ${left}`);
    if (scenario === "own") expect(home.gone(folders.gone), `${files(mine).length} files left in ${folders.gone}`);
    const unexpected = named.filter((file) => !OLDER_COPY.test(file));
    expect(unexpected.length === 0, `still mentioned in ${unexpected.slice(0, 8).join(", ")}`);
  }
  expect(session.profiles.neighbour?.containers?.some((one) => one.id === "neighbour-box"), "the neighbour or its container is gone from the session");
  const kept = cookies(near, home.root);
  expect(NEIGHBOUR_COOKIES.every((name) => kept.includes(name)), `the neighbour's cookies are ${kept}`);
  const seen = visits(near, home.root);
  expect(before.visits.every((url) => seen.includes(url)), "the neighbour lost history");
  if (scenario === "own") {
    const changed = changedFiles(before.near, sums(near));
    expect(changed.length === 0, `the neighbour's files changed: ${changed.slice(0, 8).join(", ")}`);
  }
  const result = {
    case: label, scenario, point: point.name, killed: landed(after), outcome: after.named ? "whole" : "deleted", problems,
    ...(after.unreached ? { unreached: after.unreached } : {}), ...(!after.named && named.length ? { olderCopies: named.filter((file) => OLDER_COPY.test(file)) } : {}),
  };
  if (problems.length) problems.push(`its folder: ${home.root}`);
  else if (!keep) rmSync(home.root, { recursive: true, force: true });
  return result;
}

export function verdict(results, wanted) {
  const missing = wanted.filter(({ scenario, killed }) => !results.some((one) => one.scenario === scenario && one.killed === killed));
  const failed = results.filter((one) => one.problems.length > 0);
  return { failed, missing, status: failed.length ? 1 : missing.length ? 2 : 0 };
}

async function run({ app, jobs, only, report, keep }) {
  const root = realpathSync(mkdtempSync(join(homedir(), ".ardia-kill-")));
  const started = Date.now();
  const cases = Object.keys(SCENARIOS).flatMap((scenario) => POINTS.map((point) => ({ scenario, point }))).filter(({ scenario, point }) => `${scenario} ${point.name}`.includes(only));
  const restarts = RESTARTS.includes(only);
  if (!cases.length && !restarts) throw new Error(`no case is called ${only}`);
  const longest = socketOf(join(root, "c999"));
  if (Buffer.byteLength(longest) > LONGEST_SOCKET_PATH) {
    rmSync(root, { recursive: true, force: true });
    throw new Error(`the home folder's path is too long for Ardia's control socket: ${longest}`);
  }
  let attempts = 0;
  const results = [];
  let status = 1;
  try {
    const prepared = await prepare(app, root);
    console.log(`prepared in ${((Date.now() - started) / 1000).toFixed(1)} s: ${JSON.stringify(prepared.folders)}`);
    if (restarts) {
      const result = await restarted({ app, prepared: prepared.home, folders: prepared.folders, root, keep });
      results.push(result);
      console.log(`${result.problems.length ? "FAIL" : "PASS"}  ${result.case}`);
      for (const problem of result.problems) console.log(`      ${problem}`);
    }
    const waiting = [...cases];
    await Promise.all(Array.from({ length: jobs }, async () => {
      for (let next = waiting.shift(); next; next = waiting.shift()) {
        const { scenario, point } = next;
        for (let number = 0; number < (point.tries ?? 1); number += 1) {
          const result = await inOwnThread(self, { app, prepared: prepared.home.root, folders: prepared.folders, root, scenario, name: point.name, number, folder: `c${attempts += 1}`, keep })
            .catch((problem) => ({ case: `${scenario} ${point.name}`, scenario, point: point.name, killed: "unknown", outcome: "stopped", problems: [problem.stack] }));
          results.push(result);
          console.log(`${result.problems.length ? "FAIL" : "PASS"}  ${result.case}: killed ${result.killed}, ${result.outcome}${result.unreached ? ` (${result.unreached})` : ""}`);
          for (const problem of result.problems) console.log(`      ${problem}`);
          if (result.problems.length || !point.wants || result.killed === point.wants) break;
        }
      }
    }));
    const wanted = cases.filter(({ point }) => point.wants).map(({ scenario, point }) => ({ scenario, killed: point.wants }));
    const end = verdict(results, wanted);
    status = end.status;
    for (const { scenario, killed } of end.missing) console.log(`NOT REACHED  ${scenario}: no kill landed ${killed}`);
    const copies = new Set(results.flatMap((one) => one.olderCopies ?? []));
    if (copies.size) console.log(`the name is still in older copies of the session: ${[...copies].join(", ")} (#14035)`);
    console.log(`${results.filter((one) => one.outcome !== "restarted").length} kills, ${end.failed.length} failed, ${results.filter((one) => one.outcome === "deleted").length} deletions finished, ${results.filter((one) => one.outcome === "whole").length} profiles still whole, ${((Date.now() - started) / 1000).toFixed(0)} s`);
    if (report) {
      mkdirSync(resolve(report, ".."), { recursive: true });
      writeFileSync(report, `${JSON.stringify({ app, platform: process.platform, status, results }, null, 2)}\n`);
    }
  } finally {
    if (keep || status === 1) console.log(`kept ${root}`);
    else rmSync(root, { recursive: true, force: true });
  }
  return status;
}

async function main() {
  let values;
  try {
    ({ values } = parseArgs({ options: {
      app: { type: "string" }, jobs: { type: "string", default: "3" }, only: { type: "string", default: "" },
      report: { type: "string" }, keep: { type: "boolean", default: false }, help: { type: "boolean", short: "h", default: false },
    } }));
  } catch (problem) {
    console.error(`${problem.message}\n\n${USAGE}`);
    return 64;
  }
  if (values.help) { console.log(USAGE); return 0; }
  const jobs = Number(values.jobs);
  if (!values.app || !existsSync(values.app) || !Number.isInteger(jobs) || jobs < 1 || process.platform === "win32") {
    console.error(USAGE);
    return 64;
  }
  const refused = whyNotSafe(values.app);
  if (refused) {
    console.error(`Nothing was started: ${refused}.`);
    return 64;
  }
  for (const [name, code] of [["SIGINT", 130], ["SIGTERM", 143], ["SIGHUP", 129]]) process.once(name, () => { stopAll(); process.exit(code); });
  return run({ ...values, app: resolve(values.app), jobs });
}

if (!isMainThread && workerData?.scenario) parentPort.postMessage({ result: await attempt(workerData) });
else if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) process.exit(await main());
