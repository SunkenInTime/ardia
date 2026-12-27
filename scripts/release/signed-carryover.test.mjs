import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { availableParallelism, hostname, userInfo } from "node:os";
import { basename, join } from "node:path";
import test, { describe } from "node:test";
import { fileURLToPath } from "node:url";
import { testFolder } from "../lib/test-folder.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
const skill = ".agents/skills/release/scripts";
const thisHost = hostname().split(".")[0];
const githubSigns = /^github_signs="([^"]+)"$/m.exec(readFileSync(join(root, skill, "signed-carryover.sh"), "utf8"))[1].split(" ");
const refusal = ({ env, host, user, signs }) => (env.GITHUB_ACTIONS === "true" && env.RUNNER_ENVIRONMENT === "github-hosted" && user === "runner" && signs) || (env.SIGNED_CARRY_TEST_HOST && env.SIGNED_CARRY_TEST_HOST === host)
  ? false
  : `it starts signed-carryover.sh, which changes keychains, with stand-ins: only on a GitHub-hosted runner or on the test machine SIGNED_CARRY_TEST_HOST names (this is ${host})`;
const allowed = { skip: refusal({ env: process.env, host: thisHost, user: userInfo().username, signs: githubSigns.some((sign) => existsSync(sign)) }) };
const standIns = ["security", "codesign", "ditto", "swiftc", "sqlite3", "open", "defaults"];
const harmless = ["bash", "env", "dirname", "basename", "git", "mktemp", "mkdir", "rm", "cp", "chmod", "sed", "head", "tail", "tr", "cat", "seq", "sleep", "grep", "awk", "date", "id", "openssl", "curl", "python3", "pgrep", "pkill"];
const outside = process.env.PATH.split(":").filter((folder) => folder.startsWith("/"));
const realPath = (tool) => outside.map((folder) => join(folder, tool)).find((file) => existsSync(file));
function program(dir, name, text) {
  rmSync(join(dir, "bin", name), { force: true });
  writeFileSync(join(dir, "bin", name), text, { mode: 0o755 });
}
const passOn = (dir, name, real) => program(dir, name, `#!/bin/sh\nexec "${real}" "$@"\n`);
function onlyStandIns(dir) {
  const real = standIns.filter((tool) => readFileSync(join(dir, "bin", tool), "utf8") !== STAND_IN);
  assert.deepEqual(real, [], `not started: ${real} isn't a stand-in`);
  const unknown = readdirSync(join(dir, "bin")).filter((tool) => ![...standIns, ...harmless, "timeout"].includes(tool));
  assert.deepEqual(unknown, [], `not started: nobody knows what ${unknown} does`);
}
const original = { default: "/Users/r/Library/Keychains/login.keychain-db", list: ["/Users/r/Library/Keychains/login.keychain-db", "/tmp/release signing/release.keychain-db"] };

const STAND_IN = `#!/usr/bin/env python3
import json, os, signal, subprocess, sys, time
name, args = os.path.basename(sys.argv[0]), sys.argv[1:]
here, case = os.environ["STAND_IN"], os.environ["CASE"]
path = os.path.join(here, "state.json")
state = json.load(open(path))
def save():
    partial = f"{path}.{os.getpid()}"
    with open(partial, "w") as file: json.dump(state, file)
    os.replace(partial, path)
if name == "security":
    state["calls"].append(args[0]); save()
    if args[0] in ("list-keychains", "default-keychain"):
        key = "list" if args[0] == "list-keychains" else "default"
        if "-s" in args:
            wanted = args[args.index("-s") + 1:]
            if state["narrowed"] and "carry.keychain-db" not in wanted[0] and not state["cleaning"]:
                state["cleaning"] = True; save()
                if case == "frozen":
                    signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(60)
                for held in {"waits": ["go-on"], "late": ["tried"]}.get(case, []):
                    while not os.path.exists(os.path.join(here, held)): time.sleep(0.02)
            if case == "stuck" and state["narrowed"] and "carry.keychain-db" not in wanted[0]: sys.exit(1)
            state[key] = wanted if key == "list" else wanted[0]
            state["narrowed"] = state["narrowed"] or "carry.keychain-db" in wanted[0]
            save()
        else:
            for one in state["list"] if key == "list" else [state["default"]]: print(f'    "{one}"')
    elif args[0] == "delete-keychain":
        state["atDelete"] = {"default": state["default"], "list": state["list"]}; save()
    elif args[0] == "find-generic-password":
        assert not {"-w", "-g"} & set(args), "asked for the item's content"
        sys.exit(0 if state["item"] else 44)
elif name == "codesign":
    if case == "halfway" and args[-1].endswith("/quit"): sys.exit(1)
elif name == "ditto":
    os.makedirs(os.path.dirname(args[1]), exist_ok=True); subprocess.run(["cp", "-R", *args], check=True)
elif name == "swiftc":
    out = args[args.index("-o") + 1]; open(out, "w").write('#!/bin/sh\\nkill -KILL "$1"\\n'); os.chmod(out, 0o755)
elif name == "sqlite3":
    print("763130" if state["item"] else "")
elif name == "open" and args[0] == "late":
    open(os.path.join(here, "standing-by"), "w").close()
    while not json.load(open(path))["cleaning"]: time.sleep(0.02)
    try: subprocess.Popen([args[1]], start_new_session=True); tried = "started"
    except PermissionError: tried = "refused"
    time.sleep(0.5); open(os.path.join(here, "tried"), "w").write(tried)
elif name == "open":
    app, url = args[args.index("-a") + 1], args[-1]
    feed = next(a for a in args if a.startswith(("ARDIA_UPDATE_FEED=", "ARDIA_INSTANCE="))).split("=")[-1]
    state["opened"].append([a for a in args if "=" in a and "FEED" in a.upper() or a.startswith("ARDIA_INSTANCE")])
    jar = os.path.join(here, "jar")
    if "/old/" in app:
        state["item"] = case != "noitem"; save()
        subprocess.run(["curl", "-s", "-c", jar, url], check=True, stdout=subprocess.DEVNULL)
        if case != "oldnofeed": subprocess.run(["curl", "-s", feed], check=True, stdout=subprocess.DEVNULL)
        for _ in range(2 if case == "twice" else 0):
            subprocess.Popen([app + "/Contents/MacOS/Ardia"], start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    else:
        save()
        if case in ("hangs", "waits"):
            subprocess.Popen([app + "/Contents/MacOS/Ardia"], start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if case == "late":
            subprocess.Popen([sys.argv[0], "late", app + "/Contents/MacOS/Ardia"], start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if case in ("hangs", "waits", "late"): sys.exit(0)
        cookie = {"nocookie": [], "othercookie": ["-b", "signed_carry=0123"]}.get(case, ["-b", jar])
        if case in ("restored", "restoredlost"):
            if case == "restoredlost": os.remove(jar)
            subprocess.run(["curl", "-s", "-b", jar, "-c", jar, url.replace("/check", "/set")], check=True, stdout=subprocess.DEVNULL)
        if case == "later": subprocess.run(["curl", "-s", url], check=True, stdout=subprocess.DEVNULL)
        subprocess.run(["curl", "-s", *cookie, url], check=True, stdout=subprocess.DEVNULL)
        if case != "nofeed": subprocess.run(["curl", "-s", feed], check=True, stdout=subprocess.DEVNULL)
        open(os.path.join(os.environ["HOME"], "Library/Application Support/com.ardia.browser.signedcarry/gpui-adopted.json"), "w").write("{}")
    base, page = url.rsplit("/", 1)
    subprocess.run(["curl", "-s", f"{base}/seen/{page}"], check=True, stdout=subprocess.DEVNULL)
`;

