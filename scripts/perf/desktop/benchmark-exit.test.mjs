import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { testFolder } from "../../lib/test-folder.mjs";

function run(script, args, code, setup = "") {
  const preload = 'process.once("beforeExit", () => console.error("drained"));\n' + setup;
  const file = fileURLToPath(new URL(`./${script}.mjs`, import.meta.url));
  const child = spawnSync(process.execPath, ["--import", "data:text/javascript," + encodeURIComponent(preload), file, ...args],
    { encoding: "utf8", timeout: 15_000, killSignal: "SIGKILL" });
  assert.ifError(child.error);
  assert.equal(child.status, code, child.stderr);
  assert.match(child.stderr, /drained\n$/, `${script} did not reach beforeExit: ${child.stderr}`);
  return { stdout: child.stdout, stderr: child.stderr.slice(0, -"drained\n".length) };
}

for (const script of ["native-bench", "speedometer", "pgo-train"]) {
  test(`${script} drains help and usage output with the original status`, () => {
    const help = run(script, ["--help"], 0);
    assert.equal(help.stderr, "");
    assert.ok(help.stdout.includes(`${script}.mjs`));
    const usage = run(script, [], 64);
    if (script === "native-bench") {
      assert.equal(usage.stderr, "usage: native-bench.mjs --app <Ardia.app> [--control <app>] [--out dir] [--only phases] … (--help)\n");
    } else assert.deepEqual(usage, help);
  });
}

test("failed run commands log the original error and drain", () => {
  assert.match(run("speedometer", ["run"], 1).stderr, /^\[speedometer [\d:]+\] --out is required\n$/);
  assert.match(run("pgo-train", ["run"], 1).stderr, /^\[pgo-train [\d:]+\] --profraw-dir is required\n$/);
});

test("reports print and stop before any benchmark setup", () => {
  const root = testFolder("bench-report-");
  const report = join(root, "results.json");
  writeFileSync(report, JSON.stringify({ launch: [], session: [] }));
  assert.match(run("native-bench", ["--report", report], 0).stdout, /^\| Metric \|/);
  writeFileSync(join(root, "runs.jsonl"), "");
  assert.ok(run("speedometer", ["report", "--out", root], 0).stdout.trim());
});

test("a usage error after listen closes even the native bench's unfinished loading fixture", () => {
  const root = testFolder("bench-server-");
  const app = join(root, "Fake.app");
  mkdirSync(join(app, "Contents"), { recursive: true });
  writeFileSync(join(app, "Contents/Info.plist"), "");
  const setup = `
    import { Server, get } from "node:http";
    const listen = Server.prototype.listen;
    Server.prototype.listen = function (port, host, ready) {
      return listen.call(this, port, host, () => {
        get({ host, port: this.address().port, path: "/hang" }, res => {
          res.once("data", ready);
        });
      });
    };`;
  const args = ["--app", app, "--out", root, "--label", "test", "--seed", "big", "--only", "prepare", "--page-port", "0", "--bundle", "unused"];
  assert.equal(run("native-bench", args, 64, setup).stderr, "test is the GPUI app, which runs no bench bundle: drop its --bundle or --control-bundle\n");
});

for (const [signal, code, message] of [["SIGINT", 130, "interrupted"], ["SIGTERM", 143, "terminated"]]) {
  test(`native-bench drains on ${signal} during server startup`, () => {
    const setup = `
      import { Server } from "node:http";
      const listen = Server.prototype.listen;
      Server.prototype.listen = function (port, host, ready) {
        return listen.call(this, port, host, () => {
          process.emit("${signal}");
          ready();
        });
      };`;
    const root = testFolder("bench-signal-");
    const args = ["--app", join(root, "Missing.app"), "--label", "test", "--out", root, "--page-port", "0"];
    assert.ok(run("native-bench", args, code, setup).stderr.endsWith(`${message}: quitting the instance\n`));
  });
}

