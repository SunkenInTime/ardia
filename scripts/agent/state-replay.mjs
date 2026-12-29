import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { appendFileSync, copyFileSync, existsSync, lstatSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { build, counted, grouped, startProblem, testRuns } from "./state-hunt.mjs";

const TESTS = "crates/ardia-state/tests/integration/action_sequences.rs";
const SIGNALS = ["SIGINT", "SIGTERM"];
const VERDICTS = [
  ["new", "fail only here"],
  ["changed", "fail in another way here"],
  ["fixed", "fixed here"],
  ["same", "fail the same way in both"],
  ["fine", "fail in neither"],
];

const PART = String.raw`vec!\[|Box::new\(|Crafted \{|(?:tabs|groups|folders|splits|active|wild): |(?:true|false|[A-Z][A-Za-z]*|\d+)(?![\w:!])|[()\]},]| `;
const INPUT = new RegExp(`^vec!\\[(?:${PART})*\\]$`);

export function savedInputs(text) {
  const inputs = text.split(/\r?\n/).flatMap((line) => /vec!\[.*\]\s*$/.exec(line)?.[0].trim() ?? []);
  const refused = inputs.find((input) => !INPUT.test(input));
  if (refused) throw new Error(`a line has more than steps of the random test in its vec![…], so nothing was run: ${refused.slice(0, 300)}`);
  return [...new Set(inputs)];
}

const testName = (id, at) => `state_hunt_replay_${id}_${at}`;

export function checkOf(source, test) {
  const name = test.split("::").at(-1).replace(/[^\w]/g, "\\$&");
  const body = new RegExp(`fn ${name}\\(ops in [^{]*\\{\\s*(\\w+)\\(&ops\\)\\?;\\s*\\}`).exec(source);
  if (!body) throw new Error(`${test} isn't a random test whose inputs can be replayed`);
  return body[1];
}

export function replayTests(inputs, id, check) {
  const tests = inputs.map(
    (input, at) => `
#[test]
fn ${testName(id, at)}() {
    #[allow(unused_imports)]
    use Lane::*;
    use Op::*;
    let ops: Vec<Op> = ${input};
    state_hunt_replay(&ops);
}
`,
  );
  return `
fn state_hunt_replay(ops: &[Op]) {
    let said = match std::panic::catch_unwind(|| ${check}(ops)) {
        Ok(Ok(())) => return,
        Ok(Err(failed)) => failed.to_string().trim_start_matches("Case failed: ").to_owned(),
        Err(panic) => panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .unwrap_or_default(),
    };
    println!("Test failed: {said}\\nminimal failing input: ops = []\\n\\tsuccesses: 0");
    panic!("the replay failed");
}
${tests.join("")}`;
}

const withoutPlace = (message) =>
  message
    .replace(/ at \S+\.rs:\d+\.?$/, "")
    .replace(/state_hunt_replay_\w+/g, "")
    .replace(/(thread '[^']*') \(\d+\)/g, "$1");

export function verdictOf(before, here) {
  if (!before) return here ? "new" : "fine";
  if (!here) return "fixed";
  return withoutPlace(before.message) === withoutPlace(here.message) ? "same" : "changed";
}

function git(root, args, env = {}, input = "") {
  const run = spawnSync("git", args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28, input, env: { ...process.env, ...env } });
  if (run.status !== 0) throw new Error(`git ${args[0]} failed: ${(run.stderr || run.error?.message || "").trim()}`);
  return run.stdout.trim();
}

function commitOf(root, ref) {
  const known = spawnSync("git", ["rev-parse", "--verify", "--quiet", `${ref}^{commit}`], { cwd: root, encoding: "utf8" });
  if (known.status === 0) return known.stdout.trim();
  if (!process.env.GITHUB_ACTIONS) throw new Error(`${ref} isn't a commit in this checkout`);
  const fetched = spawnSync(join(root, "scripts/lib/git-fetch"), ["-C", root, "-q", "--depth", "1", "origin", ref], { stdio: ["ignore", "inherit", "inherit"] });
  if (fetched.status !== 0) throw new Error(`${ref} couldn't be fetched; name it by its full commit id`);
  return git(root, ["rev-parse", "FETCH_HEAD"]);
}

function onDisk(file) {
  try {
    lstatSync(file);
    return true;
  } catch (error) {
    if (error.code === "ENOENT" || error.code === "ENOTDIR") return false;
    throw error;
  }
}

function seeEveryChange(root, env) {
  const files = git(root, ["ls-files", "-v", "-z"], env).split("\0")
    .filter((entry) => /^[a-zS] /.test(entry))
    .filter((entry) => !/^s/i.test(entry) || onDisk(join(root, entry.slice(2))))
    .map((entry) => entry.slice(2));
  if (!files.length) return;
  const input = files.join("\0") + "\0";
  for (const flag of ["--no-assume-unchanged", "--no-skip-worktree"]) git(root, ["update-index", flag, "-z", "--stdin"], env, input);
}

function checkoutAsCommit(root, scratch) {
  const env = { GIT_INDEX_FILE: join(scratch, "index") };
  const index = resolve(root, git(root, ["rev-parse", "--git-path", "index"]));
  if (existsSync(index)) copyFileSync(index, env.GIT_INDEX_FILE);
  seeEveryChange(root, env);
  git(root, ["add", "--all"], env);
  const person = { GIT_AUTHOR_NAME: "state-hunt", GIT_AUTHOR_EMAIL: "state-hunt@localhost", GIT_COMMITTER_NAME: "state-hunt", GIT_COMMITTER_EMAIL: "state-hunt@localhost" };
  return git(root, ["commit-tree", "-p", "HEAD", "-m", "state-hunt replay", git(root, ["write-tree"], env)], person);
}

async function replayAt(tree, commit, inputs, { jobs, targetDir, test, halt }) {
  const id = `${commit.slice(0, 11)}_${randomBytes(4).toString("hex")}`;
  git(tree, ["checkout", "--quiet", "--force", "--detach", commit]);
  appendFileSync(join(tree, TESTS), replayTests(inputs, id, checkOf(readFileSync(join(tree, TESTS), "utf8"), test)));
  const built = await build(tree, targetDir, halt);
  if (!built) return null;
  const exe = join(tree, "..", `tests-${id}`);
  copyFileSync(built, exe);
  const tests = testRuns(exe, { cwd: join(tree, "crates/ardia-state"), cases: 1 });
  const found = Array(inputs.length);
  let next = 0;
  halt.callOff = tests.callOff;
  const worker = async () => {
    while (!halt.error && next < inputs.length) {
      const at = next++;
      const run = await tests.start(`action_sequences::${testName(id, at)}`, "--exact").catch(halt.now);
      if (!run) return;
      const problem = run.missing ? new Error(`the replay of input ${at + 1} isn't in the test program, which is from another build`) : startProblem(run);
      if (problem) return halt.now(problem);
      found[at] = run.failure ?? null;
    }
  };
  await Promise.all(Array.from({ length: Math.min(jobs, inputs.length) }, worker));
  if (halt.error) throw halt.error;
  return found;
}

function report(title, failures, show) {
  if (!failures.length) return;
  console.log(`\n${String(failures.length).padStart(5)}  ${title}`);
  for (const { kind, found } of grouped(failures)) {
    console.log(`       ${found.length}x ${kind}`);
    for (const { input } of found.slice(0, show)) console.log(`          ${input}`);
  }
}

export async function replay(root, { list, before, jobs, show, out, test }) {
  const inputs = savedInputs(readFileSync(resolve(list), "utf8"));
  if (!inputs.length) throw new Error(`${list} has no input: a line that ends in vec![…]`);
  const scratch = mkdtempSync(join(tmpdir(), "state-hunt-replay-"));
  const tree = join(scratch, "tree");
  const halt = {
    error: null,
    callOff: () => {},
    now: (error) => {
      halt.error ??= error;
      halt.callOff();
    },
  };
  const interrupt = (signal, number) => halt.now(Object.assign(new Error(`stopped by ${signal}`), { exitCode: 128 + number }));
  for (const signal of SIGNALS) process.on(signal, interrupt);
  try {
    const sides = [["here", checkoutAsCommit(root, scratch)]];
    if (before) sides.unshift(["before", commitOf(root, before)]);
    git(root, ["worktree", "add", "--quiet", "--detach", "--no-checkout", tree, sides[0][1]]);
    const found = {};
    for (const [side, commit] of sides) {
      console.log(`state-hunt: replaying ${counted(inputs.length, "input")} ${side === "here" ? "here" : `at ${commit.slice(0, 11)}`}`);
      found[side] = await replayAt(tree, commit, inputs, { jobs, targetDir: join(out, "build"), test, halt });
      if (!found[side]) throw new Error(side === "here" ? "the inputs didn't build here" : `the inputs didn't build at ${before}, which may be older than a step they use`);
    }
    const named = (failure, at) => failure && { ...failure, input: inputs[at] };
    if (!before) {
      const failing = found.here.map(named).filter(Boolean);
      console.log(`\nstate-hunt: ${failing.length} of ${counted(inputs.length, "input")} fail here`);
      return report("fail here", failing, show);
    }
    const verdicts = inputs.map((_, at) => verdictOf(found.before[at], found.here[at]));
    const count = (verdict) => verdicts.filter((one) => one === verdict).length;
    console.log(`\nstate-hunt: ${counted(inputs.length, "input")}: ${VERDICTS.map(([verdict, said]) => `${count(verdict)} ${said}`).join(", ")}`);
    for (const [verdict, said] of VERDICTS) {
      const failures = inputs.map((_, at) => verdicts[at] === verdict && named(found.here[at] ?? found.before[at], at));
      report(said, failures.filter(Boolean), verdict === "same" ? 0 : show);
    }
  } finally {
    if (!halt.keepTree) {
      spawnSync("git", ["worktree", "remove", "--force", tree], { cwd: root });
      rmSync(scratch, { recursive: true, force: true });
    }
    for (const signal of SIGNALS) process.off(signal, interrupt);
  }
}
