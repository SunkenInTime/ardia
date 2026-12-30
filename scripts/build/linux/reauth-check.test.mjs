import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import * as check from "./reauth-check.mjs";
import { CODE_BOX, ENGINE_ANSWER, KEYRING_SESSION, LOGIN_PASSWORD_ENV, OWNER_CHECK, askedAgain, codeDrawn, columnsTyped, droppedError, findField, gapLine, launchPlan, middleOf, noWindow, parseArgs, questionDropped, report, runCheck, settingsOrigin, typingProblem, viewableWindow } from "./reauth-check.mjs";
import { RUN_MARKER, XVFB_ARGS } from "./smoke.mjs";
import { FORM_FILLED } from "../../password-edit-check.mjs";
import { fakeApp, makeTempDir } from "./smoke-fixtures.mjs";

test("parseArgs takes one of --app and --package and an --out", () => {
  assert.match(parseArgs(["--package", "a.AppImage", "--out", "o", "--no-sandbox"]).pkg, /a\.AppImage$/);
  for (const argv of [["--out", "o"], ["--app", "d", "--package", "p", "--out", "o"], ["--app", "d"], ["--app", "--out", "o"], ["--app", "d", "--out", "o", "--wayland"]]) {
    assert.throws(() => parseArgs(argv), Error, argv.join(" "));
  }
});

test("launchPlan runs a foreground Ardia in its own D-Bus session and keyring, with no system bus", () => {
  const base = { PATH: "/bin", ARDIA_BACKGROUND: "1", DBUS_SESSION_BUS_ADDRESS: "unix:path=/run/user/1/bus", XDG_DATA_HOME: "/home/me/.local/share", GNOME_KEYRING_CONTROL: "/run/user/1/keyring", ARDIA_LOG: "warn", [LOGIN_PASSWORD_ENV]: "secret12" };
  const { command, args, env } = launchPlan({ launcher: "/pkg/AppRun", args: ["--no-onboarding"], scratch: "/s", dataDir: "/s/data", marker: "m1", base });
  assert.equal(command, "xvfb-run");
  assert.deepEqual(args, [...XVFB_ARGS, KEYRING_SESSION, "/pkg/AppRun", "--no-onboarding"]);
  assert.equal(KEYRING_SESSION, fileURLToPath(new URL("./keyring-session", import.meta.url)));
  assert.deepEqual([env.DBUS_SYSTEM_BUS_ADDRESS, env.ARDIA_DATA_DIR, env.ARDIA_TEST_INPUT, env.HOME, env[RUN_MARKER]], ["unix:path=/s/no-system-bus", "/s/data", "1", "/s/home", "m1"]);
  for (const name of ["ARDIA_BACKGROUND", "DBUS_SESSION_BUS_ADDRESS", "XDG_DATA_HOME", "GNOME_KEYRING_CONTROL", "ARDIA_LOG", LOGIN_PASSWORD_ENV]) assert.equal(name in env, false, name);
});

test("launchPlan execs a native launcher and a launcher script alike inside the keyring session", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "reauth-launch-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const tool = (name, body) => {
    writeFileSync(join(dir, name), `#!/bin/sh\n${body}\n`);
    chmodSync(join(dir, name), 0o755);
  };
  tool("dbus-run-session", '[ "$1" = -- ] || exit 90\nshift\nexec "$@"');
  tool("gnome-keyring-daemon", "cat >/dev/null");
  tool("AppRun", 'printf "script:%s" "$*"');
  const run = (launcher) => {
    const { args } = launchPlan({ launcher, args: ["--no-onboarding"], scratch: dir, dataDir: join(dir, "data"), marker: "m1", base: {} });
    const [session, ...rest] = args.slice(XVFB_ARGS.length);
    return spawnSync(session, rest, { encoding: "utf8", env: { PATH: `${dir}:${process.env.PATH}` } });
  };
  const native = run("/bin/echo");
  assert.equal(native.status, 0, native.stderr);
  assert.equal(native.stdout, "--no-onboarding\n");
  const script = run(join(dir, "AppRun"));
  assert.equal(script.status, 0, script.stderr);
  assert.equal(script.stdout, "script:--no-onboarding");
});