function interruptLaunch(interrupt, owner) {
  const root = testFolder("bench-discovery-");
  const app = join(root, "Fake.app");
  mkdirSync(join(app, "Contents/MacOS"), { recursive: true });
  mkdirSync(join(app, "Contents/Resources"));
  writeFileSync(join(app, "Contents/MacOS/Fake"), "");
  if (interrupt === "discovery") writeFileSync(join(app, "Contents/Resources/main.jsbundle"), "");
  writeFileSync(join(app, "Contents/Info.plist"), "");
  const setup = `
    import commands from "node:child_process";
    import { realpathSync } from "node:fs";
    import { syncBuiltinESMExports } from "node:module";
    import timers from "node:timers/promises";
    const app = realpathSync(${JSON.stringify(app)});
    process.chdir(${JSON.stringify(root)});
    const interrupt = "${interrupt}";
    let now = 0, probes = 0, running = false;
    Date.now = () => now;
    timers.setTimeout = async (ms, value, options) => {
      options?.signal?.throwIfAborted();
      now += ms;
    };
    process.kill = (pid, signal) => {
      if (signal !== 0) console.log("kill", pid, signal);
      return true;
    };
    commands.execFileSync = command => {
      if (command === "defaults" || command === "plutil") return "Fake";
      if (command === "open") running = true;
      else if (!["clang", "swiftc", "codesign"].includes(command)) throw new Error(command);
    };
    commands.spawnSync = (command, args) => {
      if (command === "codesign") return { stderr: "CDHash=abc", stdout: "<key>com.apple.security.cs.allow-dyld-environment-variables</key>" };
      if (command === "pgrep") {
        if (!running) return { status: 1 };
        if (interrupt === "discovery" && !probes++) {
          queueMicrotask(() => process.emit("SIGTERM"));
          return { status: 1 };
        }
        return { status: 0, stdout: "123" };
      }
      if (command === "lsof") {
        if (process.exitCode === 143) console.log("exit scheduled before cleanup");
        return { stdout: interrupt === "discovery" && now < 6000 ? "" : "${owner ?? ""}" };
      }
      if (command === "ps") return { stdout: running ? "123 1 Wed Dec 30 09:00:00 2026 " + app + "/Contents/MacOS/Fake" : "" };
      if (command.endsWith("acperf")) {
        if (args[0] !== "waitwindow") console.log(...args);
        if (args[0] === "quit") running = false;
        return { status: 0, stdout: "" };
      }
      throw new Error(command);
    };
    syncBuiltinESMExports();
    const { GpuiControl } = await import(${JSON.stringify(new URL("./driver.mjs", import.meta.url).href)});
    GpuiControl.open = async () => {
      if (interrupt === "control") process.emit("SIGTERM");
      return { close() { console.log("control closed"); } };
    };
    globalThis.fetch = async () => Response.json([{ type: "page", id: "seed", url: "/static?id=seed" }]);
    globalThis.WebSocket = class {
      constructor() {
        queueMicrotask(() => {
          process.emit("SIGTERM");
          this.onopen();
        });
      }
      send() { console.log("sent after shutdown"); this.onclose(); }
      close() { console.log("DevTools closed"); this.onclose(); }
    };`;
  const args = ["--app", app, "--out", ".", "--label", "test", "--prepared", "--only", "prepare", "--template-max-age", "0", "--page-port", "0"];
  const result = run("native-bench", args, 143, setup);
  assert.match(result.stderr, /terminated: quitting the instance/);
  return result.stdout;
}

for (const owner of [123, 456, null]) {
  test(`native-bench interrupted during PID discovery quits only its own browser (late listener: ${owner})`, () => {
    assert.equal(interruptLaunch("discovery", owner), owner === 123 ? "quit 123\n" : "");
  });
}

test("native-bench closes a control connection that finishes opening during shutdown", () => {
  assert.equal(interruptLaunch("control", 456), "control closed\n");
});

test("native-bench closes a DevTools connection that finishes opening during shutdown", () => {
  assert.deepEqual(interruptLaunch("DevTools", 123).trim().split("\n").sort(), ["DevTools closed", "control closed", "quit 123"]);
});

