import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { launch, listenerPids, sleep } from "../../../../scripts/lib/instance.mjs";
import { judgeLogin, LOGINS_END_MS, NEW_TAB_END_MS, PHASE_MS, keychainProblem, loginOf, loginSteps, resultLine, signatureOf, signatureProblem, storedUsernames, tryLogin } from "./lib/saved-login.mjs";

const [app, home, port, origin, createdFile, out, usedFile] = process.argv.slice(2);
if (!usedFile) {
  console.error("usage: node gpui-carryover.mjs <GPUI app> <home> <port> <origin> <created.json> <out.json> <used.json>");
  process.exit(64);
}
const bundleId = execFileSync("/usr/libexec/PlistBuddy", ["-c", "Print :CFBundleIdentifier", `${app}/Contents/Info.plist`]).toString().trim();
const docs = path.join(home, "Library/Application Support", bundleId);
const created = JSON.parse(fs.readFileSync(createdFile, "utf8")).read ?? {};
let doing = "starting it", instance = null;
setTimeout(() => { console.log(`FAIL  the GPUI app read the data  (no result in ${PHASE_MS / 1000} s; the last step was ${doing})`); instance?.kill("SIGKILL"); process.exit(3); }, PHASE_MS).unref();
const loginsEnd = sleep(LOGINS_END_MS);
const newTabEnd = sleep(NEW_TAB_END_MS);
if (listenerPids(port).length) { console.error(`gpui-carryover: port ${port} is taken`); process.exit(4); }

const loginPages = { Work: `${origin}/work.html`, Personal: `${origin}/page1.html` };
const savedLogins = Object.fromEntries(Object.entries(loginPages).map(([profile, url]) => {
  const login = loginOf([created[`${profile} passwords`]].flat()[0]);
  return [profile, login && { url, ...login }];
}));
const secrets = Object.values(savedLogins).map((login) => login?.password);
let failed = false;
const line = (ok, name, detail) => {
  console.log(resultLine(ok, name, detail, secrets));
  if (!ok) failed = true;
};
const unsafe = signatureProblem(signatureOf(app));
if (unsafe) {
  line(false, "the GPUI app uses the mock keychain", unsafe);
  process.exit(1);
}
const sha = (file) => createHash("sha256").update(fs.readFileSync(file)).digest("hex");
const topDocuments = () => fs.readdirSync(docs).filter((name) => /\.(json|nns)$/.test(name) && !name.startsWith(".") && fs.statSync(path.join(docs, name)).isFile());
const harnessFiles = new Set(["instance.json", "dev-eval-result.json"]);
const before = Object.fromEntries(topDocuments().filter((name) => !harnessFiles.has(name)).map((name) => [name, sha(path.join(docs, name))]));
line(!!before["session.json"], "the previous build left a session in the installed copy's folder", docs);

const report = { before, pages: {} };
try {
  instance = await launch(app, {
    data: docs, port, log: path.join(path.dirname(path.resolve(out)), "gpui.app.log"),
    env: { HOME: home, CFFIXED_USER_HOME: home, ARDIA_DATA_DIR: null }, switches: "--disable-backgrounding-occluded-windows",
  });
} catch (e) {
  line(false, "the GPUI app starts on the installed copy's folder, without ARDIA_DATA_DIR", e.message);
  fs.writeFileSync(out, JSON.stringify(report, null, 2));
  process.exit(1);
}
line(true, "the GPUI app starts on the installed copy's folder, without ARDIA_DATA_DIR", `pid ${instance.pid}`);
doing = "asking for its mock keychain";
const unconfirmed = await keychainProblem(instance);
line(!unconfirmed, "the GPUI app uses the mock keychain", unconfirmed);
if (unconfirmed) {
  instance.kill("SIGKILL");
  process.exit(1);
}
doing = "waiting for its tabs and reading their cookies";
await sleep(8000);