test("viewableWindow and settingsOrigin read xwininfo", () => {
  const info = `xwininfo: Window id: 0x200009 "Confirm It's You"\n  Absolute upper-left X:  600\n  Absolute upper-left Y:  393\n  Width: 400\n  Height: 214\n  Map State: IsViewable\n`;
  assert.deepEqual(viewableWindow(info), { id: "0x200009", x: 600, y: 393, width: 400, height: 214 });
  assert.equal(viewableWindow(info.replace("IsViewable", "IsUnMapped")), null);
  assert.equal(viewableWindow('xwininfo: error: No window with name "Confirm It\'s You" exists!'), null);
  const tree = '     0x200009 "Confirm It\'s You": ()  400x214+600+393  +600+393\n     0x1000004 "Settings": ("ardia-settings" "ardia-settings")  900x660+0+0  +190+182\n';
  assert.deepEqual(settingsOrigin(tree), { x: 190, y: 182 });
  assert.equal(settingsOrigin('     0x1000001 "New Tab": ("ardia" "ardia")  1280x820+160+90  +160+90\n'), null);
});

test("codeDrawn tells a drawn code from the Show Code placeholder in dark and light themes", () => {
  const origin = { x: 5, y: 7 };
  const width = origin.x + CODE_BOX.x + CODE_BOX.width + 5;
  const frame = (background, ink, paint) => {
    const pixels = Buffer.alloc(width * (origin.y + CODE_BOX.y + CODE_BOX.height + 5) * 3, background);
    for (let y = 0; y < CODE_BOX.height; y += 1) {
      for (let x = 0; x < CODE_BOX.width; x += 1) {
        const at = ((origin.y + CODE_BOX.y + y) * width + origin.x + CODE_BOX.x + x) * 3;
        if (paint(x, y)) pixels.fill(ink, at, at + 3);
      }
    }
    return { width, pixels };
  };
  const modules = (x, y) => (Math.floor(x / 6) + Math.floor(y / 6)) % 2 === 0;
  const label = (x, y) => y > 90 && y < 100 && x > 60 && x < 130;
  assert.equal(codeDrawn(frame(0, 255, modules), origin), true);
  assert.equal(codeDrawn(frame(40, 235, label), origin), false);
  assert.equal(codeDrawn(frame(230, 20, label), origin), false);
  assert.equal(codeDrawn(frame(230, 230, () => true), origin), false);
});

const LAYOUTS = [
  { font: "Liberation Sans", top: 418, height: 187, field: { y: 490, height: 38 }, bullets: { y: 507, height: 4, width: 4, pitch: 5 } },
  { font: "DejaVu Sans", top: 405, height: 214, field: { y: 500, height: 40 }, bullets: { y: 517, height: 4, width: 4, pitch: 8 } },
  { font: "URW Bookman", top: 412, height: 200, field: { y: 499, height: 37 }, bullets: { y: 513, height: 5, width: 6, pitch: 6 } },
  { font: "Noto Sans", top: 397, height: 229, field: { y: 504, height: 41 }, bullets: { y: 523, height: 3, width: 3, pitch: 5 } },
  { font: "Noto Sans with a taller dialog (#18519)", top: 375, height: 274, field: { y: 521, height: 41 }, bullets: { y: 540, height: 3, width: 3, pitch: 5 } },
];
const LOOKS = { light: { page: 230, back: 246, ring: 90, field: 255, ink: 0, button: 200 }, dark: { page: 50, back: 40, ring: 170, field: 40, ink: 230, button: 90 } };

