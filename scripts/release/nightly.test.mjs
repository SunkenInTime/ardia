import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { appendFileSync, chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { testFolder } from "../lib/test-folder.mjs";
import { PINS, historyWith, nextNightly, nightly, planScript } from "./nightly.mjs";
import "../lib/scratch-git.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const repoFile = (path) => readFileSync(join(root, path), "utf8");
const MAIN = "a".repeat(40);
const OLD = "b".repeat(40);
const V4 = "0.2.53-nightly.4";
const V5 = "0.2.53-nightly.5";
const NOTES = `apps/site/src/content/release-notes/${V5}.md`;
const GATE = `dist/${V5}-gate/gate.json`;
const versionEnv = (version, build) => `ARDIA_VERSION=${version}\nARDIA_BUILD=${build}\nARDIA_MIN_MACOS=14.0\n`;
const pins = (version) => [JSON.stringify({ version: "0.2.52", linux: version, windows: version }), JSON.stringify({ version })];
const feedOf = (version) => `<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel><item><sparkle:version>171</sparkle:version><sparkle:shortVersionString>${version}</sparkle:shortVersionString><sparkle:channel>nightly</sparkle:channel></item></channel></rss>`;
const dryRun = (fields = {}) => ({ id: 77, title: `Release ${V5} (dry run)`, status: "completed", conclusion: "success", sha: MAIN, branch: "main", ...fields });
const publishRun = (fields = {}) => dryRun({ id: 88, title: `Release ${V5}`, ...fields });
const passed = (fields = {}) => JSON.stringify({ run: 77, artifact: 900, exit: 0, ...fields });

const filesOf = (version) => [`Ardia-${version}.dmg`, `ardia-bin-${version.replace("-", "")}-1-x86_64.pkg.tar.zst`, `ardia-bin-${version.replace("-", "")}-1-x86_64.pkg.tar.zst.sig`, "appcast.xml"];

function world(changes = {}) {
  const w = {
    main: MAIN, head: MAIN, mainVersion: V5, mainBuild: 171, published: [V4], pulls: [], runs: [], gpui: { id: 5, status: "completed", conclusion: "success", sha: MAIN },
    keys: "published", artifacts: [{ id: 900, expired: false }], jobs: [{ name: "build", conclusion: "success" }], plan: [{ status: 0, stdout: "", stderr: "" }],
    cask: V5, pins: V5, feed: V5, page: 200, bench: { user: "barreloflube", builds: 0, free: 66, load: 1.2, minutes: 500 }, bumpBody: "Closes #3", notesBody: "", writers: {}, onMain: "", items: {}, queued: 3, issue: "open", shallow: "false", hidden: [], deploys: [{ id: 70, status: "completed", conclusion: "success", sha: MAIN }], siteJob: "success", feeds: {},
    assets: { [V4]: filesOf(V4), [V5]: filesOf(V5) }, dirty: "", changedFiles: "", preflight: { status: 0, stderr: "" }, exits: {}, github: () => null, lane: { mode: "normal" }, ...changes,
    files: { "version.env": versionEnv(V5, 171), [NOTES]: "---\ndate: 2026-12-22\nheadline: Fine.\n---\n\n## Fixed\n\n- **It works.**\n", ...changes.files },
  };
  const writes = [];
  const reads = [];
  const said = [];
  const sleeps = [];
  const plans = [];
  const holds = [];
  const ok = (stdout = "") => ({ status: 0, stdout, stderr: "" });
  const lines = (list) => ok(list.map((entry) => JSON.stringify(entry)).join("\n"));
  const answer = (line) => {
    const refusal = w.github(line, reads.filter((read) => read === line).length);
    if (refusal) return refusal;
    if (line.includes("/commits/main")) return lines([{ sha: w.main }]);
    if (line.includes("/releases/tags/v")) return w.published.some((version) => line.includes(`/tags/v${version} `)) ? lines([line.includes("assets") ? w.assets[/tags\/v(\S+) /.exec(line)[1]] : { id: 1 }]) : { status: 1, stdout: "", stderr: "gh: Not Found (HTTP 404)" };
    if (line.includes("/pulls?state=open")) return lines(w.pulls.map((pull) => ({ title: "", ...pull })));
    if (line.includes("/pulls/12 ")) return lines([{ body: w.bumpBody }]);
    if (line.includes("/pulls/13 ")) return lines([{ body: w.notesBody }]);
    const [, pull, commits] = /\/pulls\/(\d+)(\/commits\S*)? /.exec(line) ?? [];
    if (pull) return commits ? lines([]) : w.writers[pull] ? lines([{ title: "A fix", body: "", ...w.writers[pull] }]) : { status: 1, stdout: "", stderr: "gh: Not Found (HTTP 404)" };
    if (/\/issues\/\d+ --jq \{state\}$/.test(line)) return lines([{ state: w.issue }]);
    if (line.includes("/actions/runs?status=queued")) return lines([w.queued]);
    if (line.includes("workflows/deploy.yml/runs")) return lines(w.deploys);
    if (line.includes('select(.name == "site / deploy"')) return lines(w.siteJob ? [{ conclusion: w.siteJob }] : []);
    const status = /release\.yml\/runs\?status=(\w+)/.exec(line)?.[1];
    if (status) return lines([...w.runs, ...w.hidden].filter((run) => run.status === status));
    const item = /\/issues\/(\d+) /.exec(line)?.[1];
    if (item) return w.items[item] ? lines([{ title: "A fix", state: "open", pull: true, merged: false, ...w.items[item] }]) : { status: 1, stdout: "", stderr: "gh: Not Found (HTTP 404)" };
    if (line.includes("workflows/release.yml/runs")) return lines(w.runs);
    if (line.includes("workflows/ci.yml/runs")) return lines(w.gpui ? [w.gpui] : []);
    if (line.includes("/artifacts?name=macos-arm64")) return lines(w.artifacts);
    if (line.includes("/jobs?")) return lines(w.jobs);
    if (line.includes("homebrew-tap")) return lines([{ content: Buffer.from(`cask "ardia@nightly" do\n  version "${w.cask}"\nend\n`).toString("base64") }]);
    return null;
  };
  const io = {
    exec(argv, { write = false } = {}) {
      const line = argv.join(" ");
      if (write) {
        writes.push(line);
        w.onWrite?.(line, w);
        const status = w.exits[argv[0]] ?? 0;
        const title = line.includes("inputs[dry_run]=true") ? `Release ${V5} (dry run)` : `Release ${V5}`;
        if (line.includes("release.yml/dispatches") && (w.starts ?? status === 0)) w.runs = [dryRun({ id: 200, title, status: "queued", conclusion: null, ...w.starts }), ...w.runs];
        return { status, stdout: "", stderr: "" };
      }
      reads.push(line);
      const reply = argv[0] === "gh" ? answer(line) : null;
      if (reply) return reply;
      if (w.log && line.startsWith("git log ") && argv.includes("--format=%s")) return ok(w.log(argv.slice(1)));
      if (line === `git cat-file -e ${w.main}^{commit}`) return ok();
      if (line === "git rev-parse HEAD") return ok(w.head);
      if (line === "git rev-parse --is-shallow-repository") return ok(w.shallow);
      if (line === `git log -1 --format=%H ${MAIN} -- ${PINS.join(" ")}`) return ok(MAIN);
      if (line.startsWith(`git merge-base --is-ancestor ${MAIN} `)) return { status: line.endsWith(MAIN) ? 0 : 1, stdout: "", stderr: "" };
      if (argv[0] === "ssh") return w.bench ? ok(`${Object.values(w.bench).join("\n")}\n`) : { status: 255, stdout: "", stderr: "timed out" };
      if (line === `git show ${MAIN}:${NOTES}`) return ok(w.files[NOTES]);
      if (line === `git log -r --full-history --diff-merges=first-parent --diff-filter=d --no-patch --format=%s ${MAIN} -- ${NOTES}`) return ok(`Final notes (#13)\nNightly ${V5} (#12)`);
      if (line === `git log --format=%s ${MAIN}`) return ok(`Nightly ${V5} (#12)\n${w.onMain}`);
      if (line === `git show ${MAIN}:version.env`) return ok(versionEnv(w.mainVersion, w.mainBuild));
      if (line === `git show ${OLD}:version.env`) return ok(versionEnv(w.oldVersion ?? V5, 171));
      if (line === `git show ${MAIN}:.github/TEAM.td`) return ok("maintainer\nowner\n");
      if (line === `git show ${MAIN}:.github/OWNER.td`) return ok("owner\n");
      if (line.startsWith("engine/engine-key.sh --platform ")) return ok(`key-${argv[2]}\n`);
      if (line.startsWith("git show ") && line.endsWith(".tsv")) return ok(`${w.keys === "published" ? `key-macos\tengine\tsha\nkey-linux\tengine\tsha` : "older\tengine\tsha"}\n`);
      if (line.endsWith("engine/windows/prebuilt.json")) return ok(JSON.stringify({ key: "key-win" }));
      if (line.endsWith("release.json")) return ok(pins(w.pins)[0]);
      if (line.endsWith("nightly.json")) return ok(pins(w.pins)[1]);
      if (line.startsWith("git status --porcelain --untracked-files=no")) return ok(w.dirty);
      if (line.startsWith("git status --porcelain -- ")) return ok(" M version.env");
      if (line.startsWith("git diff --name-only")) return ok(w.changedFiles);
      if (line.startsWith("scripts/release/preflight.mjs")) return { stdout: "", ...w.preflight };
      assert.fail(`the fake world has no answer for: ${line}`);
    },
    plan(script, env) {
      plans.push(env);
      return w.plan[Math.min(plans.length, w.plan.length) - 1];
    },
    fetch: async (url) => {
      const name = url.split("/").at(-1);
      if (name.endsWith(".xml")) return { status: 200, text: feedOf(w.feeds[name] ?? w.feed) };
      if (name.endsWith(".feed")) return { status: 200, text: `ardia-windows-update 1\nsigned{"version":"${w.feeds[name] ?? w.feed}","build":12500}` };
      return { status: w.page, text: "" };
    },
    sleep: async (ms) => void sleeps.push(ms),
    now: () => Date.parse("2026-12-23T03:00:00Z"),
    lane: {
      look() {
        if (w.lane instanceof Error) throw w.lane;
        return { lane: w.lane, at: "seen" };
      },
      write(lane, seen) {
        assert.equal(seen, "seen");
        holds.push(lane);
        if (w.laneRefuses) throw new Error("git push failed: rejected\nmore");
        w.lane = lane;
      },
    },
    say: (text) => said.push(text),
    today: () => "2026-12-23",
    exists: (path) => path in w.files,
    readFile: (path) => w.files[path] ?? repoFile(path),
    writeFile(path, text) {
      writes.push(`write ${path}`);
      w.files[path] = text;
    },
  };
  return { w, io, writes, reads, sleeps, plans, holds, run: async (...argv) => ({ code: await nightly(argv, io), text: said.splice(0).join("\n") }) };
}

const fresh = { mainVersion: V4, mainBuild: 170, files: { "version.env": versionEnv(V4, 170) }, cask: V4, pins: V4, feed: V4 };
const withoutNotes = (changes) => {
  const made = world(changes);
  delete made.w.files[NOTES];
  return made;
};
const dispatched = (inputs) => `gh api -X POST repos/ardia-browser/ardia/actions/workflows/release.yml/dispatches -f ref=main -f inputs[version]=${V5} ${inputs}`;
const redPlan = (error) => [{ status: 1, stdout: `::error::${error}\n`, stderr: "" }];

const bench = (fields) => ({ bench: { user: "barreloflube", builds: 0, free: 66, load: 1.2, minutes: 500, ...fields } });
const out = { published: [V4, V5], runs: [publishRun()] };
const ownHold = { mode: "release", reason: `Nightly ${V5}, Release run 77`, until: "2026-12-23T03:40:00.000Z" };
const STATES = {
  "nobody is logged in at the bench Mac": [{ ...fresh, ...bench({ user: "root" }) }, 0, /problem +bench Mac +the speed gate can't run yet: nobody is logged in at mini's screen\n[\s\S]*next +notes and bump/, [V5]],
  "the bench Mac isn't ready while the bump PR waits": [{ ...fresh, bench: null, pulls: [{ number: 12, ref: `release/prep-${V5}` }] }, 75, /problem +bench Mac .*mini doesn't answer over ssh/],
  "the bench Mac isn't ready at the gate": [{ runs: [dryRun()], ...bench({ builds: 3, free: 9, load: 7.5, minutes: 4 }) }, 1, /blocked +speed gate +3 compilers are running, only 9 GB is free, its load is 7\.5, it started 4 minutes ago\./],
  "the bump PR names a fix that isn't on main": [{ bumpBody: "The notes include #40 and #41.\n\nCloses #3\n\n<!-- bot -->\n#99", onMain: "Shared tabs (#40)", items: { 41: {}, 99: {} } }, 1, /blocked +notes +they describe work that isn't on main: #41 \(A fix\)\. Merge it/],
  "the notes name PRs that landed as merge commits": [{ bumpBody: "See #60 and #6.", onMain: "Merge pull request #60 from someone/fix\nExplain Merge pull request #6 from upstream (#61)", items: { 60: { state: "closed", merged: true }, 6: { state: "closed", merged: true } } }, 1, /blocked +notes +they describe work that isn't on main: #6 \(A fix\)\. Merge it/],
  "the notes credit a PR that merged elsewhere": [{ files: { [NOTES]: "- **It works.** Thanks, [@a](https://github.com/ardia-browser/ardia/pull/50).\n" }, items: { 50: { state: "closed", merged: true } } }, 1, /blocked +notes .*#50/],
  "the notes name an issue, a taken over PR and a merged one": [{ bumpBody: "See #60, #61 and #62.", onMain: "Done (#62)", items: { 60: { pull: false }, 61: { state: "closed" } } }, 0, /done +notes +no PR .* missing from main \(3 named, 1 items: check the others by hand\)[\s\S]*next +dry run/],
  "the notes thank the person who carried a PR over": [{ files: { [NOTES]: "- **It works.** Thanks, [@maintainer](https://github.com/ardia-browser/ardia/pull/70).\n" }, onMain: "A fix (#70)", writers: { 70: { login: "maintainer", body: "Continues #71." }, 71: { login: "newcomer" } } }, 1, /blocked +notes +they leave out who wrote a change: #70 thanks @maintainer, but it continues #71: thank @newcomer/],
  "engines missing": [{ ...fresh, keys: "missing" }, 75, /waiting +engines .*macos-arm64\.tsv.*Engine CI.*\n +later +notes and bump, bump PR, notes, main's checks/, [V5]],
  "an engine-tables PR is open": [{ ...fresh, pulls: [{ number: 9, ref: "engine-tables/abc" }] }, 75, /waiting +engines +PR #9 .*by hand.*Land queue/, [V5]],
  "the bump can be written": [fresh, 0, /next +notes and bump[\s\S]*owner's word[\s\S]*Next: \S+nightly\.mjs 0\.2\.53-nightly\.5 --go/, [V5]],
  "the notes are still a skeleton": [{ ...fresh, files: { "version.env": versionEnv(V5, 171), [NOTES]: "- **REPLACE ME: x**" } }, 1, /blocked +notes and bump .*still the skeleton/],
  "preflight.mjs refuses the bump": [{ ...fresh, files: {}, preflight: { status: 1, stderr: "FAIL  the build number (170) must be above" } }, 1, /blocked +notes and bump +FAIL {2}the build number/],
  "the bump PR can be opened": [{ ...fresh, files: {} }, 0, /next +bump PR/],
  "the bump PR is open": [{ ...fresh, pulls: [{ number: 12, ref: `release/prep-${V5}` }] }, 75, /waiting +bump PR +PR #12/],
  "main's CI run is going": [{ gpui: { id: 5, status: "in_progress", conclusion: null, sha: OLD } }, 75, /waiting +main's checks +main's CI run for bbbbbbbbbb hasn't finished\. A merge that changes the app starts this wait again.*\n.*\nRun: scripts\/dev\/agent\/ci-status --run 5 --wait/],
  "main's CI failed": [{ gpui: { id: 5, status: "completed", conclusion: "failure", sha: MAIN }, jobs: [{ name: "checks", conclusion: "failure" }] }, 1, /blocked +main's checks +run 5 ended failure: checks \(failure\)/],
  "main's CI is missing": [{ gpui: null }, 75, /waiting +main's checks +main's CI hasn't started for aaaaaaaaaa yet/],
  "other checks are running": [{ plan: redPlan(`the port commit ${MAIN} still has checks running: in_progress null kani;`) }, 75, /waiting +main's checks .*kani/],
  "a check failed": [{ plan: redPlan(`the port commit ${MAIN} has failed checks: completed failure lint;`) }, 1, /blocked +main's checks .*failure lint/],
  "the checkout isn't at main": [{ head: OLD }, 1, /blocked +main's checks[\s\S]*Run: git checkout --detach a{40}/],
  "another release is live": [{ runs: [publishRun({ id: 66, title: "Release 0.2.52", status: "queued", conclusion: null })] }, 75, /waiting +dry run +Release run 66 /],
  "the dry run can start": [{}, 0, /next +dry run[\s\S]*It will run: gh api -X POST \S+release\.yml\/dispatches/],
  "the dry run is building": [{ runs: [dryRun({ status: "in_progress", conclusion: null })], artifacts: [] }, 75, /waiting +dry run +run 77 is building/],
  "the dry run failed": [{ runs: [dryRun({ conclusion: "failure" })], jobs: [{ name: "macos-smoke", conclusion: "failure" }, { name: "dmg", conclusion: "success" }] }, 1, /blocked +dry run +run 77 ended failure: macos-smoke \(failure\)\.[\s\S]*Run: gh run rerun 77 -R ardia-browser\/ardia --failed/],
  "the gate can start beside the build": [{ runs: [dryRun({ status: "in_progress", conclusion: null })] }, 0, /running +dry run[\s\S]*next +speed gate[\s\S]*nightly-gate\.sh 0\.2\.53-nightly\.5 77/],
  "the gate passed before the build ended": [{ runs: [dryRun({ status: "in_progress", conclusion: null })], files: { [GATE]: passed() } }, 75, /waiting +dry run +the speed gate passed/],
  "the gate failed": [{ runs: [dryRun()], files: { [GATE]: passed({ exit: 1 }) } }, 1, /blocked +speed gate .*owner has to decide/],
  "the gate passed another run": [{ runs: [dryRun()], files: { [GATE]: passed({ run: 70 }) } }, 0, /next +speed gate +the last verdict is for another candidate \(run 70\)/],
  "the gate passed an earlier DMG of this run": [{ runs: [dryRun()], files: { [GATE]: passed({ artifact: 899 }) } }, 0, /next +speed gate +the last verdict is for another candidate/],
  "the nightly can be published": [{ runs: [dryRun()], files: { [GATE]: passed() } }, 0, /next +publish[\s\S]*inputs\[dry_run\]=false .*inputs\[from_run\]=77[\s\S]*Next: .* --publish$/],
  "another release is live at publish": [{ runs: [dryRun({ id: 78, status: "queued", conclusion: null, branch: "side" }), dryRun()], files: { [GATE]: passed() } }, 75, /waiting +publish +Release run 78 /],
  "it is being published": [{ runs: [publishRun({ status: "in_progress", conclusion: null }), dryRun()] }, 75, /waiting +publish +run 88 is publishing/],
  "the publish run failed": [{ published: [V4, V5], runs: [publishRun({ conclusion: "failure" })], jobs: [{ name: "publish", conclusion: "failure" }] }, 1, /blocked +publish +run 88 ended failure: publish \(failure\)/],
  "the queue is long": [{ queued: 93 }, 0, /next +dry run .*93 runs are queued in CI/],
  "a live run older than the newest 50": [{ hidden: [publishRun({ id: 12, title: "Release 0.2.52", status: "waiting", conclusion: null })] }, 75, /waiting +dry run +Release run 12 /],
  "the checkout has uncommitted changes": [{ dirty: " M version.env" }, 1, /blocked +main's checks .*uncommitted changes/],
  "the checkout is shallow": [{ shallow: "true" }, 1, /blocked +main's checks .*shallow[\s\S]*Run: git fetch --unshallow origin/],
  "the site deploy is going": [{ ...out, deploys: [{ id: 71, status: "in_progress", conclusion: null, sha: MAIN }] }, 75, /waiting +site deploy +run 71/],
  "the site deploy failed": [{ ...out, siteJob: "failure" }, 1, /blocked +site deploy +no deploy of the site has succeeded/],
  "only an older site deploy succeeded": [{ ...out, deploys: [{ id: 69, status: "completed", conclusion: "success", sha: OLD }] }, 1, /blocked +site deploy/],
  "a deploy ran without the site": [{ ...out, siteJob: null }, 1, /blocked +site deploy/],
  "the site PR came from another branch": [{ ...out, pins: V4, pulls: [{ number: 15, ref: "side", title: `Site: desktop downloads ${V5}` }] }, 75, /waiting +site downloads +PR #15/],
  "a later PR finished the notes and names a fix that isn't on main": [{ notesBody: "Adds #41.", items: { 41: {} } }, 1, /blocked +notes .*#41/],
  "the Arch signature is missing": [{ ...out, assets: { [V4]: filesOf(V4), [V5]: filesOf(V5).filter((file) => !file.endsWith(".sig")) } }, 1, /blocked +Arch packages .*signature/],
  "a file is missing": [{ ...out, assets: { [V4]: [...filesOf(V4), `Ardia-${V4}-linux-x64.deb`, "Ardia170-169.delta"], [V5]: filesOf(V5) } }, 1, /blocked +release files +0\.2\.53-nightly\.4 had these and it doesn't: Ardia-0\.2\.53-nightly\.5-linux-x64\.deb\n/],
  "the Intel feed lacks it": [{ ...out, feeds: { "appcast-x86_64.xml": V4 } }, 1, /blocked +live feeds +ardia\.dev\/appcast-x86_64\.xml doesn't list/],
  "the Windows feed lacks it": [{ ...out, feeds: { "windows-update-nightly.feed": V4 } }, 1, /blocked +live feeds +the Windows feed/],
  "the tap is behind": [{ published: [V4, V5], runs: [publishRun()], cask: V4 }, 0, /next +Homebrew tap[\s\S]*update-tap\.sh 0\.2\.53-nightly\.5/],
  "the site pins are behind": [{ published: [V4, V5], runs: [publishRun()], pins: V4 }, 0, /next +site downloads/],
  "the site PR is open": [{ published: [V4, V5], runs: [publishRun()], pins: V4, pulls: [{ number: 14, ref: `release/site-${V5}` }] }, 75, /waiting +site downloads +PR #14/],
  "the feed lacks it": [{ published: [V4, V5], runs: [publishRun()], feed: V4 }, 1, /blocked +live feeds .*doesn't list/],
  "the notes page isn't up": [{ published: [V4, V5], runs: [publishRun()], page: 404 }, 75, /waiting +live feeds .*answers 404/],
  "GitHub is unreachable": [{ github: () => ({ status: 1, stdout: "", stderr: "error connecting to api.github.com" }) }, 1, /^Stopped: no answer after 3 tries.*error connecting/],
  "everything is done": [{ published: [V4, V5], runs: [publishRun()] }, 0, /done +release files +all 4 there[\s\S]*done +site downloads[\s\S]*done +site deploy +run 70[\s\S]*published and checked\. 0\.2\.53-nightly\.6 needs the owner's word/],
};

for (const [name, [changes, code, text, args = []]] of Object.entries(STATES)) {
  test(`status says what comes next and writes nothing: ${name}`, async () => {
    for (const argv of [args, ["status", ...args]]) {
      const { run, writes, reads, holds } = world({ ...changes, lane: ownHold });
      const result = await run(...argv);
      assert.deepEqual(holds, []);
      assert.match(result.text, text);
      assert.equal(result.code, code, result.text);
      assert.deepEqual(writes, []);
      assert.deepEqual(reads.filter((line) => /^gh (?!api )|^gh api .*(-X|-f|--method|--input)/.test(line)), [], "status only reads GitHub");
    }
  });

  test(`--go and --publish write nothing while waiting or stopped, and never take each other's step: ${name}`, async () => {
    for (const flag of ["--go", "--publish"]) {
      const { run, writes, holds } = world(changes);
      const [publishing, finished] = [name === "the nightly can be published", name === "everything is done"];
      if (code === 0 && !finished && publishing === (flag === "--publish")) continue;
      const result = await run(V5, flag);
      assert.deepEqual([...writes, ...holds], [], `${flag}: ${result.text}`);
      if (code === 0 && !finished) assert.match(result.text, /Nothing was done: the next step is .*, which needs --/, flag);
      else assert.match(result.text, text, flag);
      assert.equal(result.code, code === 0 && !finished ? 1 : code, result.text);
    }
  });
}

test("--go writes the bump, a plugin row and a notes skeleton on a new branch, then refuses the skeleton", async () => {
  const { w, run, writes } = withoutNotes(fresh);
  const { code, text } = await run(V5, "--go");
  assert.equal(code, 0, text);
  assert.ok(text.indexOf("owner's word") < text.indexOf("$ git switch"));
  assert.deepEqual(writes, [`git switch -c release/prep-${V5} ${MAIN}`, "write version.env", "write spec/data/official-plugins-history.json", `write ${NOTES}`]);
  assert.equal(w.files["version.env"], versionEnv(V5, 171));
  assert.match(w.files[NOTES], /^---\ndate: 2026-12-23\nheadline: /);
  writes.length = 0;
  const again = await run("--go");
  assert.equal(again.code, 1);
  assert.match(again.text, /still the skeleton/);
  assert.deepEqual(writes, []);
});

function notesHistory(build) {
  const dir = testFolder("nightly-notes-");
  const git = (...args) => {
    const result = spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.invalid", ...args], { cwd: dir, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.trimEnd();
  };
  const commit = (subject, file = NOTES) => {
    mkdirSync(join(dir, dirname(file)), { recursive: true });
    appendFileSync(join(dir, file), `${subject}\n`);
    git("add", file);
    git("commit", "-qm", subject);
  };
  const drop = (subject) => {
    git("rm", "-q", NOTES);
    git("commit", "-qm", subject);
  };
  const branch = (name, work) => {
    const from = git("branch", "--show-current");
    git("switch", "-qc", name);
    work();
    git("switch", "-q", from);
  };
  const merge = (name, subject) => git("merge", "-q", "--no-ff", name, "-m", subject);
  git("init", "-q", "-b", "main");
  commit("Start the notes");
  build({ commit, drop, branch, merge });
  return (args) => git(...args.map((arg) => (arg === MAIN ? "main" : arg)));
}

const NOTES_HISTORIES = {
  "a squash commit alone can block the nightly": {
    build({ commit }) {
      commit("Nightly notes (#20)");
    },
    read: [20],
    mentions: { 20: 901 },
    code: 1,
    says: /blocked +notes +they describe work that isn't on main: #901 \(A fix\)\. Merge it/,
  },
  "squashed and merged PRs, and not one that only changed code": {
    build({ commit, branch, merge }) {
      commit("Squashed notes (#20)");
      branch("fix/a.b_c-d", () => commit("Reword the notes"));
      merge("fix/a.b_c-d", "Merge pull request #21 from some-org/fix/a.b_c-d");
      branch("patch-1", () => commit("More words"));
      commit("Code on main meanwhile", "code.rs");
      merge("patch-1", "Merge pull request #22 from fork.owner/patch-1");
      branch("titled", () => commit("Tidy them"));
      merge("titled", "Merge titled with the PR title (#23)");
      branch("stack", () => commit("Squashed into a branch (#24)"));
      merge("stack", "Merge pull request #25 from owner/stack");
      branch("code-only", () => commit("Code only", "code.rs"));
      commit("Final notes (#26)");
      merge("code-only", "Merge pull request #27 from owner/code-only");
      commit("Fix a typo, see #98");
      commit("Explain Merge pull request #99 from upstream");
    },
    read: [20, 21, 22, 23, 24, 25, 26],
    mentions: { 21: 901, 27: 902 },
    code: 1,
    says: /blocked +notes +they describe work that isn't on main: #901 \(A fix\)\. Merge it/,
  },
  "none that deleted the notes before they were written again": {
    build({ commit, drop, branch, merge }) {
      branch("withdraw", () => drop("Drop the notes"));
      merge("withdraw", "Merge pull request #123 from owner/withdraw");
      commit("Notes again (#700)");
      drop("Withdraw them once more (#124)");
      commit("Final notes (#789)");
    },
    read: [700, 789],
    mentions: { 123: 901, 124: 902 },
    code: 0,
    says: /done +notes +no PR .* missing from main \(0 named/,
  },
  "a PR merged into a branch that was then merged": {
    build({ commit, branch, merge }) {
      branch("outer", () => {
        branch("inner", () => commit("Inner words"));
        merge("inner", "Merge pull request #456 from owner/inner");
      });
      merge("outer", "Merge pull request #123 from owner/outer");
    },
    read: [123, 456],
    mentions: { 456: 902 },
    code: 1,
    says: /blocked +notes +they describe work that isn't on main: #902 \(A fix\)\. Merge it/,
  },
};

for (const [name, { build, read, mentions, code, says }] of Object.entries(NOTES_HISTORIES)) {
  test(`the PRs that wrote the notes are read from a real history: ${name}`, async () => {
    const { run, reads } = world({
      log: notesHistory(build),
      writers: Object.fromEntries([...read, ...Object.keys(mentions)].map((number) => [number, { body: mentions[number] ? `Adds #${mentions[number]}.` : "" }])),
      items: Object.fromEntries(Object.values(mentions).map((number) => [number, {}])),
    });
    const result = await run();
    assert.deepEqual(reads.flatMap((line) => /\/pulls\/(\d+) --jq \{body\}$/.exec(line)?.[1] ?? []).map(Number).sort((a, b) => a - b), read, result.text);
    assert.match(result.text, says);
    assert.equal(result.code, code, result.text);
  });
}

test("thanks a person has checked no longer stop a nightly, and the output names them", async () => {
  const carried = (number) => `Thanks, [@maintainer](https://github.com/ardia-browser/ardia/pull/${number}).`;
  const { run, writes } = world({
    files: { [NOTES]: `- **It works.** ${carried(70)}\n- **So does this.** ${carried(80)}\n` },
    onMain: "A fix (#70)\nAnother (#80)",
    writers: { 70: { login: "maintainer", body: "Continues #71." }, 71: { login: "newcomer" }, 80: { login: "maintainer", body: "Continues #81." }, 81: { login: "someone" } },
  });
  const one = await run(V5, "--credit-checked", "70");
  assert.equal(one.code, 1);
  assert.match(one.text, /blocked +notes +they leave out who wrote a change: #80 thanks @maintainer.*Thanks checked by a person: #70\n/);
  assert.doesNotMatch(one.text, /newcomer/);
  const both = await run(V5, "--credit-checked", "70", "--credit-checked", "80");
  assert.equal(both.code, 0, both.text);
  assert.match(both.text, /done +notes .*Thanks checked by a person: #70, #80\n/);
  assert.match(both.text, new RegExp(`Next: scripts/release/nightly\\.mjs ${V5} --credit-checked 70 --credit-checked 80 --go`));
  assert.deepEqual(writes, []);
});

test("the bump starts from a clean checkout and keeps notes somebody already wrote", async () => {
  const dirty = world({ ...fresh, dirty: " M a.rs" });
  assert.match((await dirty.run(V5, "--go")).text, /uncommitted changes/);
  assert.deepEqual(dirty.writes, []);
  const written = world(fresh);
  await written.run(V5, "--go");
  assert.ok(!written.writes.includes(`write ${NOTES}`));
});

test("the bump PR needs an issue, holds only the bump, and never pushes to main, merges or labels", async () => {
  const bump = { ...fresh, files: {} };
  const none = world(bump);
  assert.match((await none.run("--go")).text, /every PR closes an issue/);
  assert.deepEqual(none.writes, []);
  const stray = world({ ...bump, changedFiles: "version.env\nengine/x.cc" });
  assert.match((await stray.run("--go", "--issue", "7")).text, /also changes engine\/x\.cc/);
  assert.ok(!stray.writes.some((line) => line.startsWith("git push")));
  const { run, writes } = world({ ...bump, changedFiles: "version.env", issue: "closed" });
  assert.equal((await run("--go", "--issue", "7")).code, 0);
  assert.equal(writes[0], "gh api -X PATCH repos/ardia-browser/ardia/issues/7 -f state=open");
  assert.ok(writes.includes(`git push origin HEAD:refs/heads/release/prep-${V5}`));
  assert.match(writes.at(-1), /^gh api repos\/ardia-browser\/ardia\/pulls [\s\S]*base=main[\s\S]*Closes #7$/);
  assert.doesNotMatch(writes.join("\n"), /label|merge|--admin|ALLOW_PUSH/);
});

test("the dry run is dispatched once, printed first, and only while no Release run is live and main stands still", async () => {
  const command = dispatched("-f inputs[dry_run]=true");
  const { run, writes, plans } = world();
  const { text } = await run("--go");
  assert.ok(text.includes(`$ ${command}`) && text.includes("Release run 200 started"), text);
  assert.deepEqual(writes, [command]);
  assert.match((await run("--go")).text, /waiting|running/);
  assert.equal(writes.filter((line) => line === command).length, 1);
  assert.equal(plans[0].DRY_RUN, "true");
  assert.equal(plans[0].GITHUB_SHA, MAIN);
  const live = JSON.stringify(dryRun({ id: 79, status: "queued", conclusion: null, branch: "side" }));
  const raced = world({ github: (line, turn) => (line.includes("release.yml/runs") && turn === 2 ? { status: 0, stdout: live, stderr: "" } : null) });
  assert.match((await raced.run("--go")).text, /Release run 79 .* is live: nothing was dispatched/);
  assert.deepEqual(raced.writes, []);
  const moved = world({ github: (line, turn) => (line.includes("/commits/main") && turn === 2 ? { status: 0, stdout: JSON.stringify({ sha: OLD }), stderr: "" } : null) });
  assert.match((await moved.run("--go")).text, /main moved/);
  assert.deepEqual(moved.writes, []);
});

test("a dispatch counts only once its run is listed, and a refusal that started one isn't repeated", async () => {
  for (const [changes, code, text] of [
    [{ exits: { gh: 1 } }, 1, /refused it and no run started/],
    [{ exits: { gh: 1 }, starts: {} }, 0, /Release run 200 started/],
    [{ exits: { gh: 1 }, starts: { title: "Release 0.2.52" } }, 1, /uncertain whether this started a run: 200 \(Release 0\.2\.52\) is new/],
    [{ starts: { sha: OLD } }, 1, /uncertain/],
    [{ starts: { branch: "side" } }, 1, /uncertain/],
    [{ starts: false }, 1, /lists no new run after 40 s/],
  ]) {
    const { run, writes } = world(changes);
    const answer = await run("--go");
    assert.equal(answer.code, code, answer.text);
    assert.match(answer.text, text);
    assert.equal(writes.length, 1);
  }
});

test("a build that really starts holds CI, dry run and publish alike, and a refused one doesn't", async () => {
  const until = "2026-12-23T04:00:00.000Z";
  const reason = `Nightly ${V5}, Release run 200`;
  const ready = { runs: [dryRun()], files: { [GATE]: passed() } };
  for (const [changes, flag] of [[{}, "--go"], [ready, "--publish"]]) {
    const { run, holds } = world(changes);
    const { code, text } = await run(V5, flag);
    assert.equal(code, 0, text);
    assert.deepEqual(holds, [{ mode: "release", reason, until }]);
    assert.ok(text.indexOf("Release run 200 started") < text.indexOf("Other agents' checks on CI wait for this build"), text);
    await run(V5, flag);
    await run();
    assert.equal(holds.length, 1, "looking again sets nothing");
  }
  for (const changes of [{ exits: { gh: 1 } }, { starts: false }, { starts: { sha: OLD } }]) {
    const { run, holds } = world(changes);
    assert.equal((await run("--go")).code, 1);
    assert.deepEqual(holds, []);
  }
});

test("the first --go after a build gives CI back, also when the build failed", async () => {
  for (const [changes, code] of [[{ runs: [dryRun()] }, 0], [{ runs: [dryRun({ conclusion: "failure" })] }, 1]]) {
    const { run, holds } = world({ ...changes, lane: ownHold });
    const { code: exit, text } = await run("--go");
    assert.equal(exit, code, text);
    assert.deepEqual(holds, [{ mode: "normal" }]);
  }
});

test("a switch that fails changes no step, exit code or command of a release", async () => {
  const ready = { runs: [dryRun()], files: { [GATE]: passed() } };
  for (const [changes, flag] of [[{}, "--go"], [ready, "--publish"], [{ runs: [dryRun()] }, "--go"]]) {
    const plain = world(changes);
    const expected = await plain.run(V5, flag);
    for (const broken of [{ lane: new Error("no network") }, { lane: { mode: "normal", unread: "no network" } }, { laneRefuses: true, lane: ownHold }]) {
      const { run, writes } = world({ ...changes, ...broken });
      const { code, text } = await run(V5, flag);
      assert.equal(code, expected.code, text);
      assert.deepEqual(writes, plain.writes);
      const about = (line) => /CI/.test(line) && /hold|held|wait/.test(line) && !line.startsWith("  ");
      assert.deepEqual(text.split("\n").filter((line) => !about(line)), expected.text.split("\n").filter((line) => !about(line)));
      assert.match(text, /^(CI isn't held for this build, which goes on as usual|The hold on CI is left as it is, and ends by itself): .*(no network|rejected)$/m);
    }
  }
});

test("a cancelled dry run, one of another version and one that failed on an older commit all lead to a new one", async () => {
  for (const [runs, oldVersion] of [[[dryRun({ conclusion: "cancelled" })]], [[dryRun({ sha: OLD })], V4], [[dryRun({ sha: OLD, conclusion: "failure" })]]]) {
    const { code, text } = await world({ runs, oldVersion }).run();
    assert.equal(code, 0, text);
    assert.match(text, /next +dry run/);
  }
});

test("the gate's verdict is kept with the run and DMG it judged, and only a pass leads on to publishing", async () => {
  const runs = [dryRun()];
  const good = world({ runs });
  assert.equal((await good.run("--go")).code, 0);
  assert.deepEqual(JSON.parse(good.w.files[GATE]), { run: 77, artifact: 900, exit: 0 });
  assert.match((await good.run()).text, /next +publish/);
  const gate = "scripts/release/nightly-gate.sh";
  const bad = world({ runs, exits: { [gate]: 1 } });
  assert.match((await bad.run("--go")).text, /owner has to decide/);
  bad.writes.length = 0;
  assert.equal((await bad.run(V5, "--publish")).code, 1);
  assert.deepEqual(bad.writes, []);
  const invalid = world({ runs, exits: { [gate]: 2 } });
  assert.equal((await invalid.run("--go")).code, 1);
  assert.equal(invalid.w.files[GATE], undefined);
});

test("--publish promotes exactly the gated dry run, after release.yml's own checks in publish mode", async () => {
  const ready = { runs: [dryRun()], files: { [GATE]: passed() } };
  const { run, writes, plans } = world(ready);
  assert.equal((await run(V5, "--publish")).code, 0);
  assert.deepEqual(writes, [dispatched("-f inputs[dry_run]=false -f inputs[from_run]=77")]);
  assert.equal(plans[0].DRY_RUN, "false");
  assert.equal(plans[0].FROM_RUN, "77");
  const go = world(ready);
  assert.match((await go.run("--go")).text, /Nothing was done: the next step is publish, which needs --publish/);
  assert.deepEqual(go.writes, []);
  const refused = world({ ...ready, plan: redPlan("source run 77's publish job didn't pass") });
  assert.equal((await refused.run(V5, "--publish")).code, 1);
  assert.deepEqual(refused.writes, []);
});

test("publishing doesn't wait for engines that reached main after the dry run", async () => {
  assert.match((await world({ keys: "missing", runs: [dryRun()], files: { [GATE]: passed() } }).run()).text, /next +publish/);
});

test("a GitHub read is tried three times, then the command stops", async () => {
  const flaky = world({ github: (line, turn) => (line.includes("/commits/main") && turn < 3 ? { status: 1, stdout: "", stderr: "HTTP 502" } : null) });
  assert.equal((await flaky.run()).code, 0);
  assert.deepEqual(flaky.sleeps, [2000, 4000]);
  const limited = world({ github: (line, turn) => (line.includes("/commits/main") && turn < 3 ? { status: 1, stdout: "", stderr: "gh: API rate limit exceeded for user ID 1." } : null) });
  assert.equal((await limited.run()).code, 0);
  assert.deepEqual(limited.sleeps, [20_000, 40_000]);
  const blip = world({ plan: [...redPlan("couldn't read the checks of the port commit: HTTP 503"), { status: 0, stdout: "", stderr: "" }] });
  assert.match((await blip.run()).text, /next +dry run/);
  const down = world({ plan: redPlan("couldn't ask GitHub whether it is published: HTTP 503") });
  const { code, text } = await down.run("--go");
  assert.equal(code, 1);
  assert.match(text, /no answer after 3 tries/);
  assert.equal(down.plans.length, 3);
  assert.deepEqual(down.writes, []);
});

test("after publishing, --go updates the tap, then opens the downloads PR", async () => {
  const tap = world({ ...out, cask: V4 });
  await tap.run("--go");
  assert.deepEqual(tap.writes, [`scripts/release/update-tap.sh ${V5}`]);
  const site = world({ ...out, pins: V4, onWrite: (line, w) => line.includes("site-version") && PINS.forEach((file, i) => (w.files[file] = pins(V5)[i])) });
  const { code, text } = await site.run("--go", "--issue", "7");
  assert.equal(code, 0, text);
  assert.ok(site.writes.includes(`git push origin HEAD:refs/heads/release/site-${V5}`));
  assert.match(site.writes.at(-1), /Closes #7$/);
});

test("only the nightly on main or the next one is taken, and a stable goes to the release skill", async () => {
  for (const argv of [["0.2.53"], ["0.2.53", "--go"], ["nonsense"], ["status", "--go"], ["--go", "--publish"], ["--publish"], ["--issue", "x"], ["--credit-checked", "x"], ["--force"]]) {
    const { run, writes, reads } = world();
    assert.equal((await run(...argv)).code, 64, argv.join(" "));
    assert.deepEqual([...writes, ...reads], []);
  }
  assert.match((await world({ mainVersion: "0.2.53" }).run("--go")).text, /a stable that isn't published/);
  assert.match((await world().run("0.2.53-nightly.9", "--go")).text, /neither main's version/);
  assert.match((await world().run("0.2.53-nightly.6", "--go")).text, /isn't published yet: finish that one first/);
  assert.equal(nextNightly("0.2.53-nightly.9"), "0.2.53-nightly.10");
  assert.equal(nextNightly("0.2.53"), "0.2.54-nightly.1");
});

test("the plugin history gains one row and keeps the file's layout", () => {
  const text = repoFile("spec/data/official-plugins-history.json");
  const pin = JSON.parse(repoFile("spec/data/official-plugins.json"));
  const next = historyWith(text, pin, "9.9.9-nightly.1");
  const added = next.split("\n").filter((line) => !text.split("\n").includes(line));
  assert.ok(added.some((line) => line.includes('"release": "v9.9.9-nightly.1"')));
  assert.equal(JSON.parse(next).plugins.cli.at(-1).artifact, pin.plugins.find(({ name }) => name === "cli").artifacts["macos-arm64"].sha256);
  assert.throws(() => historyWith(JSON.stringify(JSON.parse(text)), pin, "9.9.9-nightly.1"), /isn't laid out/);
});

test("release.yml still names its runs the way this command finds them", () => {
  const name = /^run-name: (.*)$/m.exec(repoFile(".github/workflows/release.yml"))[1];
  assert.match(name, /SignPath Windows/);
  assert.match(name, /Release \{0\}\{1\}/);
  assert.match(repoFile(".github/workflows/deploy.yml"), /\n  site:\n[\s\S]*uses: \.\/\.github\/workflows\/_deploy-site\.yml/);
  assert.match(repoFile(".github/workflows/_deploy-site.yml"), /\n  deploy:\n/);
});

test("a newer successful SignPath dry run does not mask the release candidate", async () => {
  const { run } = world({ runs: [dryRun({ id: 99, title: `SignPath Windows ${V5} (test-signing)` }), dryRun()], files: { [GATE]: passed() } });
  const result = await run();
  assert.equal(result.code, 0, result.text);
  assert.match(result.text, /next +publish[\s\S]*inputs\[from_run\]=77/);
});

test("nightly runs the same preflight and promotion checks as release.yml", () => {
  const script = planScript(repoFile(".github/workflows/release.yml"));
  assert.match(script, /^set -euo pipefail\n/);
  assert.match(script, /node scripts\/release\/preflight\.mjs "\$VERSION" --github --mode "\$mode"/);
  assert.match(script, /scripts\/release\/release-source\.sh "\$GITHUB_OUTPUT"/);
  assert.doesNotMatch(script, /git (?:checkout|switch|reset)/, "it runs in a person's checkout");
  assert.match(script, /workflows\/ci\.yml\/runs\?branch=main&event=push&head_sha=\$target_sha/);
  assert.doesNotMatch(script, /\$\{\{/);
  assert.equal(spawnSync("bash", ["-n"], { input: script }).status, 0);

  const dir = testFolder("release-plan-");
  const bin = join(dir, "bin");
  const scriptsDir = join(dir, "scripts/release");
  const outFile = join(dir, "github-output");
  spawnSync("mkdir", ["-p", bin, scriptsDir]);
  writeFileSync(join(scriptsDir, "preflight.mjs"), "process.exitCode = 0;\n");
  writeFileSync(join(scriptsDir, "release-source.sh"), '#!/usr/bin/env bash\necho "source_sha=${PROMOTED_SHA:-$GITHUB_SHA}" >> "$1"\n');
  chmodSync(join(scriptsDir, "release-source.sh"), 0o755);
  writeFileSync(join(bin, "gh"), '#!/usr/bin/env bash\necho "$*" >> "$GH_LOG"\ncase "$*" in\n  *verify-formal.yml*) printf "%s\\n" "${GH_FORMAL_REPLY:-}" ;;\n  *engine.yml*) printf "%s\\n" "${GH_ENGINE_REPLY:-}" ;;\n  *) printf "%s\\n" "$GH_REPLY" ;;\nesac\n');
  chmodSync(join(bin, "gh"), 0o755);
  const runPlan = (reply, extraEnv = {}) => {
    writeFileSync(outFile, "");
    const logFile = join(dir, "gh.log");
    writeFileSync(logFile, "");
    const res = spawnSync("bash", ["-c", script], {
      cwd: dir,
      encoding: "utf8",
      env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, VERSION: V5, DRY_RUN: "true", FROM_RUN: "", GITHUB_REPOSITORY: "ardia-browser/ardia", GITHUB_SHA: MAIN, GITHUB_OUTPUT: outFile, GH_LOG: logFile, GH_REPLY: reply, ...extraEnv },
    });
    return { ...res, log: readFileSync(logFile, "utf8"), out: readFileSync(outFile, "utf8") };
  };
  assert.equal(runPlan("12\tcompleted\tsuccess").status, 0);
  const failed = runPlan("12\tcompleted\tfailure");
  assert.equal(failed.status, 1);
  assert.match(failed.stdout, /main's CI failed for .*run 12: failure/);
  const pending = runPlan("13\tin_progress\t");
  assert.equal(pending.status, 1);
  assert.match(pending.stdout, /still has checks running \(run 13: in_progress\)/);
  const missing = runPlan("");
  assert.equal(missing.status, 1);
  assert.match(missing.stdout, /hasn't run for .* yet/);
  const formalFailed = runPlan("12\tcompleted\tsuccess", { GH_FORMAL_REPLY: "21\tcompleted\tfailure" });
  assert.equal(formalFailed.status, 1);
  assert.match(formalFailed.stdout, /verify-formal\.yml failed for .*run 21: failure/);
  const enginePending = runPlan("12\tcompleted\tsuccess", { GH_ENGINE_REPLY: "22\tin_progress\t" });
  assert.equal(enginePending.status, 1);
  assert.match(enginePending.stdout, /engine\.yml for .*is still running \(run 22: in_progress\)/);
  const promoted = runPlan("14\tcompleted\tsuccess", { DRY_RUN: "false", FROM_RUN: "77", PROMOTED_SHA: OLD });
  assert.equal(promoted.status, 0, promoted.stdout + promoted.stderr);
  assert.match(promoted.log, new RegExp(`head_sha=${OLD}`));
  assert.match(promoted.out, new RegExp(`source_sha=${OLD}`));
});
