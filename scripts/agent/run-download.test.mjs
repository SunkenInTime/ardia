import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";

const YAML = requirePackage("yaml");

const here = dirname(fileURLToPath(import.meta.url));
const workflow = YAML.parse(readFileSync(join(here, "../../.github/workflows/agent-check.yml"), "utf8"));
const job = workflow.jobs.run;
const step = (name) => job.steps.find((candidate) => candidate.name === name);
const download = step("Download artifacts of other runs");
const notWindows = { skip: process.platform === "win32" && "drives bash scripts" };
const scratch = realpathSync(mkdtempSync(join(tmpdir(), "agent-run-download-")));
test.after(() => rmSync(scratch, { recursive: true, force: true }));

const bin = join(scratch, "bin");
const ghLog = join(scratch, "gh.log");
mkdirSync(bin);
writeFileSync(
  join(bin, "gh"),
  `#!/bin/bash
echo "$*" >> "${ghLog}"
case "$*" in
  "auth token") ;;
  "run download 5150 "*) bash -c "$FAKE_DOWNLOAD" download "\${!#}" ;;
  "run download"*) ;;
  *dispatches*) echo '{"workflow_run_id": 5150, "html_url": "https://example.invalid/runs/5150"}' ;;
  *"actions/runs/5150 --jq .html_url") echo https://example.invalid/runs/5150 ;;
  *"actions/runs/5150 --jq"*) echo "completed \${FAKE_CONCLUSION:-success}" ;;
  *"actions/runs/5150/jobs"*) ;;
  *) exit 1 ;;
esac
`,
);
chmodSync(join(bin, "gh"), 0o755);
const env = (extra) => ({ ...process.env, PATH: `${bin}:${process.env.PATH}`, ...extra });

test("only the download step holds a token, which can read and never write, and it runs before any of the branch's code", () => {
  assert.deepEqual(workflow.permissions, { contents: "read" });
  assert.deepEqual(job.permissions, { actions: "read", contents: "read" });
  const holdsToken = (value) => /github\.token|GITHUB_TOKEN|GH_TOKEN|secrets\./.test(JSON.stringify(value));
  assert.equal(holdsToken(job.env), false, "the job's environment reaches every step");
  assert.deepEqual(job.steps.filter(holdsToken), [download]);
  assert.equal(step("Run").env.AGENT_DOWNLOADS, "${{ runner.temp }}/agent-downloads");
  const checkouts = job.steps.filter((candidate) => candidate.uses?.startsWith("actions/checkout@"));
  assert.equal(checkouts.length, 2);
  for (const checkout of checkouts) {
    assert.equal(checkout.with["persist-credentials"], false);
    assert.ok(job.steps.indexOf(download) < job.steps.indexOf(checkout));
  }
  assert.ok(job.steps.indexOf(step("Inputs")) < job.steps.indexOf(download), "the list is checked first");
});

test("the workflow takes only run ids with plain artifact names", notWindows, () => {
  const check = (list) =>
    spawnSync("bash", ["-eo", "pipefail", "-c", step("Inputs").run], {
      encoding: "utf8",
      env: env({ AGENT_SHA: "f".repeat(40), AGENT_NONCE: "n", AGENT_ARTIFACT: "", AGENT_DOWNLOAD_LIST: list }),
    });
  for (const list of ["", "5/a", "50951110938/linux-ci-bins-x64 50948729909/linux-ci-bins-x64"]) {
    const { status, stderr } = check(list);
    assert.equal(status, 0, `${list}: ${stderr}`);
  }
  for (const list of ["a/b", "5/", "5/../x", "5/a/b", "5/a  6/b", " 5/a", "5/a\n6/b", "5/$(id)", "5/*", "5/-D", "-R/x"]) {
    const { status, stdout } = check(list);
    assert.equal(status, 1, JSON.stringify(list));
    assert.match(stdout, /::error::downloads must be/);
  }
});

test("each artifact goes to its own folder, from this repository", notWindows, () => {
  rmSync(ghLog, { force: true });
  const { status, stderr } = spawnSync("bash", ["-eo", "pipefail", "-c", download.run], {
    encoding: "utf8",
    env: env({ AGENT_DOWNLOAD_LIST: "11/bins 22/bins", GITHUB_REPOSITORY: "o/r", RUNNER_TEMP: "/runner" }),
  });
  assert.equal(status, 0, stderr);
  assert.deepEqual(readFileSync(ghLog, "utf8").trim().split("\n").toSorted(), [
    "run download 11 -R o/r -n bins -D /runner/agent-downloads/11/bins",
    "run download 22 -R o/r -n bins -D /runner/agent-downloads/22/bins",
  ]);
});

