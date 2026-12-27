import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { makeBadgePng } from "./film-flow-lib.mjs";
import {
  FPS, IN_LOCK, LEAD_MS, SCHEDULE, engineId, engineNamed, filmMs, filmStart, launchOf, markerFrames, parseArgs, quitTwice, recordSeconds, schedule, sideArgs, surprises, testSite, underPointerLock, unpackApp, verdict, writeInPage,
} from "./film-mac-quit-lib.mjs";

const script = fileURLToPath(new URL("./film-mac-quit", import.meta.url));
const NEEDED = ["--before", "a.app", "--after", "b.app", "--out", "out"];
const [ONE, TWO, THREE, SHARED] = ["1", "2", "3", "4"].map((digit) => digit.repeat(40));
const TABLE = `# key, release, sum\n${ONE}\tengine-111\tsum-1\n${TWO}\t0.2.33\tsum-2\n${THREE}\tengine-333\tsum-3\t${SHARED}\n${ONE.slice(0, 8)}${TWO.slice(8)}\tengine-12\tsum-4\n`;

function fakeClock({ slow = {} } = {}) {
  let time = 5000;
  return { now: () => time, wait: async (ms) => { time += ms; }, pass: (what) => { time += slow[what] ?? 0; } };
}

test("the command line names its cases, engines and expectations, and refuses anything else", () => {
  const plain = parseArgs(NEEDED);
  assert.deepEqual(plain.cases.map(({ name }) => name), ["warning-dock", "download-dock", "page-cli"]);
  assert.deepEqual([plain.engines, plain.expect], [{}, []]);
  const full = parseArgs([...NEEDED, "--case", "page:dock,page:cli:escape", "--after-engine", "2222222", "--expect", "before=behind,after=cancelled"]);
  assert.deepEqual(full.cases, [{ question: "page", quit: "dock", key: undefined, name: "page-dock" }, { question: "page", quit: "cli", key: "escape", name: "page-cli-escape" }]);
  assert.deepEqual([full.engines, full.expect], [{ after: "2222222" }, [{ side: "before", about: "place", wanted: "behind" }, { side: "after", about: "answer", wanted: "cancelled" }]]);
  const rounds = parseArgs([...NEEDED, "--case", "page:cli,page:dock,page:cli,page:cli"]).cases.map(({ name }) => name);
  assert.deepEqual(rounds, ["page-cli", "page-dock", "page-cli-round-2", "page-cli-round-3"], "each round keeps its own film");
  for (const [extra, says] of [
    [["--case", "page:menu"], /page:menu isn't a case/],
    [["--case", "page:cli:tab"], /page:cli:tab isn't a case/],
    [["--case", "warning:cli"], /never shows the quit warning/],
    [["--expect", "after=cancelled"], /after=cancelled needs a case that presses a key/],
    [["--expect", "after=gone"], /after=gone isn't an expectation/],
    [["--engine", "x"], /--engine isn't an option/],
    [["--case", "--expect"], /--case needs a value/],
    [["constructor", "x"], /constructor isn't an option/],
  ]) assert.throws(() => parseArgs([...NEEDED, ...extra]), says);
  assert.throws(() => parseArgs(NEEDED.slice(2)), /--before is missing/);
});

test("--help prints the header, and a film anywhere but GitHub's own Macs is refused", () => {
  const start = (args, env) => spawnSync(process.execPath, [script, ...args], { encoding: "utf8", env: { PATH: process.env.PATH, ...env }, timeout: 30_000 });
  const help = start(["--help"]);
  assert.equal(help.status, 0, help.stderr);
  assert.match(help.stdout, /^Films what a second quit does/);
  assert.doesNotMatch(help.stdout, /^import/m);
  for (const env of [{}, { GITHUB_ACTIONS: "true", RUNNER_ENVIRONMENT: "self-hosted" }]) {
    const refused = start(NEEDED, env);
    assert.equal(refused.status, 64, refused.stderr);
    assert.match(refused.stderr, /only on GitHub's own Macs/);
  }
});

test("an engine is picked by its key from the table, and an unclear one is refused", () => {
  const url = (wanted) => engineNamed(wanted, TABLE).url.split("/download/")[1];
  assert.equal(url(THREE), `engine-333/ArdiaCore-${SHARED.slice(0, 12)}.tar.xz`, "published under another key");
  assert.equal(url("2222222"), `v0.2.33/ArdiaCore-${TWO.slice(0, 12)}.tar.xz`, "a release of the app");
  assert.equal(engineNamed(ONE, TABLE).sha256, "sum-1");
  assert.throws(() => engineNamed("1111111", TABLE), /names 2 engines/);
  const said = (id) => `UUID: ${id} (arm64) /x/Chromium Framework\n`;
  assert.equal(engineId(said("4C4C44E4-5555-3144-A1D2-0123456789AB")), "4C4C44E4-5555-3144-A1D2-0123456789AB");
  assert.throws(() => engineId(""), /no engine in this app/);
  for (const unknown of ["5555555", "222", "../x", ""]) assert.throws(() => engineNamed(unknown, TABLE), /names 0 engines/);
});

test("typing counts only once the page itself reports the whole text", async () => {
  const clock = fakeClock();
  const page = { text: "", keys: 0 };
  const type = (lands) => writeInPage({
    write: (text) => { page.keys += 1; page.text = lands(page.keys, text); },
    written: () => page.text,
    wait: clock.wait,
  });
  assert.equal(await type((turn, text) => (turn === 1 ? "" : turn === 2 ? text.slice(3) : text)), 3, "lost, then cut short, then whole");
  page.keys = 0;
  await assert.rejects(type((_, text) => text.slice(1)), /reported "ear Ardia" instead of "Dear Ardia" after 5 tries/);
  assert.equal(page.keys, 5);
});

test("both sides follow the same clock, however long each step takes", async () => {
  const film = async (slow, key) => {
    const clock = fakeClock({ slow });
    const began = clock.now();
    const steps = [];
    const step = (what, answer) => () => { steps.push([what, clock.now() - began]); clock.pass(what); return answer; };
    const seen = await quitTwice({ at: schedule(clock), quit: step("quit", "asked"), bringBack: step("back"), look: step("look", { front: "ardia" }), press: key && step("press") });
    return { steps, seen };
  };
  const quick = await film({});
  assert.deepEqual(quick.steps, [["quit", 1000], ["look", 4000], ["back", 4500], ["look", 6000], ["quit", 6500], ["look", 9500]]);
  assert.deepEqual((await film({ quit: 1500, look: 300, back: 900 })).steps, quick.steps);
  assert.deepEqual([quick.seen.answers, quick.seen.pressed], [["asked", "asked"], undefined]);
  assert.deepEqual((await film({}, "escape")).steps.slice(6), [["press", 9750], ["look", 11_500]], "a key comes after everything else");
  await assert.rejects(film({ back: 2100 }), /the step for 6000 ms came 600 ms late/);
  for (const [key, last] of [[undefined, SCHEDULE.end], ["escape", SCHEDULE.answered]]) assert.ok(last < filmMs(key) && recordSeconds(key) * 1000 > LEAD_MS + filmMs(key), "the recording outlasts the film");
});

test("a film counts only when the first quit asked and the other app came back", () => {
  const [page, question] = [11, 12];
  const ardia = { front: "ardia", windows: [question, page], running: true };
  const other = { front: "other", windows: [question, page], running: true };
  const start = { front: "other", windows: [page], running: true };
  const seen = { asked: ardia, behind: other, again: ardia, answers: [true, { quitting: true }] };
  assert.deepEqual(verdict(start, seen), { place: "front", answer: undefined });
  assert.equal(verdict(start, { ...seen, asked: other, again: other }).place, "behind");
  assert.equal(verdict(start, { ...seen, again: { ...ardia, windows: [page, question] } }).place, "behind", "Ardia is in front, but its page covers the question");
  const after = (pressed) => verdict(start, { ...seen, pressed }).answer;
  assert.deepEqual([after(ardia), after({ ...ardia, windows: [page] }), after({ ...ardia, windows: [], running: false })], ["open", "cancelled", "quit"]);
  for (const [change, says] of [
    [{ asked: { ...ardia, running: false } }, /first quit ended Ardia/],
    [{ asked: { ...ardia, windows: [page] } }, /opened no question: Ardia had 1 windows before it and 1 after/],
    [{ behind: ardia }, /other app didn't come back/],
    [{ again: { ...ardia, running: false } }, /second quit ended Ardia/],
    [{ again: { ...ardia, windows: [page] } }, /question was gone after the second quit/],
    [{ answers: [true, "control RPC quit timed out"] }, /second quit wasn't accepted: "control RPC quit timed out"/],
    [{ answers: [false, true] }, /first quit wasn't accepted: false/],
  ]) assert.throws(() => verdict(start, { ...seen, ...change }), says);
});

test("an expectation is checked only on its own side and where it applies", () => {
  const films = [{ name: "a", side: "before", place: "behind" }, { name: "a", side: "after", place: "front" }, { name: "b", side: "after", place: "front", answer: "open" }];
  const expect = (text) => parseArgs([...NEEDED, "--case", "page:cli:escape", "--expect", text]).expect;
  assert.deepEqual(surprises(films, expect("before=behind,after=front")), []);
  assert.deepEqual(surprises(films, expect("after=cancelled,before=front")), ["a before: expected front, but it was behind", "b after: expected cancelled, but it was open"]);
});

test("the film starts where the marker leaves the screen and must last until it is back", () => {
  const corner = (...runs) => runs.flatMap(([shown, count]) => Array(count).fill(shown));
  const [length, whole] = [filmMs(), (filmMs() / 1000) * FPS];
  assert.equal(filmStart(corner([true, 54], [false, whole + 9], [true, 1]), length), 54 / FPS);
  assert.throws(() => filmStart(corner([false, 400]), length), /started after the marker was gone/);
  assert.throws(() => filmStart([], length), /started after the marker was gone/);
  assert.throws(() => filmStart(corner([true, 400]), length), /never left/);
  assert.throws(() => filmStart(corner([true, 54], [false, whole + 9]), length), /never came back, so the recording broke off/);
  assert.throws(() => filmStart(corner([true, 54], [false, whole - 60], [true, 9]), length), /came back after 8\.0 s/);
  assert.deepEqual(markerFrames(Buffer.from([255, 0, 254, 0, 0, 0, 200, 60, 190, 255, 255, 255])), [true, false, true, false]);
});

test("each side is cut to the same length with a caption for every step", () => {
  const args = sideArgs({ movie: "in.mov", start: 1.8, length: 12_000, captions: [{ image: "0.png", from: 0, to: 1000 }, { image: "1.png", from: 1000, to: 4500 }], out: "out.mp4" });
  const graph = args[args.indexOf("-filter_complex") + 1];
  assert.match(graph, /trim=start=1\.800,.*trim=duration=12,/);
  assert.match(graph, /between\(t,0,0\.999\).*between\(t,1,4\.499\)/);
  assert.deepEqual([args[args.indexOf("-map") + 1], args.at(-1)], ["[v2]", "out.mp4"]);
  const bare = sideArgs({ movie: "in.mov", start: 1.8, length: 12_000, captions: [], out: "bare.mp4" });
  assert.ok(!bare.join(" ").includes("overlay") && bare.includes("[v0]"), "motion is looked for without captions");
  assert.notDeepEqual(makeBadgePng("Q"), makeBadgePng(" "), "the captions need a Q");
});

test("the page reports what is typed and when it is asked to leave, and the download never ends by itself", async (t) => {
  const site = await testSite();
  t.after(() => site.close());
  const letter = await (await fetch(`${site.url}/letter`)).text();
  for (const needs of ["/ready", "/written/", "/asked", "beforeunload", "t.select()"]) assert.ok(letter.includes(needs), needs);
  assert.equal(site.ready, false);
  assert.match(await (await fetch(`${site.url}/`)).text(), /"\/ready"/, "the first page says when Ardia can load pages");
  const say = (what, body = "") => fetch(`${site.url}/${what}`, { method: "POST", body });
  for (const [what, body] of [["ready"], ["written/1", "G"], ["written/5", "Grüße"], ["written/4", "Grüß"], ["asked"]]) await say(what, body);
  assert.deepEqual([site.ready, site.written, site.asked], [true, "Grüße", 1], "a letter that comes late changes nothing");
  site.reset();
  await say("written/1", "D");
  assert.deepEqual([site.ready, site.written, site.asked], [false, "D", 0], "the next page starts over");
  const slow = await fetch(`${site.url}/slow.bin`);
  assert.match(slow.headers.get("content-disposition"), /attachment/);
  const { value } = await slow.body.getReader().read();
  assert.ok(value.length > 0 && value.length < Number(slow.headers.get("content-length")));
});

function scratch(t) {
  const dir = mkdtempSync(join(tmpdir(), "film-mac-quit-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test("both new and old builds put their downloads into the scratch folder, never into the real one", (t) => {
  const dir = scratch(t);
  const wanted = join(dir, "data", "Downloads");
  for (const [name, reads, variable, value] of [["new", "ARDIA_INSTANCE", "ARDIA_INSTANCE", `downloadsDir=${wanted}`], ["old", "ARDIA_DOWNLOADS_DIR", "ARDIA_DOWNLOADS_DIR", wanted]]) {
    const binary = join(dir, name);
    writeFileSync(binary, `a build that reads ${reads}`);
    const { env, args } = launchOf(binary, join(dir, "data"));
    assert.equal(env[variable], value, name);
    assert.equal(env.ARDIA_DATA_DIR, join(dir, "data"));
    assert.ok(args.includes("--disable-features=MediaRouter") && args.includes("--data-dir"));
    assert.ok(!JSON.stringify([env, args]).includes(join(homedir(), "Downloads")), name);
  }
  const lib = readFileSync(new URL("./film-mac-quit-lib.mjs", import.meta.url), "utf8");
  assert.match(lib, /spawn\(binary, launch\.args, .*\.\.\.launch\.env/, "the film starts Ardia this way");
});

test("a film holds the pointer lock, shares its caller's, and waits for anyone else's", { skip: process.platform === "win32" && "needs lockf or flock" }, (t) => {
  const dir = scratch(t);
  mkdirSync(join(dir, "locks"));
  const program = join(dir, "film.mjs");
  writeFileSync(program, `import { holdsPointer } from ${JSON.stringify(new URL("./film-mac-quit-lib.mjs", import.meta.url).href)};
console.log(JSON.stringify([holdsPointer(), ...process.argv.slice(2)]));
`);
  const { AC_LOCKED_HELD: _held, AC_LOCKED_AS: _as, ...env } = { ...process.env, AC_LOCK_ROOT: join(dir, "locks") };
  const start = ([command, args]) => spawnSync(command, args, { encoding: "utf8", env, timeout: 30_000 });
  const answer = (ran) => { assert.equal(ran.status, 0, ran.stderr); return JSON.parse(ran.stdout); };
  const film = underPointerLock(program, ["--out", "x"], 1);
  const [locked] = film;
  assert.deepEqual(answer(start([process.execPath, [program]])), [false], "started directly");
  assert.deepEqual(answer(start(film)), [true, "--out", "x", IN_LOCK], "takes the lock");
  assert.deepEqual(answer(start([locked, ["pointer", "--wait", "1", "--", film[0], ...film[1]]])), [true, "--out", "x", IN_LOCK], "its caller holds the lock");
  assert.equal(start([locked, ["pointer", "--take", "someone"]]).status, 0);
  const busy = start(film);
  assert.deepEqual([busy.status, busy.stdout], [75, ""], "someone else holds the lock");
  const command = readFileSync(script, "utf8");
  assert.match(command, /else if \(inLock\) \{\s*process\.exitCode = await filmQuits/);
  assert.match(command, /spawnSync\(\.\.\.underPointerLock\(/);
});

test("the Mac tool answers every question the script asks", () => {
  const source = (name) => readFileSync(new URL(name, import.meta.url), "utf8");
  const asked = new Set([...source("./film-mac-quit-lib.mjs").matchAll(/\bask\("(\w+)"|spawn\(desk, \["(\w+)"/g)].map(([, one, two]) => one ?? two));
  const answered = new Set([...source("./film-mac-quit.mm").matchAll(/\[what isEqual:@"(\w+)"\]/g)].map(([, name]) => name));
  assert.deepEqual([...asked].sort(), [...answered].sort());
});

test("it opens an app under every name film-macos-app keeps one, and says when a file holds none", { skip: process.platform === "win32" && "drives a shell stub" }, (t) => {
  const dir = mkdtempSync(join(tmpdir(), "film-mac-quit-"));
  const path = process.env.PATH;
  t.after(() => {
    process.env.PATH = path;
    rmSync(dir, { recursive: true, force: true });
  });
  mkdirSync(join(dir, "bin"));
  writeFileSync(join(dir, "bin/zstd"), `#!/bin/sh\ncase " $* " in *" -d "*) exec tail -c +5 ;; esac\nprintf '\\050\\265\\057\\375'\nexec cat\n`, { mode: 0o755 });
  process.env.PATH = `${join(dir, "bin")}:${path}`;
  mkdirSync(join(dir, "Ardia.app/Contents"), { recursive: true });
  writeFileSync(join(dir, "Ardia.app/Contents/Info.plist"), "the app");
  mkdirSync(join(dir, "empty"));
  const names = readFileSync(fileURLToPath(new URL("./film-macos-app", import.meta.url)), "utf8").match(/"Ardia\.app\.[^"]+"/g).map((name) => name.slice(1, -1));
  assert.deepEqual(names.toSorted(), ["Ardia.app.tar", "Ardia.app.tar.zst"]);
  for (const name of names) {
    const pack = (what) => {
      const packed = spawnSync("tar", [...(name.endsWith(".zst") ? ["--use-compress-program", "zstd -9 -T0"] : []), "-cf", join(dir, name), "-C", dir, what], { encoding: "utf8" });
      assert.equal(packed.status, 0, packed.stderr);
      return mkdtempSync(join(dir, "to-"));
    };
    assert.equal(readFileSync(join(unpackApp(join(dir, name), pack("Ardia.app")), "Contents/Info.plist"), "utf8"), "the app", name);
    const nothing = pack("empty");
    assert.throws(() => unpackApp(join(dir, name), nothing), /holds no Ardia\.app/);
  }
});
