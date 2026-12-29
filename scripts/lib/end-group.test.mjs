import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync, lstatSync, readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { endGroup } from "./end-group.mjs";
import { groupAlive, isAlive } from "./pid.mjs";

const repo = fileURLToPath(new URL("../..", import.meta.url));
const skip = process.platform === "win32" && "no process groups on Windows";

async function leaderWithChild(t, leaderExits) {
  const leader = spawn("bash", ["-c", `sleep 60 & echo $!; ${leaderExits ? "exit 0" : "wait"}`], { detached: true, stdio: ["ignore", "pipe", "ignore"] });
  t.after(() => endGroup(leader));
  const [printed] = await once(leader.stdout, "data");
  return { leader, child: Number(String(printed)) };
}

for (const leaderExits of [false, true]) {
  test(`it ends the child of a ${leaderExits ? "leader that has already exited" : "running leader"}, and returns once both are gone`, { skip }, async (t) => {
    const { leader, child } = await leaderWithChild(t, leaderExits);
    if (leaderExits && leader.exitCode === null) await once(leader, "exit");
    assert.ok(isAlive(child));
    await endGroup(leader);
    assert.equal(groupAlive(leader.pid), false);
    assert.deepEqual([leader.exitCode, leader.signalCode], leaderExits ? [0, null] : [null, "SIGKILL"]);
  });
}

test("a child that shares the test's own group is ended alone", { skip }, async () => {
  const child = spawn("sleep", ["60"], { stdio: "ignore" });
  await once(child, "spawn");
  await endGroup(child);
  assert.equal(child.signalCode, "SIGKILL");
});

test("a program that never started has nothing to end", { skip }, async () => {
  const child = spawn("/nowhere/no-such-program", [], { stdio: "ignore" });
  await once(child, "error");
  await endGroup(child);
});

test("script tests and their fixtures never delete a folder with retries", () => {
  const files = execFileSync("git", ["-C", repo, "ls-files", "-z", "scripts/*.test.mjs", "scripts/*-fixtures.mjs"], { encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter((file) => file && existsSync(join(repo, file)));
  const retries = new RegExp(["max", "Retries: "].join(""));
  assert.deepEqual(files.filter((file) => retries.test(readFileSync(join(repo, file), "utf8"))), []);
});

const indentOf = (line) => line.length - line.trimStart().length;

function blockAfter(lines, at) {
  let end = at + 1;
  while (end < lines.length && (lines[end].trim() === "" || indentOf(lines[end]) > indentOf(lines[at]))) end++;
  return { body: lines.slice(at + 1, end).join("\n"), end };
}

function pythonExpectsOnlyEsrch(source) {
  const lines = source.split("\n");
  return lines.some((line, at) => {
    const suppressed = /^\s*with\b.*\bsuppress\(\s*ProcessLookupError\s*,?\s*\).*:\s*$/.test(line);
    if (!suppressed && !/^\s*try:\s*$/.test(line)) return false;
    let { body, end } = blockAfter(lines, at);
    if (!/\bos\.killpg\(/.test(body)) return false;
    if (suppressed) return true;
    const caught = [];
    while (end < lines.length && indentOf(lines[end]) === indentOf(line) && /^\s*except\b/.test(lines[end])) {
      caught.push(lines[end]);
      ({ end } = blockAfter(lines, end));
    }
    return caught.some((handler) => /\bProcessLookupError\b/.test(handler)) && !caught.some((handler) => /\b(?:PermissionError|OSError|Exception|BaseException)\b|^\s*except\s*:/.test(handler));
  });
}

const nodeExpectsOnlyEsrch = (source) => /process\.kill\(-[^}]*\}\s*catch \(\w+\) \{(?![^}]*EPERM)[^}]*ESRCH/.test(source);

test("a script that signals a process group expects EPERM too, macOS's answer when only zombies are left", () => {
  const onLinuxOnly = (file) => file.startsWith("scripts/build/linux/") || file === "scripts/dev/agent/film-gnome";
  const files = execFileSync("git", ["-C", repo, "ls-files", "-z", "scripts"], { encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter((file) => file && file !== "scripts/lib/end-group.test.mjs" && !onLinuxOnly(file) && lstatSync(join(repo, file), { throwIfNoEntry: false })?.isFile());
  for (const after of ["", "return true;"]) {
    for (const [codes, only] of [['error.code !== "ESRCH"', true], ['error.code !== "ESRCH" && error.code !== "EPERM"', false]]) assert.equal(nodeExpectsOnlyEsrch(`try {\n  process.kill(-pid, "SIGKILL");\n  ${after}\n} catch (error) {\n  if (${codes}) throw error;\n}`), only, `${after} ${codes}`);
  }
  for (const after of ["", "\n        process.wait(10)\n\n        return True"]) {
    const handled = (...caught) => pythonExpectsOnlyEsrch(`def end():\n    try:\n        os.killpg(pid, 9)${after}\n${caught.map((errors) => `    except${errors}:\n        pass\n`).join("")}    return False`);
    for (const caught of [[" ProcessLookupError"], [" (ProcessLookupError)"], [" (ProcessLookupError,)"], [" ProcessLookupError as gone"], [" ProcessLookupError", " TimeoutError"]]) assert.ok(handled(...caught), caught.join());
    for (const caught of [[" (ProcessLookupError, PermissionError)"], [" ProcessLookupError", " PermissionError"], [" OSError"], [""], [" TimeoutError"]]) assert.ok(!handled(...caught), caught.join());
    for (const [errors, only] of [["ProcessLookupError", true], ["ProcessLookupError, PermissionError", false]]) assert.equal(pythonExpectsOnlyEsrch(`with contextlib.suppress(${errors}):\n        os.killpg(pid, 9)${after}`), only, errors);
  }
  const missing = files.filter((file) => /\.(?:mjs|js|py|sh)$|\/[^./]+$/.test(file)).filter((file) => {
    const text = readFileSync(join(repo, file), "utf8");
    return nodeExpectsOnlyEsrch(text) || pythonExpectsOnlyEsrch(text);
  });
  assert.deepEqual(missing, [], "use killGroup or endGroup from scripts/lib/end-group.mjs, or catch PermissionError as well");
});
