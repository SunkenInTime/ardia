import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { browserWindows, launchBreakdown, linuxWindowCount, removeProfiles, seedArdia, stopInstance, withInstance } from "./instance.mjs";
import { closeSample } from "./invariants.mjs";
import { identityLine } from "./identity.mjs";

test("launch timings come from the isolated run and missing marks remain unknown", (t) => {
  const home = mkdtempSync(join(tmpdir(), "vitals-launch-"));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const url = "http://page0.localhost:1001/story/0";
  seedArdia(home, url);
  const session = JSON.parse(readFileSync(join(home, "data/session.json")));
  assert.equal(session.launchTab.url, url);
  assert.equal(session.windows[0].activeTabIds.default, session.launchTab.id);
  assert.equal(launchBreakdown(home), null);
  const dir = join(home, "data/Telemetry/local");
  mkdirSync(dir, { recursive: true });
  const properties = { premain_ms: 35, chromium_ms: 42, engine_ms: 140, content_ms: 295 };
  writeFileSync(join(dir, "today.jsonl"), JSON.stringify({ event: "perf_launch", properties }));
  assert.deepEqual(launchBreakdown(home), { preMainMs: 35, engineMs: 98, gpuiToContentMs: 155 });
});

test("binary identity includes allocated bytes by directory, code identity and display rate", () => {
  const line = identityLine("ardia", { cdhash: "abc", stripState: "stripped", engineMatch: "exact", chromiumVersion: "159", displayHz: 120, bundleBytes: { MacOS: 12, Frameworks: 34, Resources: 56 } });
  assert.match(line, /abc.*stripped.*exact.*159.*120 Hz.*MacOS 12.*Frameworks 34.*Resources 56/);
});