function dialogFrame({ top, height, field, bullets }, look, typed, { caret = true, ring = true } = {}) {
  const [width, rows] = [1280, 1024];
  const pixels = Buffer.alloc(width * rows * 3, look.page);
  const fill = (x, y, w, h, value) => {
    for (let row = y; row < y + h; row += 1) pixels.fill(value, (row * width + x) * 3, (row * width + x + w) * 3);
  };
  fill(440, top, 400, height, look.back);
  fill(460, field.y - 30, 300, 12, look.ink);
  if (ring) {
    fill(460, field.y, 360, field.height, look.ring);
    fill(462, field.y + 2, 356, field.height - 4, look.field);
  }
  for (let n = 0; n < typed; n += 1) fill(471 + n * bullets.pitch, bullets.y, bullets.width, bullets.height, look.ink);
  if (caret) fill(470 + typed * bullets.pitch, field.y + 11, 1, field.height - 22, look.ink);
  fill(676, top + height - 55, 78, 34, look.button);
  fill(762, top + height - 55, 78, 34, look.button);
  return { image: { width, height: rows, pixels }, window: { id: "0x1", x: 440, y: top, width: 400, height } };
}

test("findField finds the password field by its frame under every font, dialog height and theme (#18519)", () => {
  for (const [theme, look] of Object.entries(LOOKS)) {
    for (const layout of LAYOUTS) {
      const { image, window } = dialogFrame(layout, look, 0);
      const field = findField(image, window);
      assert.deepEqual(field, { x: 460, y: layout.field.y, width: 360, height: layout.field.height }, `${layout.font}, ${theme}`);
      const { x, y } = middleOf(field);
      assert.ok(x > 460 && x < 820 && y > layout.field.y && y < layout.field.y + layout.field.height, layout.font);
      assert.equal(findField(dialogFrame(layout, look, 0, { ring: false }).image, window), null, `${layout.font}, ${theme}: nothing drawn yet`);
    }
  }
});

