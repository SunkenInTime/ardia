import { existsSync, mkdtempSync, realpathSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, posix } from "node:path";
import { changeBase, gitIn } from "../lib/change-base.mjs";
import RULES from "./main-already-fails.json" with { type: "json" };

const CHANGES_PACKAGES = /(?:^|\/)(?:package(?:-lock)?\.json|pnpm-(?:lock|workspace)\.yaml|\.npmrc)$|^scripts\/lib\/packages\.mjs$/;
const isList = (value) => Array.isArray(value) && value.every((finding) => typeof finding === "string");
const comparesLists = ({ operator, actual, expected }) => /^deep(?:Strict)?Equal$/.test(operator) && isList(actual) && isList(expected);
const mayBeExcused = ({ file, code, signal, timedOut, surprises = [], failures = [] }, rules) =>
  code === 1 && !signal && !timedOut && !surprises.length && failures.length > 0
  && failures.every((failure) => rules[file]?.includes(failure.name) && comparesLists(failure));
const inOrder = (failures) => JSON.stringify([...failures].sort((a, b) => a.name.localeCompare(b.name)));

export function touches(changed, { file, failures }) {
  const findings = failures.flatMap(({ actual, expected }) => [...actual, ...expected]);
  const names = (path) => new RegExp(`(?<![\\w.-])${posix.basename(path).replace(/[\\^$.*+?()[\]{}|]/g, "\\$&")}(?![\\w/-]|\\.\\w)`);
  return changed.some((path) => path === file || CHANGES_PACKAGES.test(path) || findings.some((finding) => names(path).test(finding)));
}

export async function withoutMainsFailures(failed, { cwd = process.cwd(), event, run, rules = RULES, log = console.log }) {
  const { merge, base } = changeBase({ cwd, event });
  const git = gitIn(cwd);
  const changed = merge ? git("diff", "--no-renames", "--name-only", "-z", base, "HEAD")?.split("\0").filter(Boolean) : null;
  const candidates = changed ? failed.filter((outcome) => mayBeExcused(outcome, rules) && !touches(changed, outcome)) : [];
  if (!candidates.length) return failed;
  const folder = mkdtempSync(join(realpathSync(tmpdir()), "main-already-fails-"));
  const main = join(folder, "main");
  const excused = new Set();
  try {
    if (git("worktree", "add", "--quiet", "--detach", main, base) === null) return failed;
    if (existsSync(join(cwd, "node_modules"))) symlinkSync(realpathSync(join(cwd, "node_modules")), join(main, "node_modules"));
    for (const outcome of candidates) {
      const onMain = await run(outcome.file, { cwd: main, names: outcome.failures.map(({ name }) => name) });
      if (!mayBeExcused(onMain, rules) || inOrder(onMain.failures) !== inOrder(outcome.failures)) continue;
      excused.add(outcome);
      for (const { name } of outcome.failures) log(`::notice file=${outcome.file}::main already fails "${name}" with the same findings, so this change passes it. main needs the fix`);
    }
  } finally {
    git("worktree", "remove", "--force", main);
    rmSync(folder, { recursive: true, force: true });
  }
  return failed.filter((outcome) => !excused.has(outcome));
}
