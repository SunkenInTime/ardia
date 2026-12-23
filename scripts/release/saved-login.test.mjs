import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { testFolder } from "../lib/test-folder.mjs";

const scripts = fileURLToPath(new URL("../../.agents/skills/release/scripts/", import.meta.url));
const { commandLineProblem, judgeLogin, loginOf, madeUpLogin, resultLine, scrubbed, signatureProblem, tryLogin } = await import(join(scripts, "lib/saved-login.mjs"));
const saved = { url: "http://127.0.0.1:9/page1.html", username: "carry-1", password: "made-up-1" };

test("only the saved password itself passes, and every other outcome says plainly what is wrong", () => {
  assert.equal(judgeLogin({ stored: true, filled: { username: "carry-1", password: "made-up-1" } }, saved), null);
  for (const [seen, problem] of [
    [{ stored: true, filled: { username: "carry-1", password: "other" } }, /there, but it gave back a different password/],
    [{ stored: true, filled: { username: "someone", password: "made-up-1" } }, /another username/],
    [{ stored: true, filled: null, listed: false }, /there, but its password can't be read/],
    [{ stored: true, filled: null, listed: true }, /isn't proven readable/],
    [{ stored: true, filled: null }, /its password wasn't read/],
    [{ stored: false, filled: null }, /is gone/],
    [{ stored: true, untested: "NOT TESTED: the login page isn't open" }, /^NOT TESTED/],
  ]) assert.match(judgeLogin(seen, saved), problem);
  assert.match(judgeLogin({ stored: true, filled: null }, null), /^NOT TESTED/);
});

test("nothing starts without an ad hoc signature, and nothing is saved or read without the mock keychain", () => {
  assert.equal(signatureProblem("Identifier=x\nSignature=adhoc\n"), null);
  for (const signature of ["", "Signature size=9012\nAuthority=Developer ID Application: Ardia\n"]) assert.match(signatureProblem(signature), /real keychain/);
  assert.equal(commandLineProblem("/x/ardia --user-data-dir=/x --use-mock-keychain --ardia-background"), null);
  assert.match(commandLineProblem("/x/ardia --user-data-dir=/x"), /doesn't run on the mock keychain/);
  assert.match(commandLineProblem(""), /didn't say how it was started/);
  for (const name of ["gpui-carryover.mjs", "gpui-update-carryover.mjs"]) {
    const source = readFileSync(join(scripts, name), "utf8");
    const steps = ["signatureProblem(signatureOf(app))", "await launch(app", "await keychainProblem(instance)", "await tryLogin(instance"].map((step) => source.indexOf(step));
    assert.ok(steps.every((at, n) => at > (steps[n - 1] ?? 0)), `${name}: ${steps}`);
  }
});

test("the login is tried before a new tab hides its page, where the form would stay empty", () => {
  const source = readFileSync(join(scripts, "gpui-carryover.mjs"), "utf8");
  const [login, newTab] = ["await tryLogin(instance", "Target.createTarget"].map((step) => source.indexOf(step));
  assert.ok(login > 0 && newTab > login, `login step at ${login}, new tab at ${newTab}`);
  assert.equal(source.split("Target.createTarget").length, 2);
  assert.match(source, /const loginPages = \{ Work: [^,]+, Personal: [^,]+ \};/, "Personal is tried last, because a new tab opens in the window used last");
});

test("both scripts refuse an app that isn't signed ad hoc before they start it", { skip: process.platform !== "darwin" && "needs a Mac" }, () => {
  const dir = testFolder("saved-login-");
  const app = join(dir, "Ardia.app");
  mkdirSync(join(app, "Contents"), { recursive: true });
  writeFileSync(join(app, "Contents/Info.plist"), `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.ardia.browser.unsigned</string></dict></plist>`);
  mkdirSync(join(dir, "home/Library/Application Support/com.ardia.browser.unsigned"), { recursive: true });
  writeFileSync(join(dir, "created.json"), JSON.stringify({ read: {} }));
  const files = [join(dir, "created.json"), join(dir, "out.json")];
  for (const args of [
    ["gpui-update-carryover.mjs", "create", app, join(dir, "home"), "1", "http://127.0.0.1:9", "-", files[1]],
    ["gpui-carryover.mjs", app, join(dir, "home"), "1", "http://127.0.0.1:9", ...files, join(dir, "used.json")],
  ]) {
    const run = spawnSync(process.execPath, [join(scripts, args[0]), ...args.slice(1)], { encoding: "utf8", timeout: 30_000 });
    assert.equal(run.status, 1, run.stdout + run.stderr);
    assert.match(run.stdout, /FAIL {2}.*uses the mock keychain {2}\(the app isn't signed ad hoc/);
    assert.doesNotMatch(run.stdout, /starts on the installed copy's folder/);
  }
});

test("a password never reaches a printed line", () => {
  const { username, password } = madeUpLogin();
  assert.notEqual(madeUpLogin().password, password);
  assert.equal(scrubbed(`x ${password} ${username}`, [password, undefined]), `x [hidden] ${username}`);
  const cutThrough = resultLine(false, "a check", `${"x".repeat(210)}${password}`, [password]);
  assert.ok(!cutThrough.includes(password.slice(0, 4)), cutThrough);
  assert.deepEqual(loginOf("alice pw-personal-123"), { username: "alice", password: "pw-personal-123" });
  for (const unread of ["alice undefined", "alice", "", undefined]) assert.equal(loginOf(unread), null);
});

function pretendBuild({ keeps = (password) => password, readable = true, open = true }) {
  let entry = { username: saved.username, password: keeps(saved.password) };
  let at = saved.url;
  let stale = false;
  const seen = [];
  const page = {
    close() {},
    async send(method, params) { seen.push(method); if (method === "Page.navigate") at = params.url; if (method === "Page.reload") setTimeout(() => (stale = false), 150); },
    async eval(expression) {
      if (expression.includes("addPassword(")) { entry = { username: saved.username, password: keeps(saved.password) }; return true; }
      if (expression.includes("getCredentialGroups")) return readable;
      if (expression.includes("typeof globalThis.chrome")) return at.startsWith("chrome:");
      if (expression.includes("location.href")) return at === saved.url;
      if (expression === "globalThis.beforeReload = true") return (stale = true);
      if (expression.includes(":autofill")) return readable && !stale;
      return seen.includes("Input.dispatchMouseEvent") && !stale ? entry : { username: "", password: "" };
    },
  };
  return { seen, address: () => at, instance: { page: async (match) => { if (open && match({ url: at })) return page; throw new Error("no page"); } } };
}

test("a build that saves and fills the login passes, and leaves the tab on its page", async () => {
  const build = pretendBuild({});
  const tried = await tryLogin(build.instance, saved, { save: true });
  assert.equal(judgeLogin({ stored: true, ...tried }, saved), null);
  assert.equal(build.address(), saved.url);
});

test("a build that gives back another password fails, and one whose login page isn't open is not tested", async () => {
  const other = await tryLogin(pretendBuild({ keeps: () => "other" }).instance, saved);
  assert.match(judgeLogin({ stored: true, ...other }, saved), /different password/);
  const closed = await tryLogin(pretendBuild({ open: false }).instance, saved);
  assert.match(judgeLogin({ stored: true, ...closed }, saved), /^NOT TESTED: the login page isn't open$/);
});

test("a build that can't read the password fails and says so", async () => {
  const build = pretendBuild({ readable: false });
  const tried = await tryLogin(build.instance, saved, { waitMs: 300 });
  assert.match(judgeLogin({ stored: true, ...tried }, saved), /can't be read/);
  assert.equal(build.address(), saved.url);
});