test("artifacts download at the same time, and the step fails once all are done if one of them failed", notWindows, () => {
  const dir = join(scratch, "together");
  mkdirSync(dir);
  writeFileSync(
    join(dir, "gh"),
    `#!/bin/bash
touch "${dir}/started-$3"
for _ in $(seq 1 200); do [ -e "${dir}/started-11" ] && [ -e "${dir}/started-22" ] && break; sleep 0.05; done
[ -e "${dir}/started-11" ] && [ -e "${dir}/started-22" ] || exit 9
[ "$3" != "$FAILS" ] || exit 1
sleep 0.3
echo "$3" >> "${dir}/done"
`,
    { mode: 0o755 },
  );
  const fetched = (FAILS, first = "bins") => {
    for (const name of ["started-11", "started-22", "done"]) rmSync(join(dir, name), { force: true });
    const { status } = spawnSync("bash", ["--norc", "-eo", "pipefail", "-c", download.run], {
      encoding: "utf8",
      env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, FAILS, AGENT_DOWNLOAD_LIST: `11/${first} 22/bins`, GITHUB_REPOSITORY: "o/r", RUNNER_TEMP: "/runner" },
    });
    return [status, readFileSync(join(dir, "done"), "utf8").trim().split("\n").toSorted().join(" ")];
  };
  assert.deepEqual(fetched("none"), [0, "11 22"]);
  assert.deepEqual(fetched("11"), [1, "22"], "the first one fails");
  assert.deepEqual(fetched("22"), [1, "11"], "the last one fails");
  assert.deepEqual(fetched("11", "film-macos-app-arm64-x"), [0, "22"], "a kept app that is gone is built again instead");
});

const repo = join(scratch, "repo");
const git = (...args) => execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { stdio: "ignore" });
if (process.platform !== "win32") {
  mkdirSync(join(repo, "scripts", "agent"), { recursive: true });
  mkdirSync(join(repo, "scripts", "lib"), { recursive: true });
  for (const name of ["run", "deadline"]) copyFileSync(join(here, name), join(repo, "scripts", "agent", name));
  copyFileSync(join(here, "../lib/current-copy.sh"), join(repo, "scripts", "lib", "current-copy.sh"));
  execFileSync("git", ["init", "-q", "--bare", "-b", "main", join(scratch, "origin.git")]);
  git("init", "-q", "-b", "main");
  git("add", ".");
  git("commit", "-q", "-m", "init");
  git("remote", "add", "origin", join(scratch, "origin.git"));
  git("push", "-q", "-u", "origin", "main");
}

const packed = join(scratch, "packed.tgz");
function agentRun(...args) {
  const extra = typeof args[0] === "object" ? args.shift() : {};
  rmSync(ghLog, { force: true });
  const result = spawnSync(join(repo, "scripts", "agent", "run"), args, {
    cwd: repo,
    encoding: "utf8",
    timeout: 60_000,
    env: env({ AC_RUN_FIRST_POLL: "0", AC_RUN_HOSTS: "", AC_RUN_MIN_FREE_GB: "0", ...extra }),
  });
  const calls = existsSync(ghLog) ? readFileSync(ghLog, "utf8").split("\n") : [];
  return { ...result, downloads: calls.filter((line) => line.startsWith("run download 5150 ")).map((line) => line.split(" ").at(-1)), dispatch: calls.find((line) => line.includes("dispatches")) };
}

test("--download sends every artifact to CI, and a run without it still suits a workflow that has no such input", notWindows, () => {
  const both = agentRun("--runner", "ubuntu", "--download", "11/bins", "--download", "22/bins", "--", "true");
  assert.equal(both.status, 0, both.stderr);
  assert.match(both.dispatch, /inputs\[downloads\]=11\/bins 22\/bins /);
  const auto = agentRun("--download", "11/bins", "--", "echo", "RAN_HERE");
  assert.equal(auto.status, 0, auto.stderr);
  assert.doesNotMatch(auto.stdout, /RAN_HERE/);
  assert.match(auto.dispatch, /inputs\[downloads\]=11\/bins /);
  const without = agentRun("--runner", "ubuntu", "--", "true");
  assert.equal(without.status, 0, without.stderr);
  assert.doesNotMatch(without.dispatch, /downloads/);
});