async function pageValue(urlPart, expression) {
  for (let i = 0; i < 30; i++) {
    const page = await instance.page(urlPart, { timeout: 0 }).catch(() => null);
    if (page) {
      const value = await page.send("Runtime.evaluate", { expression, returnByValue: true }).then((r) => r?.result?.value, () => undefined);
      page.close();
      if (value !== undefined) return value;
    }
    await sleep(500);
  }
  return null;
}
const pageTargets = async () => (await fetch(`http://127.0.0.1:${port}/json/list`).then((r) => r.json(), () => [])).filter((t) => t.type === "page").map((t) => t.url);
report.targets = await pageTargets();
line(report.targets.some((url) => url.includes("page1.html")), "the GPUI app restored and loaded the active carried-over tab", report.targets.join(", ") || "no page targets");
report.pages["Personal page"] = await pageValue("page1.html", `document.cookie + "; localStorage " + localStorage.getItem("p_ls")`);
if (report.targets.some((url) => url.includes("work.html"))) {
  report.pages["Work page"] = await pageValue("work.html", `document.cookie + "; localStorage " + localStorage.getItem("w_ls")`);
} else {
  console.log("INFO  the Work profile's tab isn't loaded at launch (its window shows Personal): its cookies are checked on disk here and read back through the engine by the previous build");
}

const triedProfiles = Object.keys(loginPages).filter((profile) => profile === "Personal" || report.targets.includes(loginPages[profile]));
const tried = {};
for (const profile of triedProfiles) if (savedLogins[profile]) tried[profile] = await tryLogin(instance, savedLogins[profile], { stop: loginsEnd, onStep: (step) => { doing = `${step} (${profile})`; } });
doing = "opening a new tab, quitting it and reading its files";

async function saveInNewTab() {
  const browser = await instance.browser();
  try {
    report.createdTarget = (await browser.send("Target.createTarget", { url: `${origin}/page3.html` }, { timeout: PHASE_MS })).targetId;
  } finally {
    browser.close();
  }
  return pageValue("page3.html", `document.cookie = "n_persist=yes; max-age=31536000; path=/"; document.cookie = "n_session=yes; path=/"; localStorage.setItem("n_ls", "yes"); document.cookie + "; localStorage " + localStorage.getItem("n_ls")`);
}
const gpuiEra = (await Promise.race([saveInNewTab().catch((error) => { report.createdTarget = error.message; }), newTabEnd])) ?? null;
const gpuiEraOk = typeof gpuiEra === "string" && /(^|; )n_persist=yes(;|$)/.test(gpuiEra) && /(^|; )n_session=yes(;|$)/.test(gpuiEra) && gpuiEra.endsWith("; localStorage yes");
line(gpuiEraOk, "the GPUI app opened a new tab and saved a cookie and localStorage in it", gpuiEra ?? report.createdTarget ?? "the browser gave no answer in time");
await sleep(4000);

execFileSync(process.env.CARRYOVER_QUIT, [String(instance.pid)]);
for (let i = 0; i < 60 && !instance.exited; i++) await sleep(500);
const quit = !!instance.exited;
if (!quit) instance.kill("SIGKILL");
line(quit, "the GPUI app quits on the quit Apple event");

const marker = (() => { try { return JSON.parse(fs.readFileSync(path.join(docs, "gpui-adopted.json"), "utf8")); } catch { return null; } })();
line(!!marker?.backup, "it kept a copy of the React Native documents before its first run", marker ? `${marker.files} files in ${marker.backup}` : "no gpui-adopted.json");
if (marker?.backup) {
  const kept = path.join(docs, marker.backup);
  const changed = Object.entries(before).filter(([name, digest]) => !fs.existsSync(path.join(kept, name)) || sha(path.join(kept, name)) !== digest).map(([name]) => name);
  line(!changed.length, "the copy is the React Native documents as they were", changed.join(", "));
}