test("PGO forwards a stop to its Speedometer child and keeps 130 when it fails", () => {
  const root = testFolder("pgo-signal-");
  const app = join(root, "Fake.app");
  const framework = join(app, "Contents/Frameworks/Test.framework/Versions/Current");
  mkdirSync(framework, { recursive: true });
  writeFileSync(join(framework, "Test"), "");
  writeFileSync(join(app, "Contents/Info.plist"), "");
  writeFileSync(join(root, "index.html"), "");
  const setup = `
    import commands from "node:child_process";
    import { EventEmitter } from "node:events";
    import { syncBuiltinESMExports } from "node:module";
    commands.spawnSync = () => ({ status: 0, stdout: "sectname __llvm_prf_cnts" });
    commands.spawn = () => {
      const child = Object.assign(new EventEmitter(), { exitCode: null, signalCode: null });
      child.kill = signal => {
        console.log("forwarded", signal);
        child.emit("exit", 1);
        setImmediate(() => child.emit("close", 1));
      };
      queueMicrotask(() => process.emit("SIGTERM"));
      return child;
    };
    syncBuiltinESMExports();`;
  const args = ["run", "--app", app, "--llvm-profdata", process.execPath, "--workloads", "speedometer", "--speedometer", root,
    "--profraw-dir", join(root, "raw"), "--out", join(root, "out.profdata")];
  const result = run("pgo-train", args, 130, setup);
  assert.match(result.stdout, /forwarded SIGTERM\n$/);
  assert.match(result.stderr, /SIGTERM: stopping\n$/);
});

test("preparing a seeded native copy prints its path and drains the server without launching", () => {
  const root = testFolder("bench-prepare-");
  const app = join(root, "Fake.app");
  mkdirSync(join(app, "Contents/Resources"), { recursive: true });
  writeFileSync(join(app, "Contents/Resources/main.jsbundle"), "");
  const setup = `
    import commands from "node:child_process";
    import { syncBuiltinESMExports } from "node:module";
    commands.spawnSync = () => ({ stdout: "<key>com.apple.security.cs.allow-dyld-environment-variables</key>" });
    commands.execFileSync = command => {
      if (command === "defaults" || command === "plutil") return "1.0";
      throw new Error(command);
    };
    syncBuiltinESMExports();`;
  const args = ["--app", app, "--out", root, "--label", "test", "--prepared", "--seed", "big", "--only", "prepare", "--page-port", "0"];
  assert.equal(run("native-bench", args, 0, setup).stdout, `prepared ${app} (rerun with --app ${app} --prepared)\n`);
});

test("Speedometer never launches after a stop during the port check and drains its load interval", () => {
  const root = testFolder("speedometer-stop-");
  const app = join(root, "Fake.app");
  mkdirSync(join(app, "Contents/MacOS"), { recursive: true });
  writeFileSync(join(app, "Contents/Info.plist"), "<plist><dict><key>CFBundleExecutable</key><string>Fake</string></dict></plist>");
  writeFileSync(join(app, "Contents/MacOS/Fake"), "");
  writeFileSync(join(root, "index.html"), "");
  const setup = `
    import commands from "node:child_process";
    import { syncBuiltinESMExports } from "node:module";
    import { Server } from "node:http";
    const listen = Server.prototype.listen;
    Server.prototype.listen = function (port, ...args) { return listen.call(this, 0, ...args); };
    commands.spawnSync = () => ({ status: 1 });
    commands.execFileSync = command => {
      console.log(command);
      throw new Error(command);
    };
    syncBuiltinESMExports();
    globalThis.fetch = async () => {
      process.emit("SIGTERM");
      return new Response(null, { status: 404 });
    };`;
  const args = ["run", "--suite", root, "--out", join(root, "out"), "--app", `test=${app}`];
  const result = run("speedometer", args, 130, setup);
  assert.equal(result.stdout, "");
  assert.match(result.stderr, /SIGTERM: quitting\n$/);
});