test("profile cleanup waits for confirmed exit, escalating only while the browser survives", async () => {
  for (const exitAfter of ["Browser.close", "SIGTERM", "SIGKILL", null]) {
    const scratch = mkdtempSync(join(tmpdir(), "vitals-exit-"));
    const home = join(scratch, "restore");
    mkdirSync(home);
    const instance = { name: "chrome", activeHome: home };
    const events = [];
    const stop = stopInstance(instance, {
      pid: 37,
      root: {
        async send(command) {
          events.push(command);
          if (exitAfter !== command) throw new Error("disconnected");
        },
        close() {},
      },
      signal: (sig) => events.push(sig),
      waitForExit: async (pid) => {
        assert.equal(pid, 37);
        assert.ok(existsSync(home));
        return events.at(-1) === exitAfter;
      },
    });
    try {
      if (exitAfter) await stop;
      else {
        await assert.rejects(stop, /37.*retained/);
        await assert.rejects(withInstance(instance, () => assert.fail("reused instance")), /retained/);
      }
      const order = ["Browser.close", "SIGTERM", "SIGKILL"];
      assert.deepEqual(events, exitAfter ? order.slice(0, order.indexOf(exitAfter) + 1) : order);
      removeProfiles(home, [instance]);
      assert.equal(existsSync(home), !exitAfter);
      removeProfiles(scratch, [{ name: "ardia" }, instance]);
      assert.equal(existsSync(home), !exitAfter);
      assert.equal(existsSync(scratch), !exitAfter);
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  }
});

const ROOT = "1";
const page = (outer, holder) => ({ inside: [holder, outer, ROOT], unmanaged: true });
const browser = (...frames) => ({ inside: [...frames, ROOT], unmanaged: false });
const oneWindow = { 14680065: browser(), 4194308: page("14680065", "14680068") };

test("a page inside a browser window isn't a window of its own, whatever the window manager puts around it (#18511)", () => {
  const count = (tree, matched = Object.keys(tree)) => browserWindows(matched, tree).length;
  assert.equal(count(oneWindow), 1);
  for (const frames of [["50"], ["51", "50"]]) assert.equal(count({ 14680065: browser(...frames), 4194308: page("14680065", "14680068") }), 1);
  for (const holders of [[], ["14680068"], ["14680069", "14680068"]]) {
    assert.equal(count({ 14680065: browser(), 4194308: browser(...holders, "14680065") }), 1, `a page without override-redirect, ${holders.length} windows between`);
  }
  assert.equal(count({ ...oneWindow, 14680080: browser(), 4194400: page("14680080", "14680083") }), 2, "a second window with its page");
  assert.equal(count({ ...oneWindow, 14680080: browser("50") }), 2, "a second window without a page");
  assert.equal(count({ ...oneWindow, 14680090: { inside: [ROOT], unmanaged: true } }), 1, "a menu");
  assert.equal(count(oneWindow, ["14680065", "4194308", "14680080"]), 1, "a window that closed in between");
  assert.equal(browserWindows([...Object.keys(oneWindow), "14680080"], { ...oneWindow, 14680080: null }), null, "a window that is there but can't be placed");
});

test("a window left behind still fails the close check, and a count that can't be made is never a pass", async () => {
  const counted = async ({ found = Object.keys(oneWindow), tree = oneWindow, display = ":9", python = {}, xdotool = {}, targets = [{ id: "a" }] } = {}) => {
    const asked = [];
    const run = (command, args) => {
      asked.push(command);
      if (command === "xdotool") return { stdout: `${found.join("\n")}\n`, ...xdotool };
      assert.deepEqual(args.slice(-found.length), found);
      return { status: 0, stdout: JSON.stringify(tree), stderr: "", ...python };
    };
    return { count: await linuxWindowCount(7, targets, async (id) => (id === "b" ? 2 : 1), { display, run }), asked };
  };
  const close = ({ count }) => closeSample({}, { pageCount: 1, windowCount: count, seedSelected: true }).valid;
  assert.equal(close(await counted()), true);
  const second = await counted({ found: [...Object.keys(oneWindow), "14680080"], tree: { ...oneWindow, 14680080: browser() } });
  assert.deepEqual([second.count, close(second)], [2, false]);

  const missing = Object.assign(new Error("spawn ENOENT"), { code: "ENOENT" });
  const unplaced = JSON.stringify({ ...oneWindow, 4194308: null });
  for (const python of [{ error: missing }, { status: 1, stdout: "", stderr: "libX11 is not installed" }, { stdout: unplaced }]) {
    const unknown = await counted({ python });
    assert.deepEqual([unknown.count, close(unknown)], [null, false]);
  }

  assert.deepEqual(await counted({ xdotool: { error: missing } }), { count: 1, asked: ["xdotool"] }, "no xdotool");
  assert.deepEqual(await counted({ found: [] }), { count: 1, asked: ["xdotool"] }, "Wayland windows beside an X display");
  assert.deepEqual(await counted({ display: "", targets: [{ id: "a" }, { id: "b" }] }), { count: 2, asked: [] }, "Wayland only");
});

function withoutXServer() {
  if (process.platform !== "linux") return "needs Linux and its X server";
  const missing = ["Xvfb", "xvfb-run", "xauth", "python3"].filter((name) => spawnSync("sh", ["-c", `command -v ${name}`]).status !== 0);
  if (!missing.includes("python3") && spawnSync("python3", ["-I", "-c", "import ctypes, ctypes.util; ctypes.CDLL(ctypes.util.find_library('X11') or 'libX11 is missing')"]).status !== 0) missing.push("libX11");
  return missing.length > 0 && `needs ${missing.join(", ")}`;
}

test("the probe reads parents and override-redirect from a real X server", { skip: withoutXServer() }, () => {
  const probe = fileURLToPath(new URL("./probes/x11-windows.py", import.meta.url));
  const made = spawnSync("xvfb-run", ["-a", "python3", "-I", "-c", `
import ctypes, ctypes.util, json, subprocess, sys
x = ctypes.CDLL(ctypes.util.find_library('X11'))
W, D = ctypes.c_ulong, ctypes.c_void_p
x.XOpenDisplay.restype, x.XOpenDisplay.argtypes = D, [ctypes.c_char_p]
x.XDefaultRootWindow.restype, x.XDefaultRootWindow.argtypes = W, [D]
x.XCreateSimpleWindow.restype, x.XCreateSimpleWindow.argtypes = W, [D, W, *[ctypes.c_int] * 2, *[ctypes.c_uint] * 3, W, W]
x.XChangeWindowAttributes.argtypes = [D, W, W, ctypes.c_char_p]
x.XSync.argtypes = [D, ctypes.c_int]
x.XDestroyWindow.argtypes = [D, W]
d = x.XOpenDisplay(None)
root = x.XDefaultRootWindow(d)
make = lambda outer: x.XCreateSimpleWindow(d, outer, 0, 0, 400, 300, 0, 0, 0)
top = make(root); holder = make(top); page = make(holder); plain = make(holder); gone = make(root)
attributes = (ctypes.c_ubyte * 112)()
ctypes.c_int.from_buffer(attributes, 88).value = 1
x.XChangeWindowAttributes(d, page, 1 << 9, bytes(attributes))
x.XDestroyWindow(d, gone)
x.XSync(d, 0)
said = subprocess.run([sys.executable, '-I', '-B', sys.argv[1], *map(str, (top, page, plain, gone))], capture_output=True, text=True)
print(json.dumps([list(map(str, (root, top, holder, page, plain))), json.loads(said.stdout or 'null'), said.stderr]))
`, probe], { encoding: "utf8", timeout: 60_000 });
  assert.equal(made.status, 0, made.stderr);
  const [[root, top, holder, inner, plain], tree, errors] = JSON.parse(made.stdout);
  const inside = [holder, top, root];
  assert.deepEqual(tree, { [top]: { inside: [root], unmanaged: false }, [inner]: { inside, unmanaged: true }, [plain]: { inside, unmanaged: false } }, errors);
  assert.deepEqual(browserWindows([top, inner, plain], tree), [top]);
});

test("the probe looks twice at a window it can't place, and says so when it still can't", { skip: withoutXServer() }, () => {
  const probe = fileURLToPath(new URL("./probes/x11-windows.py", import.meta.url));
  const asked = (fails) => {
    const ran = spawnSync("xvfb-run", ["-a", "python3", "-I", "-B", "-c", `
import ctypes, ctypes.util, runpy, sys
real = ctypes.CDLL
x = real(ctypes.util.find_library('X11'))
class Tree:
    calls = 0
    def __call__(self, *asked):
        self.calls += 1
        real_tree = x.XQueryTree
        real_tree.argtypes = self.argtypes
        return 0 if self.calls <= ${fails} else real_tree(*asked)
class Server:
    XQueryTree = Tree()
    __getattr__ = lambda self, name: getattr(x, name)
ctypes.CDLL = lambda path: Server()
W, D = ctypes.c_ulong, ctypes.c_void_p
x.XOpenDisplay.restype, x.XOpenDisplay.argtypes = D, [ctypes.c_char_p]
x.XDefaultRootWindow.restype, x.XDefaultRootWindow.argtypes = W, [D]
x.XCreateSimpleWindow.restype, x.XCreateSimpleWindow.argtypes = W, [D, W, *[ctypes.c_int] * 2, *[ctypes.c_uint] * 3, W, W]
x.XSync.argtypes = [D, ctypes.c_int]
d = x.XOpenDisplay(None)
window = x.XCreateSimpleWindow(d, x.XDefaultRootWindow(d), 0, 0, 400, 300, 0, 0, 0)
x.XSync(d, 0)
sys.argv = ['probe', str(window)]
runpy.run_path(${JSON.stringify(probe)}, run_name='__main__')
`], { encoding: "utf8", timeout: 60_000 });
    assert.equal(ran.status, 0, ran.stderr);
    return Object.values(JSON.parse(ran.stdout));
  };
  assert.equal(asked(1)[0]?.unmanaged, false, "the second look places it");
  assert.deepEqual(asked(2), [null]);
});