const pythonPath = allowed.skip ? "" : spawnSync("python3", ["-c", "import sys; print(sys.executable)"], { encoding: "utf8" }).stdout.trim();
function ciTimeout(dir) {
  rmSync(join(dir, "bin/timeout"), { force: true });
  const few = join(dir, "few");
  mkdirSync(few, { recursive: true });
  for (const [name, real] of [["python3", pythonPath], ["mkdir", realPath("mkdir")]]) writeFileSync(join(few, name), `#!/bin/sh\nexec "${real}" "$@"\n`, { mode: 0o755 });
  const built = spawnSync("/bin/bash", ["--norc", join(root, "scripts/ci/ensure-timeout.sh")], { encoding: "utf8", env: { PATH: few, RUNNER_TEMP: dir } });
  assert.equal(built.status, 0, built.stderr);
  assert.match(readFileSync(join(dir, "bin/timeout"), "utf8"), /^#!\/usr\/bin\/env python3/);
}
const made = [];
function withSigns(dir, signs) {
  const script = join(dir, "repo", skill, "signed-carryover.sh");
  writeFileSync(script, readFileSync(script, "utf8").replace(/^github_signs=".*"$/m, `github_signs="${signs.join(" ")}"`));
}
function setUp({ old = "gpui", item = false, hasTimeout = Boolean(realPath("timeout")) } = {}) {
  const dir = testFolder("signed-carry-");
  made.push(dir);
  const repo = join(dir, "repo");
  mkdirSync(join(repo, skill, "lib"), { recursive: true });
  spawnSync("git", ["init", "-q", repo]);
  for (const file of [`${skill}/lib/harness.sh`, `${skill}/quit.swift`, "scripts/lib/launchservices.sh", "scripts/release/keychains.sh"]) cpSync(join(root, file), join(repo, file), { recursive: true });
  const script = join(repo, skill, "signed-carryover.sh");
  const source = readFileSync(join(root, skill, "signed-carryover.sh"), "utf8");
  assert.ok(source.includes("for place in /Applications/Ardia.app "), "the check for an installed Ardia is gone");
  writeFileSync(script, source.replace("for place in /Applications/Ardia.app ", `for place in "${dir}/Applications/Ardia.app" `));
  mkdirSync(join(dir, "bin"));
  mkdirSync(join(dir, "home"));
  for (const tool of standIns) program(dir, tool, STAND_IN);
  for (const tool of harmless) {
    assert.ok(realPath(tool), `no ${tool} here`);
    passOn(dir, tool, realPath(tool));
  }
  passOn(dir, "python3", pythonPath);
  program(dir, "id", "#!/bin/sh\necho runner\n");
  withSigns(dir, [join(dir, "state.json")]);
  if (hasTimeout) passOn(dir, "timeout", realPath("timeout"));
  else ciTimeout(dir);
  writeFileSync(join(dir, "state.json"), JSON.stringify({ ...original, item, narrowed: false, cleaning: false, calls: [], opened: [] }));
  const app = (name, kind) => {
    mkdirSync(join(dir, name, "Ardia.app/Contents/MacOS"), { recursive: true });
    writeFileSync(join(dir, name, "Ardia.app/Contents/MacOS/Ardia"), `#!/bin/bash\nmkdir -p "$HOME/Library/Application Support/com.ardia.browser.signedcarry"\nmkdir -p "\${0%/MacOS/*}/Frameworks"\n(exec -a "\${0%/MacOS/*}/Frameworks/Ardia Helper" "${realPath("sleep")}" 120) &\nexec -a "$0" "${realPath("sleep")}" 120\n`, { mode: 0o755 });
    writeFileSync(join(dir, name, "Ardia.app/Contents/Info.plist"), `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.ardia.browser</string><key>CFBundleName</key><string>Ardia</string><key>CFBundleShortVersionString</key><string>${name === "after" ? "0.2.53-nightly.7" : kind === "gpui" ? "0.2.53-nightly.6" : "0.2.50"}</string>${kind === "gpui" ? "<key>ArdiaMacApp</key><string>gpui</string>" : ""}</dict></plist>`);
    return join(dir, name, "Ardia.app");
  };
  return { dir, script, args: [script, app("before", old), app("after", "gpui")], state: () => JSON.parse(readFileSync(join(dir, "state.json"), "utf8")) };
}

const ci = { GITHUB_ACTIONS: "true", RUNNER_ENVIRONMENT: "github-hosted", SMOKE_REAL_IDENTITY: "1", SMOKE_SIGNING_IDENTITY: "A".repeat(40) };
const concurrency = Math.min(6, Math.max(4, availableParallelism()));
const environment = (dir, name, env, base = process.env) => {
  const clean = { ...base };
  for (const key of ["GITHUB_ACTIONS", "RUNNER_ENVIRONMENT", "SMOKE_REAL_IDENTITY", "SMOKE_SIGNING_IDENTITY", "SMOKE_ADHOC_FALLBACK", "SIGNED_CARRY_RESTORE", "SIGNED_CARRY_TEST_HOST"]) delete clean[key];
  return { ...clean, PATH: join(dir, "bin"), HOME: join(dir, "home"), TMPDIR: dir, STAND_IN: dir, CASE: name, OPEN_UNTIL_SEEN_SECONDS: "3", OPEN_UNTIL_ALSO_ASKED_SECONDS: "2", EXPLAIN_LAUNCH_SYSTEM_LOG: "0", ARDIA_LSREGISTER: join(dir, "no-lsregister"), ...env };
};
function runBash(args, { env, timeout = 60_000 }) {
  return new Promise((resolve, reject) => {
    const child = spawn("bash", args, { env, detached: true, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    let timedOut = false;
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => { stdout += chunk; });
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    const timer = setTimeout(() => {
      timedOut = true;
      try { process.kill(-child.pid, "SIGKILL"); } catch {}
      child.stdout.destroy();
      child.stderr.destroy();
    }, timeout);
    child.on("error", (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.on("close", (status) => {
      clearTimeout(timer);
      resolve({ status: timedOut ? null : status, stdout, stderr });
    });
  });
}
async function carry(name, { env = ci, prepare = () => {}, timeout = 60_000, ...options } = {}) {
  const at = setUp(options);
  prepare(at.dir);
  onlyStandIns(at.dir);
  const run = await runBash(at.args, { timeout, env: environment(at.dir, name, env) });
  return { ...at, code: run.status, out: run.stdout, all: run.stdout + run.stderr };
}
const restored = ({ state }, message) => assert.deepEqual({ default: state().default, list: state().list }, original, message);

describe("signed-carryover", { concurrency }, () => {
test("between two GPUI builds, the cookie comes back and the output says what that proves", allowed, async () => {
  const run = await carry("good");
  assert.equal(run.code, 0, run.all);
  assert.equal(run.out.match(/^PASS/gm).length, 6, run.all);
  assert.match(run.out, /PASS {2}the new GPUI build, signed like it, decrypted the cookie with the same keychain item and sent it/);
  assert.match(run.out, /PASS {2}the new GPUI build asked the local feed for updates, not the real one/);
  assert.match(run.out, /INFO {2}this proves .* test bundle id and a test signature; it doesn't prove it for the item of someone who already uses Ardia/);
  assert.doesNotMatch(run.out, /React Native/);
  assert.ok(run.state().opened.every((env) => env.some((one) => one.startsWith("ARDIA_UPDATE_FEED="))), JSON.stringify(run.state().opened));
  restored(run);
});

test("from the React Native app everything stays as it was", allowed, async () => {
  const run = await carry("good", { old: "react-native" });
  assert.equal(run.code, 0, run.all);
  assert.deepEqual(run.out.match(/^PASS {2}[^(\n]*/gm).map((line) => line.trim()), [
    "PASS  the React Native app, signed, loaded the page that sets the cookie",
    "PASS  the React Native app asked the local feed for updates, not the real one",
    "PASS  it created the Ardia Safe Storage item in the default keychain",
    "PASS  the cookie is stored encrypted with the Safe Storage key",
    "PASS  the GPUI app, signed like it, decrypted the cookie with the same keychain item and sent it",
    "PASS  the GPUI app kept its backup of the React Native documents first",
    "PASS  the GPUI app asked the local feed for updates, not the real one",
  ]);
  assert.match(run.out, /\/check cookie=signed_carry=[0-9a-f]{16}\)/);
  assert.match(run.state().opened[0].join(), /^ARDIA_INSTANCE=updateFeed=http/);
  restored(run);
});

for (const [old, before, now] of [["gpui", "the previous GPUI build", "the new GPUI build"], ["react-native", "the React Native app", "the GPUI app"]]) {
  test(`from ${before}, a restored tab can't fetch a lost cookie again`, allowed, async () => {
    const run = await carry("restoredlost", { old });
    assert.equal(run.code, 1, run.all);
    assert.deepEqual(run.out.match(/^FAIL.*/gm), [`FAIL  ${now}, signed like it, decrypted the cookie with the same keychain item and sent it  (/check cookie=)`], run.all);
    assert.ok(run.out.includes(`INFO  ${now} asked for /set again and got no cookie there: /set cookie= (no cookie given: the old app has ended)\n`), run.all);
    assert.doesNotMatch(run.out, /this proves/);
    restored(run);
  });

  test(`from ${before}, a restored tab with its cookies intact passes`, allowed, async () => {
    const run = await carry("restored", { old });
    assert.equal(run.code, 0, run.all);
    const cookie = /decrypted the cookie.*\/check cookie=signed_carry=([0-9a-f]{16})\)/.exec(run.out)?.[1];
    assert.ok(run.out.includes(`INFO  ${now} asked for /set again and got no cookie there: /set cookie=signed_carry=${cookie} (no cookie given: the old app has ended)\n`), run.all);
    restored(run);
  });

  test(`from ${before}, the cookie is a new random one each time, and the output says when /set wasn't asked for again`, allowed, async () => {
    const runs = await Promise.all([carry("good", { old }), carry("good", { old })]);
    const [one, two] = runs.map((run) => {
      assert.equal(run.code, 0, run.all);
      assert.ok(run.out.includes(`INFO  ${now} didn't ask for /set again\n`), run.all);
      return /\/check cookie=signed_carry=([0-9a-f]{16})\)/.exec(run.out)?.[1];
    });
    assert.ok(one && two && one !== two, `${one} ${two}`);
  });

  test(`from ${before}, one request without the cookie is enough to fail`, allowed, async () => {
    const run = await carry("later", { old });
    assert.equal(run.code, 1, run.all);
    assert.match(run.out, /^FAIL {2}.*decrypted the cookie.*\(\/check cookie=\)$/m);
    restored(run);
  });

  test(`an old app that is still running stops the check, from ${before}`, allowed, async () => {
    const run = await carry("twice", { old });
    assert.equal(run.code, 1, run.all);
    assert.match(run.out, new RegExp(`^FAIL {2}${before} is still running, so it could answer for the new app: process \\d+$`, "m"));
    assert.equal(run.state().opened.length, 1, "the new app was started");
    cleanedUp(run);
  });
}

for (const [name, problem] of [["nocookie", /FAIL {2}the new GPUI build.*\(\/check cookie=\)/], ["othercookie", /FAIL {2}the new GPUI build.*signed_carry=0123/], ["noitem", /FAIL {2}it created the Ardia Safe Storage item/]]) {
  test(`it fails and puts the keychains back when the case is ${name}`, allowed, async () => {
    const run = await carry(name);
    assert.equal(run.code, 1, run.all);
    assert.match(run.out, problem);
    assert.doesNotMatch(run.out, /this proves/);
    restored(run);
  });
}

test("without the keychain item it claims only that the cookie came back", allowed, async () => {
  const runs = await Promise.all(["gpui", "react-native"].map((old) => carry("noitem", { old })));
  for (const run of runs) {
    assert.equal(run.code, 1, run.all);
    assert.match(run.out, /PASS {2}the (new GPUI build|GPUI app), signed like it, decrypted the cookie and sent it/);
    assert.doesNotMatch(run.out, /same keychain item/);
  }
});

test("a new build that never asks its feed fails in both directions, even though the old one asked", allowed, async () => {
  for (const old of ["gpui", "react-native"]) {
    const run = await carry("nofeed", { old });
    assert.equal(run.code, 1, run.all);
    assert.deepEqual(run.out.match(/^FAIL.*/gm), [`FAIL  the ${old === "gpui" ? "new GPUI build" : "GPUI app"} asked the local feed for updates, not the real one`], run.all);
    assert.doesNotMatch(run.out, /this proves/);
    restored(run);
  }
});

test("an old app that never asks its feed fails in both directions, even though the new one asked", allowed, async () => {
  for (const old of ["gpui", "react-native"]) {
    const run = await carry("oldnofeed", { old });
    assert.equal(run.code, 1, run.all);
    assert.deepEqual(run.out.match(/^FAIL.*/gm), [`FAIL  the ${old === "gpui" ? "previous GPUI build" : "React Native app"} asked the local feed for updates, not the real one`], run.all);
    assert.doesNotMatch(run.out, /this proves/);
    restored(run);
  }
});

test("a failure halfway still puts the keychains back", allowed, async () => {
  const run = await carry("halfway");
  assert.notEqual(run.code, 0, run.all);
  assert.match(run.out, /FAIL {2}the carry-over on the real keychain stopped at line \d+: codesign .*"\$work\/quit"/);
  assert.ok(run.state().calls.includes("create-keychain"), String(run.state().calls));
  restored(run);
});

test("a restore that fails is a failure and names the keychains to set back", allowed, async () => {
  const run = await carry("stuck");
  assert.equal(run.code, 1, run.all);
  assert.match(run.out, /PASS {2}the new GPUI build, signed like it, decrypted/);
  assert.match(run.out, /FAIL {2}the keychains weren't put back as they were/);
  assert.ok(run.out.includes(`security default-keychain -d user -s "${original.default}"`), run.all);
  assert.ok(run.out.includes(`security list-keychains -d user -s "${original.list[0]}" "${original.list[1]}"`), run.all);
});

async function interrupted(name, { group = false } = {}) {
  const at = setUp();
  onlyStandIns(at.dir);
  const child = spawn("bash", at.args, { env: { ...environment(at.dir, name, ci), OPEN_UNTIL_SEEN_SECONDS: "30" }, stdio: "ignore", detached: true });
  const ended = new Promise((done) => child.on("exit", (status, by) => done(status ?? by)));
  const send = (signal, to = group ? -child.pid : child.pid) => { try { process.kill(to, signal); } catch {} };
  const reached = async (test, what, meanwhile = () => {}) => {
    const patience = Date.now() + 60_000;
    while (!test(at.state())) {
      if (Date.now() > patience || child.exitCode !== null || child.signalCode !== null) {
        send("SIGKILL", -child.pid);
        assert.fail(what);
      }
      meanwhile();
      await new Promise((done) => setTimeout(done, 1));
    }
  };
  await reached((state) => state.opened.length === 2, "the new build never started");
  const launched = name === "late" ? () => existsSync(join(at.dir, "standing-by")) : () => running(at).filter((line) => line.includes("Ardia.app/Contents/")).length === 2;
  await reached(launched, "what the new build launches never ran");
  assert.notDeepEqual(at.state().list, original.list);
  return { ...at, ended, send, reached, goOn: () => writeFileSync(join(at.dir, "go-on"), "") };
}
function cleanedUp(at) {
  restored(at);
  assert.ok(at.state().calls.includes("delete-keychain"), String(at.state().calls));
  assert.ok(!existsSync(join(at.dir, "home/Library/Application Support/com.ardia.browser.signedcarry")), "the test data is still there");
  assert.deepEqual(readdirSync(at.dir).filter((name) => name.startsWith("ac-signed-carry")), []);
  assert.deepEqual(running(at), []);
}
const running = ({ dir }) => spawnSync("ps", ["-axww", "-o", "command="], { encoding: "utf8" }).stdout.split("\n").filter((line) => line.includes(`${basename(dir)}/ac-signed-carry`));
test.after(() => { for (const dir of made) spawnSync("pkill", ["-KILL", "-f", `${basename(dir)}/ac-signed-carry`]); });

for (const [signal, code] of [["SIGTERM", 143], ["SIGINT", 130], ["SIGHUP", 129]]) {
  test(`${signal} while it waits for the new build cleans everything up`, allowed, async () => {
    const at = await interrupted("hangs");
    at.send(signal);
    assert.equal(await at.ended, code);
    cleanedUp(at);
  });
  for (const group of [false, true]) {
    test(`a ${signal} to ${group ? "the whole process group" : "the script"} during the clean-up doesn't cut it off`, allowed, async () => {
      const at = await interrupted("waits", { group });
      at.send("SIGTERM");
      await at.reached((state) => state.cleaning, "the clean-up never got to the keychains");
      at.send(signal);
      at.goOn();
      assert.equal(await at.ended, 143);
      cleanedUp(at);
    });
  }
}

test("signals that keep coming straight after the first one don't cut the clean-up off", allowed, async () => {
  const at = await interrupted("waits");
  at.send("SIGTERM");
  await at.reached((state) => state.cleaning, "the clean-up never got to the keychains", () => at.send("SIGTERM"));
  at.goOn();
  assert.equal(await at.ended, 143);
  cleanedUp(at);
});

test("the test app is stopped and the settings are back before anything is deleted", allowed, async () => {
  const at = await interrupted("waits");
  at.send("SIGTERM");
  await at.reached((state) => state.cleaning, "the clean-up never got to the keychains");
  assert.deepEqual(running(at).filter((line) => line.includes("Ardia.app/Contents/")), [], "an app or its helper could still reach the restored keychain");
  assert.ok(existsSync(join(at.dir, "home/Library/Application Support/com.ardia.browser.signedcarry")));
  assert.ok(!at.state().calls.includes("delete-keychain"));
  at.goOn();
  assert.equal(await at.ended, 143);
  assert.deepEqual(at.state().atDelete, original);
  cleanedUp(at);
});

test("the settings are put back even when the work folder with their copy is gone, as after a cancelled gpui-smoke.sh", allowed, async () => {
  const at = await interrupted("hangs");
  for (const name of readdirSync(at.dir).filter((one) => one.startsWith("ac-signed-carry"))) rmSync(join(at.dir, name), { recursive: true });
  at.send("SIGTERM");
  assert.equal(await at.ended, 143);
  cleanedUp(at);
});

test("an app that only comes up during the clean-up can't start and leaves nothing", allowed, async () => {
  const at = await interrupted("late");
  at.send("SIGTERM");
  assert.equal(await at.ended, 143);
  assert.equal(readFileSync(join(at.dir, "tried"), "utf8"), "refused");
  cleanedUp(at);
});

const inCleanUp = (dir, instead) => program(dir, "pgrep", `#!/bin/sh\ncase "$2" in */ac-signed-carry*.??????/) ${instead} ;; esac\nexec "${realPath("pgrep")}" "$@"\n`);
function leftAlone(run) {
  assert.equal(run.code, 1, run.all);
  assert.ok(!run.state().calls.includes("delete-keychain"), "the test keychain was deleted");
  const [work] = readdirSync(run.dir).filter((name) => name.startsWith("ac-signed-carry"));
  assert.ok(work && existsSync(join(run.dir, work, "www/requests.log")), "the work folder was deleted");
  const data = join(run.dir, "home/Library/Application Support/com.ardia.browser.signedcarry");
  assert.ok(existsSync(data), "the test data was deleted");
  assert.match(run.state().default, /carry\.keychain-db$/, "the settings were put back while an app could still be running");
  assert.match(run.out, /^FAIL {2}the keychain settings, the test keychain and the test data were left as they are\. Once no test app is running:$/m);
  for (const step of [`security default-keychain -d user -s "${original.default}"`, `security list-keychains -d user -s "${original.list[0]}" "${original.list[1]}"`, `pkill -KILL -f "^`, `security delete-keychain "${run.state().default}"`, `rm -rf "${data}"`, "defaults delete com.ardia.browser.signedcarry"]) assert.ok(run.out.includes(step), `${step} is missing in ${run.out}`);
}

test("a test app that can't be killed is reported with its process number, and everything is left for it to end", allowed, async () => {
  const run = await carry("good", { prepare: (dir) => inCleanUp(dir, "echo 999999; exit 0") });
  assert.match(run.out, /FAIL {2}a test app is still running and could reach the keychains: process 999999$/m);
  leftAlone(run);
});

for (const [how, instead] of [["fails", "exit 3"], ["hangs", "exec sleep 60"]]) {
  test(`when the list of processes ${how} in the clean-up, nothing is put back or deleted, and it says what is left to do`, allowed, async () => {
    const run = await carry("good", { prepare: (dir) => inCleanUp(dir, instead) });
    assert.match(run.out, /PASS {2}the new GPUI build, signed like it, decrypted/);
    assert.match(run.out, /^FAIL {2}the list of running processes couldn't be read, so a test app could still be running and reach the keychains$/m);
    leftAlone(run);
  });
}

test("when the list of processes can't be read, the new app isn't started after the old one", allowed, async () => {
  const run = await carry("good", { prepare: (dir) => program(dir, "pgrep", "#!/bin/sh\nexit 3\n") });
  assert.match(run.out, /^FAIL {2}the list of running processes couldn't be read, so the previous GPUI build could still be running and answer for the new app$/m);
  assert.equal(run.state().opened.length, 1, "the new app was started");
  leftAlone(run);
});

test("without a work folder of its own it changes nothing", allowed, async () => {
  for (const answer of ["exit 1", "echo", "mkdir -p \"$TMPDIR/other\"; echo \"$TMPDIR/other\""]) {
    const run = await carry("good", { prepare: (dir) => program(dir, "mktemp", `#!/bin/sh\n${answer}\n`) });
    assert.notEqual(run.code, 0, run.all);
    assert.ok(run.state().calls.every((call) => call === "find-generic-password"), String(run.state().calls));
    assert.ok(existsSync(run.script));
    restored(run);
  }
});

test("a local server that ignores the request to stop is killed instead of waited for", allowed, async () => {
  const stubborn = (dir) => program(dir, "python3", `#!/bin/sh\ntrap '' TERM\nexec "${pythonPath}" "$@"\n`);
  const run = await carry("good", { prepare: stubborn, timeout: 40_000 });
  assert.equal(run.code, 0, run.all);
  cleanedUp(run);
});

for (const [which, prepare] of [["the timeout this machine has", () => {}], ["the timeout CI installs when there is none", ciTimeout]]) {
  test(`a security command that hangs in the clean-up is killed and reported, with ${which}`, allowed, async () => {
    const began = Date.now();
    const run = await carry("frozen", { prepare, env: { ...ci, SIGNED_CARRY_SECURITY_SECONDS: "2" } });
    assert.ok(Date.now() - began < 30_000, `${Date.now() - began} ms`);
    assert.equal(run.code, 1, run.all);
    assert.match(run.out, /PASS {2}the new GPUI build, signed like it, decrypted/);
    assert.match(run.out, /FAIL {2}the keychains weren't put back as they were/);
    assert.ok(run.out.includes(`security default-keychain -d user -s "${original.default}"`), run.all);
    assert.ok(run.out.includes(`security list-keychains -d user -s "${original.list[0]}" "${original.list[1]}"`), run.all);
    assert.ok(run.state().calls.includes("delete-keychain"));
    assert.deepEqual(running(run), []);
  });
}

test("on a Mac without timeout, the one CI installs can be set up twice", allowed, async () => {
  const run = await carry("good", { hasTimeout: false, prepare: ciTimeout });
  assert.equal(run.code, 0, run.all);
  assert.match(readFileSync(join(run.dir, "bin/timeout"), "utf8"), /^#!\/usr\/bin\/env python3/);
});

test("the tests refuse a machine nobody named, a wrong name and a claim to be CI, and say why", () => {
  const person = { host: "someones-mac", user: "someone", signs: false };
  const runner = { GITHUB_ACTIONS: "true", RUNNER_ENVIRONMENT: "github-hosted" };
  for (const env of [{}, { SIGNED_CARRY_TEST_HOST: "" }, { SIGNED_CARRY_TEST_HOST: "instabox-lubeman-1" }, runner, { ...runner, SIGNED_CARRY_TEST_HOST: "instabox-lubeman-1" }]) assert.match(refusal({ env, ...person }), /only on a GitHub-hosted runner or on the test machine.*this is someones-mac/);
  assert.match(refusal({ env: { ...runner, RUNNER_ENVIRONMENT: "self-hosted" }, host: "x", user: "runner", signs: true }), /only on/);
  assert.match(refusal({ env: runner, host: "x", user: "runner", signs: false }), /only on/, "a user who happens to be called runner");
  assert.match(refusal({ env: runner, host: "x", user: "someone", signs: true }), /only on/);
  assert.equal(refusal({ env: runner, host: "x", user: "runner", signs: true }), false);
  assert.equal(refusal({ env: { SIGNED_CARRY_TEST_HOST: "instabox-lubeman-1" }, host: "instabox-lubeman-1", user: "admin", signs: false }), false);
});

test("any one file of a GitHub runner is enough, but only for the user runner", allowed, async () => {
  assert.ok(githubSigns.filter((sign) => sign.startsWith("/Users/runner/") || sign.startsWith("/opt/hca/")).length > 1, "a nightly must not depend on one path");
  const runs = await Promise.all([0, 1, 2].map((present) => carry("good", { prepare: (dir) => {
    withSigns(dir, ["/no/a", "/no/b", "/no/c"].map((sign, n) => (n === present ? join(dir, "state.json") : sign)));
  } })));
  for (const run of runs) {
    assert.equal(run.code, 0, run.all);
    restored(run);
  }
});

test("the script refuses a machine that only claims to be CI, before it calls or makes anything", allowed, async () => {
  const elsewhere = (user) => (dir) => {
    program(dir, "id", `#!/bin/sh\necho ${user}\n`);
    if (user === "runner") withSigns(dir, ["/no/such-folder", "/no/such-file"]);
  };
  const noSigns = /none of the files of a GitHub runner is here: \/no\/such-folder \/no\/such-file\)/;
  for (const [named, user, missing] of [["", "someone", /the user is someone, not runner\)/], [thisHost, "someone", /the user is someone, not runner\)/], ["", "runner", noSigns], [thisHost, "runner", noSigns]]) {
    const run = await carry("good", { prepare: elsewhere(user), env: { ...ci, SIGNED_CARRY_TEST_HOST: named } });
    assert.equal(run.code, 1, run.all);
    assert.match(run.out, /^FAIL {2}the carry-over on the real keychain wasn't tested \(GITHUB_ACTIONS is set, but this isn't a GitHub runner: /);
    assert.match(run.out, missing);
    assert.deepEqual(run.state().calls, []);
    assert.deepEqual(readdirSync(join(run.dir, "home")), []);
    assert.deepEqual(readdirSync(run.dir).filter((name) => name.startsWith("ac-signed-carry")), []);
  }
});

function withRealTools(dir, tools) {
  const reached = join(dir, "reached");
  for (const tool of tools) program(dir, tool, `#!/bin/sh\necho "$0 $*" >> "${reached}"\n`);
  return reached;
}

test("a Mac named as the test Mac, with real tools on its search path, is refused before any of them is called", allowed, async () => {
  const at = setUp();
  const reached = withRealTools(at.dir, standIns);
  program(at.dir, "id", "#!/bin/sh\necho someone\n");
  program(at.dir, "hostname", `#!/bin/sh\necho ${thisHost}\n`);
  const run = await runBash(at.args, { timeout: 60_000, env: environment(at.dir, "good", { ...ci, SIGNED_CARRY_TEST_HOST: thisHost }) });
  assert.ok(!existsSync(reached), existsSync(reached) && readFileSync(reached, "utf8"));
  assert.equal(run.status, 1, run.stdout + run.stderr);
  assert.match(run.stdout, /wasn't tested \(GITHUB_ACTIONS is set, but this isn't a GitHub runner: the user is someone, not runner\)/);
  assert.deepEqual(readdirSync(join(at.dir, "home")), []);
});

for (const tool of standIns) {
  test(`one real ${tool} among the stand-ins keeps the tests from starting the script`, allowed, async () => {
    let reached = "";
    await assert.rejects(() => carry("good", { prepare: (dir) => { reached = withRealTools(dir, [tool]); } }), new RegExp(`not started: ${tool} isn't a stand-in`));
    assert.ok(reached && !existsSync(reached), "the real tool was called");
  });
}

for (const tool of standIns) {
  test(`without its stand-in for ${tool} the script fails and never reaches a real one`, allowed, async () => {
    const at = setUp();
    const reached = join(at.dir, "reached");
    mkdirSync(join(at.dir, "real"));
    writeFileSync(join(at.dir, "real", tool), `#!/bin/sh\necho "$0 $*" >> "${reached}"\n`, { mode: 0o755 });
    rmSync(join(at.dir, "bin", tool));
    const env = environment(at.dir, "good", ci, { ...process.env, PATH: `${join(at.dir, "real")}:${process.env.PATH}` });
    const run = await runBash(at.args, { timeout: 60_000, env });
    assert.equal(run.status, 1, run.stdout + run.stderr);
    assert.match(run.stdout, new RegExp(`wasn't tested \\(no ${tool} on the search path\\)`));
    assert.ok(!existsSync(reached), "the marker in the real tool's place was called");
    assert.deepEqual(at.state().calls, []);
    restored(at);
  });
}

const infoOf = (version) => readFileSync(join(root, "scripts/release/fixtures", `info-${version}.plist`));
const asBinary = (plist) => spawnSync(pythonPath, ["-c", "import plistlib, sys; sys.stdout.buffer.write(plistlib.dumps(plistlib.loads(sys.stdin.buffer.read()), fmt=plistlib.FMT_BINARY))"], { input: plist }).stdout;

test("the published apps' own Info.plist files, as text and as binary, pick the right direction", allowed, async () => {
  const cases = [];
  for (const [old, says] of [["0.2.50", "from the React Native app 0.2.50 to the GPUI app 0.2.53-nightly.7"], ["0.2.53-nightly.7", "from the previous GPUI build 0.2.53-nightly.7 to the new GPUI build 0.2.53-nightly.7"]]) for (const format of [(plist) => plist, asBinary]) {
    const prepare = (dir) => {
      writeFileSync(join(dir, "before/Ardia.app/Contents/Info.plist"), format(infoOf(old)));
      writeFileSync(join(dir, "after/Ardia.app/Contents/Info.plist"), format(infoOf("0.2.53-nightly.7")));
    };
    assert.equal(format(infoOf(old)).subarray(0, 6).toString() === "bplist", format === asBinary);
    cases.push({ old, says, promise: carry("good", { prepare }) });
  }
  for (const { old, says, promise } of cases) {
    const run = await promise;
    assert.equal(run.code, 0, run.all);
    assert.ok(run.out.includes(`INFO  ${says}\n`), run.all);
    assert.equal(/backup of the React Native documents/.test(run.out), old === "0.2.50");
    assert.match(run.state().opened[0].join(), old === "0.2.50" ? /^ARDIA_INSTANCE=updateFeed=/ : /^ARDIA_UPDATE_FEED=/);
  }
});

test("an app that doesn't say clearly which one it is fails instead of picking a direction", allowed, async () => {
  const text = infoOf("0.2.53-nightly.7").toString();
  const mark = /\s*<key>ArdiaMacApp<\/key>\s*<string>gpui<\/string>/;
  assert.match(text, mark);
  for (const [where, plist, reason] of [
    ["before", text.replace(mark, ""), /doesn't say which app it is/],
    ["before", text.replace("<string>gpui</string>", "<string>other</string>"), /doesn't say which app it is/],
    ["before", "not a plist", /doesn't say which app it is/],
    ["after", null, /doesn't say which app it is/],
    ["after", infoOf("0.2.50"), /the new app 0\.2\.50 is the React Native app/],
  ]) {
    const file = (dir) => join(dir, where, "Ardia.app/Contents/Info.plist");
    const run = await carry("good", { prepare: (dir) => (plist === null ? rmSync(file(dir)) : writeFileSync(file(dir), plist)) });
    assert.equal(run.code, 1, run.all);
    assert.match(run.out, reason);
    assert.ok(run.state().calls.every((call) => call === "find-generic-password"), String(run.state().calls));
    restored(run);
  }
});

test("neither the script nor what it loads calls a tool by its full path", () => {
  const known = [
    [`${skill}/lib/harness.sh`, "/usr/libexec/PlistBuddy", "in retag, which signed-carryover.sh doesn't call"],
    ["scripts/lib/launchservices.sh", "lsregister", "the default of ARDIA_LSREGISTER, which the tests set"],
  ];
  const loaded = [`${skill}/signed-carryover.sh`, `${skill}/lib/harness.sh`, "scripts/release/keychains.sh", "scripts/lib/launchservices.sh"];
  const found = loaded.flatMap((file) => readFileSync(join(root, file), "utf8").split("\n").filter((line) => !line.startsWith("#!") && !line.startsWith("github_signs=") && /\/(usr|bin|sbin|System|opt)\//.test(line)).map((line) => [file, line]));
  assert.deepEqual(found.map(([file, line]) => known.find(([where, what]) => where === file && line.includes(what)) ? file : `${file}: ${line}`), known.map(([file]) => file));
  assert.doesNotMatch(readFileSync(join(root, loaded[0]), "utf8"), /\b(retag|build_sparkle_tool)\b/);
  assert.deepEqual([...readFileSync(join(root, loaded[0]), "utf8").matchAll(/^\. "([^"]+)"$/gm)].map(([, file]) => file), ["$here/lib/harness.sh", "$harness_root/scripts/release/keychains.sh"]);
});

test("on a person's Mac it skips with its reason and never asks the keychain anything", allowed, async () => {
  for (const env of [{}, { SMOKE_REAL_IDENTITY: "1", RUNNER_ENVIRONMENT: "github-hosted" }]) {
    const run = await carry("good", { env });
    assert.equal(run.code, 0, run.all);
    assert.match(run.out, /^SKIP {2}the carry-over on the real keychain \(CI only/);
    assert.deepEqual(run.state().calls, []);
  }
});

test("in CI a refusal fails before any keychain is changed", allowed, async () => {
  const realApp = (dir) => mkdirSync(join(dir, "Applications/Ardia.app"), { recursive: true });
  const realData = (dir) => mkdirSync(join(dir, "home/Library/Application Support/com.ardia.browser"), { recursive: true });
  for (const [reason, options] of [
    [/isn't hosted by GitHub/, { env: { ...ci, RUNNER_ENVIRONMENT: "self-hosted" } }],
    [/SMOKE_REAL_IDENTITY isn't 1/, { env: { GITHUB_ACTIONS: "true", RUNNER_ENVIRONMENT: "github-hosted" } }],
    [/has a real Ardia: .*Applications\/Ardia\.app/, { prepare: realApp }],
    [/has a real Ardia: .*com\.ardia\.browser/, { prepare: realData }],
    [/has a real Ardia: its Ardia Safe Storage keychain item/, { item: true }],
  ]) for (const old of ["gpui", "react-native"]) {
    const run = await carry("good", { ...options, old });
    assert.equal(run.code, 1, run.all);
    assert.match(run.out, /^FAIL {2}the carry-over on the real keychain wasn't tested/);
    assert.match(run.out, reason);
    assert.ok(run.state().calls.every((call) => call === "find-generic-password"), String(run.state().calls));
    assert.ok(!existsSync(join(run.dir, "home/Library/Application Support/com.ardia.browser.signedcarry")));
    restored(run);
  }
});

test("without a team's certificate the check between two GPUI builds fails, and the React Native one still skips", allowed, async () => {
  const env = { ...ci, SMOKE_SIGNING_IDENTITY: "", SMOKE_ADHOC_FALLBACK: "1" };
  const [gpui, reactNative] = await Promise.all([carry("good", { env }), carry("good", { env, old: "react-native" })]);
  assert.equal(gpui.code, 1, gpui.all);
  assert.match(gpui.out, /FAIL {2}the carry-over between two GPUI builds on the real keychain wasn't tested \(no Apple identity/);
  assert.equal(reactNative.code, 0, reactNative.all);
  assert.match(reactNative.out, /SKIP {2}the carry-over on the real keychain: it needs copies signed/);
  for (const run of [gpui, reactNative]) restored(run);
});
});