test("--download refuses other places to run and anything but RUN_ID/NAME", notWindows, () => {
  for (const args of [["--local", "--download", "1/a"], ["--host", "mini2", "--download", "1/a"], ["--download", "a"], ["--download", "1/a 2/b"], ["--download", "1/../a"]]) {
    const { status, stderr, dispatch } = agentRun(...args, "--", "true");
    assert.equal(status, 64, `${args}: ${stderr}`);
    assert.match(stderr, /--download/);
    assert.equal(dispatch, undefined);
  }
});

function fetchArtifact(FAKE_DOWNLOAD, { keeps = false } = {}) {
  const tries = join(scratch, "tries");
  rmSync(tries, { force: true });
  rmSync(join(repo, "sent"), { recursive: true, force: true });
  const source = join(scratch, "sent");
  mkdirSync(source, { recursive: true });
  writeFileSync(join(source, "out.txt"), "whole\n");
  execFileSync("tar", ["-czf", packed, "-C", source, "."]);
  const result = agentRun({ FAKE_DOWNLOAD: `echo try >> "${tries}"; first() { [ "$(grep -c "" "${tries}")" = 1 ]; }; send() { cp "${packed}" "$1/artifact.tgz"; }; ${FAKE_DOWNLOAD}`, AC_RUN_DOWNLOAD_TIMEOUT: "2" }, "--runner", "ubuntu", "--artifact", "sent", "--", "true");
  const out = join(repo, "sent", "out.txt");
  for (const folder of result.downloads) {
    assert.equal(existsSync(keeps ? join(folder, "artifact.tgz") : folder), keeps, `${folder} is ${keeps ? "gone or empty" : "left behind"}`);
    rmSync(folder, { recursive: true, force: true });
  }
  assert.equal(new Set(result.downloads).size, result.downloads.length, "each try gets its own folder");
  return { ...result, out: existsSync(out) && readFileSync(out, "utf8") };
}

