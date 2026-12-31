import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { realpathSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const here = dirname(realpathSync(fileURLToPath(import.meta.url)));
const repoRoot = realpathSync(resolve(here, "../../.."));

async function reportedRepo(scriptPath) {
  return await new Promise((resolvePromise, rejectPromise) => {
    const child = spawn(scriptPath, ["--during", "__ardia_cpu_cap_test__", "--share", "40", "--every", "60"], {
      cwd: repoRoot,
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    let matched = null;
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      rejectPromise(new Error(`timed out waiting for ${scriptPath}; stdout=${stdout} stderr=${stderr}`));
    }, 10_000);
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      stdout += chunk;
      if (matched !== null) return;
      const hit = stdout.match(/; repo ([^\n]+)\n/);
      if (hit) {
        matched = hit[1];
        child.kill("SIGTERM");
      }
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", (error) => {
      clearTimeout(timer);
      rejectPromise(error);
    });
    child.on("close", (code, signal) => {
      clearTimeout(timer);
      if (matched === null) {
        rejectPromise(new Error(`${scriptPath} exited (${code}/${signal}) without logging repo; stdout=${stdout} stderr=${stderr}`));
        return;
      }
      assert.equal(code, 0, `${scriptPath} stderr: ${stderr}`);
      resolvePromise(matched);
    });
  });
}

test("cpu-cap resolves the repository root from both direct and symlinked entrypoints", async () => {
  const direct = await reportedRepo(join(repoRoot, "scripts/dev/agent/cpu-cap"));
  const compat = await reportedRepo(join(repoRoot, "scripts/agent/cpu-cap"));
  assert.equal(direct, repoRoot);
  assert.equal(compat, repoRoot);
});

test("a signal that lands just before cpu-cap starts to wait ends it at once", () => {
  const script = `
import ctypes, os, runpy, select, signal, sys, time
from collections import deque
from functools import partial
from operator import methodcaller
kill = partial(ctypes.CDLL(None).kill, os.getpid(), int(signal.SIGTERM))
def signalled(wait):
    return lambda *args: deque(map(methodcaller("__call__"), [kill, partial(wait, *args)]), maxlen=0)
time.sleep, select.select = signalled(time.sleep), signalled(select.select)
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")
`;
  const args = ["-I", "-c", script, join(here, "cpu-cap"), "--during", "__ardia_cpu_cap_test__", "--share", "40", "--every", "60"];
  const { status, signal, stdout, stderr } = spawnSync("python3", args, { encoding: "utf8", timeout: 10_000, killSignal: "SIGKILL" });
  assert.equal(signal, null, `cpu-cap kept waiting: ${stdout}${stderr}`);
  assert.equal(status, 0, stderr);
  assert.match(stdout, /exit: resumed 0/);
});