test("a typed password counts under every font, and an empty or half-typed field still fails (#18519)", () => {
  const text = "wrong0123456789ab";
  for (const look of Object.values(LOOKS)) {
    for (const layout of LAYOUTS) {
      const { image: empty, window } = dialogFrame(layout, look, 0);
      const field = findField(empty, window);
      const problem = (typed, options) => typingProblem(text, columnsTyped(empty, dialogFrame(layout, look, typed, options).image, field));
      assert.equal(problem(text.length), null, layout.font);
      assert.match(problem(0) ?? "", /never reached the field \(0 columns/, layout.font);
      assert.match(problem(0, { caret: false }) ?? "", /never reached the field \(1 columns/, `${layout.font}: a blinking cursor is no typing`);
      assert.match(problem(4) ?? "", /never reached the field/, `${layout.font}: four characters aren't all of them`);
    }
  }
});

test("only what changes inside the field counts as typing", () => {
  const { image: empty, window } = dialogFrame(LAYOUTS[0], LOOKS.light, 0);
  const elsewhere = dialogFrame(LAYOUTS[0], LOOKS.light, 0).image;
  elsewhere.pixels.fill(0, (560 * 1280 + 440) * 3, (600 * 1280 + 840) * 3);
  assert.equal(columnsTyped(empty, elsewhere, findField(empty, window)), 0);
});

test("the checks aim at the password field they found, never at a share of the dialog's height (#18519)", () => {
  for (const path of ["./reauth-check.mjs", "../../password-edit-check.mjs"]) {
    const source = readFileSync(new URL(path, import.meta.url), "utf8");
    assert.match(source, /clickX11\(display, middleOf\(field\), 1\)/, path);
    assert.doesNotMatch(source, /\.height \* 0?\.\d/, path);
  }
});

test("a wrong password passes only when its typing was measured, even if the question closed first", () => {
  const source = readFileSync(new URL("./reauth-check.mjs", import.meta.url), "utf8");
  const between = source.slice(source.indexOf("const problem = typingProblem(wrong, columns);"), source.indexOf("PASS  wrong-password:"));
  assert.match(between, /if \(field && problem\) throw[^]*failIfDropped\([^]*\n {10}if \(problem\) throw/);
});

test("the saved password check waits for the login page instead of failing before its form is there", () => {
  const filled = (field) => new Function("document", `return ${FORM_FILLED}`)({ querySelector: () => field });
  assert.deepEqual([null, { matches: () => false }, { matches: () => true }].map(filled), [false, false, true]);
});

test("the owner check lines the check reads are the ones linux_reauth.rs writes", () => {
  const reauth = readFileSync(new URL("../../../crates/app/src/sync_engine/actions/platform/linux_reauth.rs", import.meta.url), "utf8");
  assert.ok(reauth.includes('"[sync] device owner check on Linux: the engine answered {answer:?}"'));
  assert.match(reauth, /enum EngineAnswer \{\s+Granted,\s+Denied,\s+Unanswered,\s+\}/);
  const log = "x [sync] device owner check unavailable on Linux: no bus\ny [sync] device owner check on Linux: the engine answered Denied\nz other\n";
  const lines = log.match(OWNER_CHECK);
  assert.equal(lines.length, 2);
  assert.deepEqual(lines.map((line) => ENGINE_ANSWER.exec(line)?.[1]), [undefined, "Denied"]);
});

test("only a refused question the log proves the engine dropped is a gap (#13236)", () => {
  const reauth = readFileSync(new URL("../../../crates/app/src/sync_engine/actions/platform/linux_reauth.rs", import.meta.url), "utf8");
  assert.ok(reauth.includes('"[sync] device owner check refused by the engine on Linux: {problem}"'));
  const answer = (name) => `[sync] device owner check on Linux: the engine answered ${name}`;
  const lost = "[sync] device owner check refused by the engine on Linux: ac_sync_owner_confirm: no reply";
  const read = (...lines) => {
    const checks = lines.join("\n").match(OWNER_CHECK) ?? [];
    return { checks, answers: checks.map((line) => ENGINE_ANSWER.exec(line)?.[1]).filter(Boolean) };
  };
  const cancelled = answer("Denied");
  assert.equal(questionDropped({ ...read(lost, answer("Denied")), answered: 0 }), true);
  assert.equal(questionDropped({ ...read(cancelled, lost, answer("Denied")), answered: 1 }), true);
  for (const [why, lines, answered] of [
    ["denied with no lost reply", [cancelled, answer("Denied")], 1],
    ["a wrong password accepted", [cancelled, answer("Granted")], 1],
    ["granted after a lost reply", [cancelled, lost, answer("Granted")], 1],
    ["not answered", [cancelled, lost, answer("Unanswered")], 1],
    ["another engine error", [cancelled, lost.replace("no reply", "profile not loaded"), answer("Denied")], 1],
    ["an earlier question's lost reply", [lost, cancelled, answer("Denied")], 1],
    ["an earlier question granted", [answer("Granted"), lost, answer("Denied")], 1],
    ["no answer yet", [cancelled, lost], 1],
    ["more answers than questions", [cancelled, lost, answer("Denied")], 0],
    ["no owner check at all", [], 0],
  ]) {
    assert.equal(questionDropped({ ...read(...lines), answered }), false, why);
  }
});

test("a drawn code, a missing dialog and every other error stay failures even where the gap is allowed", () => {
  const dropped = droppedError("wrong-password", { asked: true, codeShown: false });
  assert.match(gapLine(dropped, true), /^GAP {3}wrong-password: .*issues\/13236$/);
  assert.equal(gapLine(dropped, false), null);
  for (const error of [
    droppedError("wrong-password", { asked: true, codeShown: true }),
    droppedError("cancel", { asked: true, codeShown: true }),
    droppedError("wrong-password", { asked: false, codeShown: false }),
    droppedError("wrong-password", { asked: false, codeShown: true }),
    new Error(noWindow([])),
    new Error("wrong-password: the engine answered Granted and the code was drawn"),
    new Error("Ardia exited (code=139, signal=null)"),
  ]) {
    assert.equal(gapLine(error, true), null, error.message);
  }
  assert.equal(parseArgs(["--app", "d", "--out", "o"]).allowLostAnswer, false);
  assert.equal(parseArgs(["--app", "d", "--out", "o", "--allow-lost-answer"]).allowLostAnswer, true);
  assert.deepEqual([parseArgs(["--app", "d", "--out", "o"]).record, parseArgs(["--app", "d", "--out", "o", "--record"]).record], [false, true]);
});

test("a gap shows in the job summary and as a warning, and never hides a failure", () => {
  const gap = gapLine(droppedError("wrong-password", { asked: true, codeShown: false }), true);
  const hit = report(["PASS  cancel", gap]);
  assert.match(hit.summary, /Known bug hit, not a pass:\*\* \[#13236\]\(https:\/\/github\.com\/ardia-browser\/ardia\/issues\/13236\)/);
  assert.match(hit.annotations[0], /^::warning title=.*GAP/);
  assert.deepEqual([hit.json.ok, hit.json.gaps, hit.annotations.length], [true, 1, 1]);
  assert.equal(report([gap, "FAIL  login-password"]).json.ok, false);
  const clean = report(["PASS  cancel"]);
  assert.equal(clean.summary, "### Linux reauth check (no polkit)\n```\nPASS  cancel\n```\n");
  assert.deepEqual([clean.json.gaps, clean.annotations.length], [0, 0]);
});

test("the Linux reauth check reports each failure to Actions with its own reason", () => {
  const { annotations, json } = report(["PASS  launch 1", "FAIL  no first frame", "FAIL  open_url failed: 100%\r\nno answer"]);
  assert.deepEqual(annotations, [
    "::error title=Linux reauth check::no first frame",
    "::error title=Linux reauth check::open_url failed: 100%25%0D%0Ano answer",
  ]);
  assert.equal(json.ok, false);
});

test("a gap needs a second dialog the check saw, so a dropped Cancel or right password fails (#13326)", async () => {
  const waited = [];
  const wait = async (probe) => (waited.push(probe), probe());
  assert.equal(await check.sawSecondDialog(undefined, wait), false);
  assert.deepEqual(waited, [], "no second dialog is due, so there is nothing to wait for");
  assert.equal(await check.sawSecondDialog(() => null, wait), false);
  assert.equal(await check.sawSecondDialog(() => ({ id: "0x20000c" }), wait), true);
  for (const label of ["cancel", "login-password"]) {
    const asked = await check.sawSecondDialog(undefined, wait);
    assert.equal(gapLine(droppedError(label, { asked, codeShown: false }), true), null, label);
  }
});

test("a run that skipped a step is incomplete, whatever the other steps said (#13326)", () => {
  const cancel = "PASS  cancel: closed";
  const wrong = "PASS  wrong-password: asked again";
  const login = "PASS  login-password: granted";
  assert.deepEqual(check.missingSteps([cancel, wrong, login]), []);
  assert.deepEqual(check.missingSteps([cancel, "GAP   wrong-password: dropped", "SKIP  login-password: not set"]), []);
  assert.deepEqual(check.missingSteps(["GAP   cancel: dropped", login]), ["wrong-password"]);
  assert.deepEqual(check.missingSteps([cancel, "SKIP  wrong-password: not run", login]), ["wrong-password"]);
  assert.deepEqual(check.missingSteps([cancel, "INFO  wrong-password: mentioned", login]), ["wrong-password"]);
  assert.deepEqual(check.missingSteps([]), ["cancel", "wrong-password", "login-password"]);
});

test("a packaged engine that has the fix gets no gap, even as a fallback (#13326)", (t) => {
  const runtime = mkdtempSync(join(tmpdir(), "reauth-engine-"));
  t.after(() => rmSync(runtime, { recursive: true, force: true }));
  const engine = (name, text) => writeFileSync(join(runtime, name), Buffer.concat([Buffer.alloc(5000, 0x9f), Buffer.from(`\0${text}\0`), Buffer.alloc(300, 0x9f)]));
  engine("chrome", "a relaunch shim");
  engine("ardia", "an older engine");
  assert.equal(check.engineHasFix(runtime), false);
  assert.equal(check.gapAllowed({ allowLostAnswer: true }, runtime), true);
  assert.equal(check.gapAllowed({ allowLostAnswer: false }, runtime), false);
  engine("ardia", `${check.FIX_MARKER}, so nobody was asked`);
  assert.equal(check.engineHasFix(runtime), true);
  assert.equal(check.gapAllowed({ allowLostAnswer: true }, runtime), false);
  for (const chunk of [1, 7, 64, 4096, 5010]) assert.equal(check.engineHasFix(runtime, chunk), true, `read ${chunk} bytes at a time`);
  assert.throws(() => check.gapAllowed({ allowLostAnswer: true }, join(runtime, "missing")), /ENOENT/);
});

test("askedAgain reads the dialog once per probe, so a window that unmaps between reads is a miss, not a crash (#12876)", () => {
  const first = { id: "0x200009", x: 600, y: 393, width: 400, height: 214 };
  const replies = (...windows) => {
    const dialog = () => (dialog.calls += 1, windows.shift() ?? null);
    dialog.calls = 0;
    return dialog;
  };
  const probe = (dialog, answers = []) => askedAgain({ answers: () => answers, answered: 0, dialog, window: first });
  const reopened = { ...first, id: "0x20000c" };
  const unmapping = replies(reopened, null, null);
  assert.equal(probe(unmapping)(), reopened);
  assert.equal(unmapping.calls, 1);
  const closing = replies({ ...first }, null, null);
  assert.equal(probe(closing)(), null);
  assert.equal(closing.calls, 1);
  const gone = replies(null, reopened);
  assert.equal(probe(gone)(), null);
  assert.equal(gone.calls, 1);
  const answered = replies(reopened);
  assert.equal(probe(answered, ["Denied"])(), "answered");
  assert.equal(answered.calls, 0);
});

test("no script guards one call's result and then reads a fresh call's, which can return null in between", () => {
  const root = fileURLToPath(new URL("../../..", import.meta.url));
  const listed = spawnSync("git", ["ls-files", "-z", "scripts/*.mjs", "scripts/*.js", "scripts/*.cjs"], { cwd: root, encoding: "utf8" });
  assert.equal(listed.status, 0, listed.stderr);
  const files = listed.stdout.split("\0").filter(Boolean);
  assert.ok(files.includes("scripts/build/linux/reauth-check.mjs"));
  const recall = /\b([A-Za-z_$][\w$]*)\(\)\?\.[\w$]+\s*&&\s*\1\(\)[.[]/;
  assert.match(["dialog()?.id", "dialog().id !== window.id", "dialog()"].join(" && "), recall);
  assert.match(["windows()?.length", "windows()[0]"].join(" && "), recall);
  assert.doesNotMatch('const found = dialog(); found?.id && found.id !== window.id', recall);
  const offenders = files.filter((file) => existsSync(join(root, file)) && recall.test(readFileSync(join(root, file), "utf8")));
  assert.deepEqual(offenders, []);
});

test("noWindow tells an owner check that answered without asking from a click that missed", () => {
  assert.match(noWindow(["[sync] device owner check unavailable on Linux: no bus"]), /answered without asking \(\[sync\] device owner check unavailable on Linux: no bus\)/);
  assert.match(noWindow([]), /started no owner check: the click missed/);
});

test("runCheck refuses a login password it can't type before it launches anything", async (t) => {
  const out = mkdtempSync(join(tmpdir(), "reauth-check-test-"));
  t.after(() => rmSync(out, { recursive: true, force: true }));
  await assert.rejects(runCheck({ app: "/nowhere", out }, { [LOGIN_PASSWORD_ENV]: "Has Space" }), new RegExp(`${LOGIN_PASSWORD_ENV} must be`));
  assert.match(readFileSync(join(out, "reauth-check.md"), "utf8"), /FAIL {2}ARDIA_LOGIN_PASSWORD must be/);
  assert.equal(JSON.parse(readFileSync(join(out, "results.json"), "utf8")).ok, false);
  assert.equal(existsSync(join(out, "01-sync-row.png")), false);
});

test("runCheck waits for a drawn frame and sends open_url only once even if it times out (#15545)", { skip: process.platform !== "linux" }, async (t) => {
  const dir = makeTempDir(t);
  const runtime = join(dir, "app/lib/ardia");
  const chrome = join(runtime, "chrome");
  const xvfbRun = join(dir, "xvfb-run");
  mkdirSync(runtime, { recursive: true });
  writeFileSync(join(runtime, "libardia_app.so"), "so");
  writeFileSync(chrome, fakeApp(0, { timeoutFrame: 1, framesUntilDrawn: 1, timeoutOpenUrl: 1 }));
  writeFileSync(xvfbRun, `#!/bin/sh\nexec env DISPLAY=:reauth "$${XVFB_ARGS.length + 2}"\n`);
  for (const path of [chrome, xvfbRun]) chmodSync(path, 0o755);
  const out = join(dir, "out");
  await assert.rejects(runCheck({ app: join(dir, "app"), out }, { PATH: `${dir}:${process.env.PATH}` }), /open_url failed: failed - Ardia didn't answer in time/);
  assert.deepEqual(readFileSync(`${chrome}.trace`, "utf8").trim().split("\n"), ["hello", "status", "debug.windows", "debug.windows", "debug.windows", "open_url"]);
  assert.match(readFileSync(join(out, "reauth-check.md"), "utf8"), /PASS {2}launch 1: .*\nPASS {2}first frame -> drawn/);
});

test("runReauthLaunches overlaps launch 2 once launch 1 binds its display, keeps output ordered, and skips launch 2 when launch 1 fails early or login is unset", async () => {
  const events = [];
  let finishFirst;
  const firstDone = new Promise((resolveDone) => {
    finishFirst = resolveDone;
  });
  let secondRunning;
  const secondEntered = new Promise((resolveEntered) => {
    secondRunning = resolveEntered;
  });
  const overlapping = await check.runReauthLaunches({
    hasLogin: true,
    runFirst: async (out, onDisplayBound) => {
      events.push("first-start");
      onDisplayBound();
      await secondEntered;
      out.push("PASS  launch 1", "PASS  cancel", "PASS  wrong-password");
      events.push("first-end");
      finishFirst();
    },
    runSecond: async (out) => {
      events.push("second-start");
      secondRunning();
      out.push("PASS  launch 2", "PASS  login-password");
      await firstDone;
      events.push("second-end");
    },
  });
  assert.equal(overlapping.secondStarted, true);
  assert.deepEqual(overlapping.failures, []);
  assert.deepEqual(overlapping.results, ["PASS  launch 1", "PASS  cancel", "PASS  wrong-password", "PASS  launch 2", "PASS  login-password"]);
  assert.deepEqual(events, ["first-start", "second-start", "first-end", "second-end"]);

  const earlyFail = await check.runReauthLaunches({
    hasLogin: true,
    runFirst: async () => {
      throw new Error("no display");
    },
    runSecond: async () => {
      throw new Error("should not start");
    },
  });
  assert.equal(earlyFail.secondStarted, false);
  assert.equal(earlyFail.failures.length, 1);
  assert.match(earlyFail.failures[0].message, /no display/);

  const noLogin = await check.runReauthLaunches({
    hasLogin: false,
    runFirst: async (out, onDisplayBound) => {
      onDisplayBound();
      out.push("PASS  launch 1");
    },
    runSecond: async () => {
      throw new Error("should not start without login");
    },
  });
  assert.equal(noLogin.secondStarted, false);
  assert.deepEqual(noLogin.failures, []);
  assert.deepEqual(noLogin.results, ["PASS  launch 1", `SKIP  login-password: ${LOGIN_PASSWORD_ENV} is not set`]);
});