const session = (() => { try { return fs.readFileSync(path.join(docs, "session.json"), "utf8"); } catch { return ""; } })();
const wantedTabs = (created.tabs ?? []).map((t) => t.replace(/^\S+ /, "")).filter((url) => url.startsWith(origin));
const missingTabs = wantedTabs.filter((url) => !session.includes(url));
line(wantedTabs.length > 0 && !missingTabs.length, "the GPUI app saved the carried-over tabs in its session", missingTabs.join(", ") || `${wantedTabs.length} tabs`);
const pinRow = (url) => {
  try {
    const tabs = JSON.parse(session).tabs ?? {};
    return Object.values(tabs).some((tab) => tab?.pin && (tab.url === url || tab.pinnedUrl === url));
  } catch {
    return false;
  }
};
const wantedPins = (created.pins ?? []).map((t) => t.replace(/^\S+ /, ""));
const missingPins = wantedPins.filter((url) => !pinRow(url));
line(wantedPins.length > 0 && !missingPins.length, "the GPUI app kept the pinned tabs", missingPins.join(", ") || wantedPins.join(", "));
const page3Saved = session.includes(`${origin}/page3.html`);
line(page3Saved, "the GPUI app saved the tab it opened in its session");
const wantedProfiles = created.profiles ?? [];
const missingProfiles = wantedProfiles.filter((name) => !session.includes(JSON.stringify(name)));
line(!missingProfiles.length, "and the profiles", missingProfiles.join(", ") || wantedProfiles.join(", "));

const engine = path.join(docs, "Chromium");
const localState = (() => { try { return JSON.parse(fs.readFileSync(path.join(engine, "Local State"), "utf8")); } catch { return {}; } })();
const engineProfiles = Object.keys(localState.profile?.info_cache ?? {}).sort();
line(engineProfiles.length >= 2, "the engine kept both profile folders", engineProfiles.join(", "));
const sqlite = (db, query) => { try { return execFileSync("sqlite3", ["-readonly", `file:${db}?immutable=1`, query]).toString().trim().split("\n").filter(Boolean); } catch { return []; } };
const logins = engineProfiles.flatMap((dir) => sqlite(path.join(engine, dir, "Login Data"), "select username_value from logins").map((user) => `${dir} ${user}`));
line(logins.some((l) => l.endsWith(" alice")) && logins.some((l) => l.endsWith(" bob")), "saved logins are still in the engine profiles", logins.join(", "));
const stored = storedUsernames(engine, engineProfiles, origin);
for (const profile of triedProfiles) {
  const login = savedLogins[profile];
  const problem = judgeLogin({ stored: stored.includes(login?.username), ...tried[profile] }, login);
  line(!problem, `the GPUI app fills in the password the previous build saved in the ${profile} profile`, problem);
  console.log(`INFO  the GPUI app, ${profile} login: ${loginSteps(tried[profile])}`);
}
if (!triedProfiles.includes("Work")) console.log("INFO  the Work profile's password is NOT TESTED here: its tab isn't loaded at launch, so only its saved login was looked for");
const cookies = engineProfiles.flatMap((dir) => sqlite(path.join(engine, dir, "Cookies"), "select name from cookies").map((name) => `${dir} ${name}`));
line(cookies.some((c) => c.endsWith(" p_persist")) && cookies.some((c) => c.endsWith(" w_persist")), "cookies are still in the engine profiles", cookies.filter((c) => /_persist$/.test(c)).join(", "));
for (const [key, value] of Object.entries(report.pages)) {
  const was = String(created[key] ?? "").replace(/\w+_session=yes; /g, "");
  line(String(value ?? "").replace(/\w+_session=yes; /g, "") === was, `${key}'s cookies and localStorage, read in the GPUI app`, value);
}
if (!Object.keys(report.pages).length) console.log(`INFO  no carried-over page was loaded at launch, so its cookies were checked on disk only (${report.targets.length} page targets)`);

const used = { read: { ...created } };
if (page3Saved) used.read.tabs = [...(created.tabs ?? []), `Personal ${origin}/page3.html`].sort();
if (gpuiEraOk) {
  used.read["New build page"] = gpuiEra;
  if (typeof created["Personal page"] === "string") used.read["Personal page"] = created["Personal page"].replace("; localStorage", "; n_persist=yes; n_session=yes; localStorage");
}
fs.writeFileSync(usedFile, JSON.stringify(used, null, 2));
report.marker = marker;
report.logins = logins;
report.engineProfiles = engineProfiles;
fs.writeFileSync(out, JSON.stringify(report, null, 2));
process.exit(failed ? 1 : 0);