test("an artifact download that hangs is stopped with what it started, cleaned up and tried once more", notWindows, () => {
  const pid = join(scratch, "hung.pid");
  const { status, stderr, downloads, out } = fetchArtifact(`if first; then echo part > "$1/artifact.tgz"; echo part > "$1/half"; sleep 300 & echo $! > "${pid}"; wait; else send "$1"; fi`);
  assert.equal(status, 0, stderr);
  assert.equal(downloads.length, 2);
  assert.match(stderr, /the artifact didn't download \(it took over 2s\); trying once more/);
  assert.equal(out, "whole\n");
  assert.throws(() => process.kill(Number(readFileSync(pid, "utf8")), 0), { code: "ESRCH" });
});

test("a failed artifact download is tried once more, and only once", notWindows, () => {
  const once = fetchArtifact('if first; then echo part > "$1/artifact.tgz"; echo "error downloading agent-check: connection reset" >&2; exit 1; fi; send "$1"');
  assert.equal(once.downloads.length, 2);
  assert.match(once.stderr, /\(error downloading agent-check: connection reset\); trying once more/);
  assert.equal(once.out, "whole\n");
  const never = fetchArtifact("sleep 300");
  assert.equal(never.status, 1, never.stderr);
  assert.equal(never.downloads.length, 2);
  assert.match(never.stderr, /get it later with: gh run download 5150 -n agent-check-/);
  assert.match(never.stderr, /the CI run itself passed, but its artifact isn't in place: \S+\n$/);
  assert.equal(never.out, false);
});

test("an artifact that can't be unpacked isn't called in place, and its download is kept", notWindows, () => {
  const broken = {
    "a cut-off archive": 'head -c 60 "$0.whole" > "$1/artifact.tgz"',
    "a file where the folder goes": `send "$1"; echo mine > "${join(repo, "sent")}"`,
  };
  for (const [what, download] of Object.entries(broken)) {
    const { status, stderr, downloads } = fetchArtifact(download.replace("$0.whole", packed), { keeps: true });
    assert.equal(status, 1, `${what}: ${stderr}`);
    assert.equal(downloads.length, 1, `${what}: ${stderr}`);
    assert.ok(stderr.includes(`couldn't unpack the artifact into ${join(repo, "sent")}, so what is there may be incomplete; the download is in ${downloads[0]}/artifact.tgz`) || stderr.includes(`couldn't unpack the artifact into ${repo},`), `${what}: ${stderr}`);
    assert.doesNotMatch(stderr, /artifact in |CI run passed:/, what);
  }
  rmSync(join(repo, "sent"), { recursive: true, force: true });
});

test("an artifact that downloads at once isn't fetched again, and one that doesn't exist isn't asked for twice", notWindows, () => {
  const good = fetchArtifact('send "$1"');
  assert.deepEqual([good.downloads.length, good.out], [1, "whole\n"]);
  assert.doesNotMatch(good.stderr, /trying once more/);
  const missing = fetchArtifact('echo "no valid artifacts found to download" >&2; exit 1');
  assert.deepEqual([missing.status, missing.downloads.length], [1, 1]);
  assert.match(missing.stderr, /GitHub has no artifact of this run/);
});

test("--no-download leaves the artifact on CI and prints what --download takes", notWindows, () => {
  const kept = join(repo, "kept.txt");
  writeFileSync(kept, "mine\n");
  for (const [FAKE_CONCLUSION, code] of [["success", 0], ["failure", 1]]) {
    for (const artifact of ["kept.txt", "never-made"]) {
      const { status, stderr, downloads, dispatch } = agentRun({ FAKE_CONCLUSION }, "--artifact", artifact, "--no-download", "--", "true");
      assert.equal(status, code, stderr);
      assert.ok(dispatch.includes(`inputs[artifact]=${artifact} `), dispatch);
      assert.deepEqual(downloads, []);
      const nonce = dispatch.match(/inputs\[nonce\]=(\S+)/)[1];
      assert.ok(stderr.includes(`--download 5150/agent-check-${nonce}\n`), stderr);
      assert.equal(stderr.includes("artifact left on CI"), code === 0, stderr);
    }
  }
  assert.equal(readFileSync(kept, "utf8"), "mine\n");
  assert.equal(existsSync(join(repo, "never-made")), false);
  rmSync(kept);
});

test("--no-download refuses to go without --artifact, or with --local or --host", notWindows, () => {
  for (const [args, problem] of [
    [["--no-download"], /--no-download .* needs --artifact PATH/],
    [["--ci", "--no-download"], /--no-download .* needs --artifact PATH/],
    [["--local", "--artifact", "sent", "--no-download"], /--no-download works only on CI/],
    [["--host", "mini9", "--artifact", "sent", "--no-download"], /--no-download works only on CI/],
  ]) {
    const { status, stderr, dispatch } = agentRun(...args, "--", "true");
    assert.equal(status, 64, `${args}: ${stderr}`);
    assert.match(stderr, problem);
    assert.equal(dispatch, undefined);
  }
});

test("a built program that stays on CI doesn't need a Mac", notWindows, () => {
  const build = ["--ci", "--artifact", "target/debug/ardia-app", "--", "cargo", "build", "-p", "ardia-app"];
  assert.match(agentRun(...build).dispatch, /inputs\[runner\]=macos /);
  assert.match(agentRun("--no-download", ...build).dispatch, /inputs\[runner\]=ubuntu /);
});

test("an edit of the same length as what was committed in the same second still reaches CI", notWindows, () => {
  const [limit, index] = [join(repo, "limit.txt"), join(repo, ".git", "index")];
  const second = Math.floor(Date.now() / 1000) - 60;
  const write = (text) => {
    writeFileSync(limit, text);
    utimesSync(limit, second, second);
  };
  git("config", "core.trustctime", "false");
  write("10\n");
  git("add", "limit.txt");
  git("commit", "-q", "-m", "limit");
  write("20\n");
  utimesSync(index, second, second);
  const { status, stderr, dispatch } = agentRun("--ci", "--runner", "ubuntu", "--", "true");
  assert.equal(status, 0, stderr);
  const sent = dispatch.match(/inputs\[sha\]=([0-9a-f]{40})/)[1];
  assert.equal(execFileSync("git", ["-C", repo, "show", `${sent}:limit.txt`], { encoding: "utf8" }), "20\n");
});
