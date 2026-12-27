import { execFileSync, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import path from "node:path";
import { sleep } from "../../../../../scripts/lib/instance.mjs";

const BEAT_MS = 100;
const ANSWERS = { engine: 400, reply: 100, passwordPage: 300, form: 200, click: 50 };
const NO_LIMIT_OF_ITS_OWN = { timeout: 600_000 };
const PASSWORD_FIELD = `document.querySelector("input[type=password]")`;

export const madeUpLogin = () => ({ username: `carry-${randomBytes(4).toString("hex")}`, password: `made-up-${randomBytes(12).toString("hex")}` });

export function loginOf(revealed) {
  const [username, ...rest] = String(revealed ?? "").split(" ");
  const password = rest.join(" ");
  return username && password && password !== "undefined" ? { username, password } : null;
}

export const scrubbed = (text, secrets) => secrets.filter(Boolean).reduce((left, secret) => left.replaceAll(secret, "[hidden]"), String(text));

export const resultLine = (ok, name, detail, secrets) => `${ok ? "PASS" : "FAIL"}  ${scrubbed(name, secrets)}${detail ? `  (${scrubbed(detail, secrets).slice(0, 220)})` : ""}`;

export const signatureProblem = (signature) =>
  /^Signature=adhoc$/m.test(signature) ? null : "the app isn't signed ad hoc, so it would use the real keychain; it wasn't started";

export function commandLineProblem(commandLine, why) {
  if (String(commandLine ?? "").split(/\s+/).includes("--use-mock-keychain")) return null;
  return `${commandLine ? "the engine doesn't run on the mock keychain" : `the engine didn't say how it was started${why ? ` (${why})` : ""}`}, so no password was saved or read`;
}

export const signatureOf = (app) => spawnSync("codesign", ["-dvv", app], { encoding: "utf8", timeout: 30_000 }).stderr ?? "";

export async function engineCommandLine(instance, options = {}) {
  const browser = await instance.browser();
  try {
    const asked = browser.send("SystemInfo.getInfo", {}, NO_LIMIT_OF_ITS_OWN);
    return (await new Visit(null, browser, options).reply("asking how it was started", asked, { left: ANSWERS.engine }, ANSWERS.engine)).commandLine;
  } finally {
    browser.close();
  }
}

export async function keychainProblem(instance, options) {
  let why;
  const commandLine = await engineCommandLine(instance, options).catch((error) => { why = error.message; });
  return commandLineProblem(commandLine, why);
}

const giveUp = (step, why) => Object.assign(new Error(`${step}: ${why}`), { final: true });
const browserGone = (step) => (error) => { throw giveUp(step, error.message); };
const inTime = (step, stop, ...work) => Promise.race([...work, ...(stop ? [stop.then(() => { throw giveUp(step, "stopped, to leave time for the other checks"); })] : [])]);

class Visit {
  constructor(page, browser, { pause = sleep, onStep = () => {}, stop } = {}) {
    Object.assign(this, { page, browser, pause, onStep, stop });
  }
  beat() {
    this.beating ??= (async () => {
      await this.browser.send("Browser.getVersion", {}, NO_LIMIT_OF_ITS_OWN);
      await this.pause(BEAT_MS);
    })().finally(() => { this.beating = null; });
    return this.beating;
  }
  async spend(budget, step) {
    await inTime(step, this.stop, this.beat().catch(browserGone(step)));
    budget.left -= 1;
  }
  async reply(step, work, budget = { left: ANSWERS.reply }, most = ANSWERS.reply) {
    this.onStep(step);
    const last = Math.max(0, budget.left - most);
    const given = budget.left - last;
    let settled = null;
    const answer = work.then((value) => { settled = { value }; }, (error) => { settled = { error }; });
    while (!settled && budget.left > last) {
      const beat = this.beat().then(() => true, browserGone(step));
      beat.catch(() => {});
      const passed = await inTime(step, this.stop, answer, beat);
      if (passed) budget.left -= 1;
    }
    if (!settled) throw new Error(`${step}: the ${this.page ? "page" : "engine"} gave no answer while the browser answered ${given} times`);
    if (settled.error) throw new Error(`${step}: ${settled.error.message}`);
    return settled.value;
  }
  send(step, method, params = {}) { return this.reply(step, this.page.send(method, params, NO_LIMIT_OF_ITS_OWN)); }
  eval(step, expression, budget) { return this.reply(step, this.page.eval(expression, NO_LIMIT_OF_ITS_OWN), budget); }
  async until(step, answers, expression) {
    for (const budget = { left: answers }; budget.left > 0;) {
      const value = await this.eval(step, expression, budget).catch((error) => { if (error.final) throw error; return null; });
      if (value) return value;
      if (budget.left > 0) await this.spend(budget, step);
    }
    return null;
  }
}

async function opened(opening, waited) {
  try {
    return await waited;
  } catch (error) {
    opening.then((late) => late?.close(), () => {});
    throw error;
  }
}

async function tabAt(instance, url, options, work) {
  const step = "finding the login page";
  options.onStep?.(step);
  const opening = instance.browser();
  const browser = await opened(opening, inTime(step, options.stop, opening.catch(browserGone(step))));
  try {
    let page = null;
    for (const budget = { left: ANSWERS.reply }; !page && budget.left > 0;) {
      const visit = new Visit(null, browser, options);
      const looking = instance.page((target) => target.url === url, { timeout: 0 }).catch(() => null);
      page = await opened(looking, visit.reply(step, looking, budget));
      if (!page) await visit.spend(budget, step);
    }
    if (!page) throw new Error("the login page isn't open");
    try {
      return await work(new Visit(page, browser, options));
    } finally {
      page.close();
    }
  } finally {
    browser.close();
  }
}

const onPasswordPage = (instance, url, options, work) => tabAt(instance, url, options, async (visit) => {
  await visit.send("opening the password page", "Page.navigate", { url: "chrome://password-manager/passwords" });
  const back = async () => {
    await visit.send("going back to the login page", "Page.navigate", { url });
    await visit.until("loading the login page again", ANSWERS.reply, `location.href === ${JSON.stringify(url)} && document.readyState === "complete"`);
  };
  let result;
  try {
    if (!(await visit.until("loading the password page", ANSWERS.passwordPage, `typeof globalThis.chrome?.passwordsPrivate?.addPassword === "function"`))) throw new Error("the password page didn't load");
    result = await work(visit);
  } catch (error) {
    await back().catch(() => {});
    throw error;
  }
  await back();
  return result;
});

export function saveLogin(instance, url, login, options = {}) {
  const entry = JSON.stringify({ url, username: login.username, password: login.password, note: "", useAccountStore: false });
  return onPasswordPage(instance, url, options, async (visit) => {
    if (await visit.eval("saving the login", `chrome.passwordsPrivate.addPassword(${entry}).then(() => true, () => false)`)) return;
    throw new Error("the password page didn't take the login");
  });
}

export function listsLogin(instance, url, username, options = {}) {
  const listed = `chrome.passwordsPrivate.getCredentialGroups().then((groups) => groups.some((group) => group.entries.some((entry) => entry.username === ${JSON.stringify(username)})))`;
  return onPasswordPage(instance, url, options, (visit) => visit.eval("listing the saved logins", listed)).catch(() => null);
}

const MARKED = `!globalThis.beforeReload && document.readyState === "complete" && !!${PASSWORD_FIELD}?.matches(":autofill")`;
const PAINTED = `performance.getEntriesByType("paint").some((entry) => entry.name === "first-contentful-paint")`;
const WATCH_CLICKS = `addEventListener("mousedown", () => { globalThis.clickArrived = true; }, true)`;
const SHOWN = `[document.readyState, document.visibilityState, ${PASSWORD_FIELD} ? "with the login form" : "without a login form"].join(", ")`;

export const filledLogin = (instance, url, { answers = ANSWERS.form, ...options } = {}) => tabAt(instance, url, options, async (visit) => {
  const began = Date.now();
  const seen = {};
  const reached = async (step, wanted, expression) => {
    if (!(await visit.until(`waiting for the login form to be ${step}`, wanted, expression))) return false;
    seen[step] = Date.now() - began;
    return true;
  };
  let login = null;
  await visit.eval("marking the login page", "globalThis.beforeReload = true");
  await visit.send("reloading the login page", "Page.reload");
  if ((await reached("filled", answers, MARKED)) && (await reached("painted", answers, PAINTED))) {
    await visit.eval("watching for the click", WATCH_CLICKS);
    for (const type of ["mousePressed", "mouseReleased"]) await visit.send("clicking the login page", "Input.dispatchMouseEvent", { type, x: 20, y: 20, button: "left", clickCount: 1 });
    if (await reached("clicked", ANSWERS.click, "globalThis.clickArrived === true")) login = await visit.until("reading the login form", ANSWERS.click, `(() => {
      const read = { username: document.querySelector("[name=username]").value, password: ${PASSWORD_FIELD}.value };
      return read.password ? read : null;
    })()`);
  }
  if (login) seen.read = Date.now() - began;
  else seen.page = (await visit.eval("looking at the login page", SHOWN).catch(() => null)) ?? "no answer";
  return { login, seen };
});

export const PHASE_MS = 300_000;
export const LOGINS_END_MS = PHASE_MS - 75_000;
export const NEW_TAB_END_MS = PHASE_MS - 50_000;

export async function tryLogin(instance, login, { save = false, ...options } = {}) {
  try {
    if (save) await saveLogin(instance, login.url, login, options);
    const { login: filled, seen } = await filledLogin(instance, login.url, options);
    return { filled, seen, listed: filled ? null : await listsLogin(instance, login.url, login.username, options) };
  } catch (error) {
    return { untested: `NOT TESTED: ${error.message}` };
  }
}

export const preparing = (problem) => (problem?.startsWith("NOT TESTED") ? `preparing with the previous build failed, which says nothing about the new one; ${problem}` : problem);

export function loginSteps({ seen } = {}) {
  if (!seen) return "no step was reached";
  const steps = ["filled", "painted", "clicked", "read"].map((step) => (seen[step] === undefined ? `not ${step}` : `${step} after ${seen[step]} ms`));
  return `${steps.join(", ")}${seen.page ? `; the page: ${seen.page}` : ""}`;
}

function unreadReason(seen) {
  if (seen?.filled === undefined) return "but the login form stayed empty";
  if (seen.painted === undefined) return "and the login form was filled, but its page was never painted, so no click could reach it";
  if (seen.clicked === undefined) return "and the login form was filled, but the click that lets a page read it never arrived";
  return "and the login form was filled and clicked, but the page couldn't read it";
}

export function judgeLogin({ stored, filled, seen, listed = null, untested = null }, wanted) {
  if (!wanted) return "NOT TESTED: there is no saved login from the previous build to compare with";
  if (untested) return untested;
  if (filled) {
    if (filled.password !== wanted.password) return "the saved login is there, but it gave back a different password";
    return filled.username === wanted.username ? null : "the password is right, but it came with another username";
  }
  if (!stored) return "the saved login is gone";
  if (listed === false) return "the saved login is there, but its password can't be read";
  if (listed) return `the saved login is there and listed, ${unreadReason(seen)}, so its password isn't proven readable`;
  return `the saved login is there, ${unreadReason(seen)}, so its password wasn't read`;
}

export function storedUsernames(engine, profiles, origin) {
  const query = `select username_value from logins where signon_realm like '${new URL(origin).origin}%'`;
  return profiles.flatMap((dir) => {
    try {
      return execFileSync("sqlite3", ["-readonly", `file:${path.join(engine, dir, "Login Data")}?immutable=1`, query], { stdio: ["ignore", "pipe", "ignore"] }).toString().split("\n").filter(Boolean);
    } catch {
      return [];
    }
  });
}
