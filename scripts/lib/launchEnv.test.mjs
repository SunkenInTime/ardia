import assert from "node:assert/strict";
import { test } from "node:test";
import { launchVariables, mergeLaunchEnv, scratchInstance, testCopyArgs, testCopyLaunch } from "./launchEnv.mjs";

test("an extra ARDIA_INSTANCE adds to the defaults instead of replacing them", () => {
  const base = { ARDIA_BACKGROUND: "1", ...launchVariables({ instance: { updateFeed: "http://127.0.0.1:1/appcast.xml", allowOcclusion: true } }) };
  const merged = mergeLaunchEnv(base, { ARDIA_INSTANCE: "chromiumSwitches=--enable-features=A,B --x" });
  assert.equal(merged.ARDIA_BACKGROUND, "1");
  assert.equal(merged.ARDIA_INSTANCE, "updateFeed=http://127.0.0.1:1/appcast.xml,allowOcclusion,chromiumSwitches=--enable-features=A,B --x");
});

test("a later entry for the same key wins, and test, trace and switch lists merge the same way", () => {
  const merged = mergeLaunchEnv(
    launchVariables({ instance: { downloadsDir: "/a" }, test: { reauth: "granted" }, trace: ["pip"], switchOverrides: { launchTab: false } }),
    { ARDIA_INSTANCE: "downloadsDir=/b", ARDIA_TEST: "keychain=file", ARDIA_TRACE: "visibility,pip", ARDIA_SWITCHES: "launchTab=on,webkitSignIn=on" },
  );
  assert.equal(merged.ARDIA_INSTANCE, "downloadsDir=/b");
  assert.equal(merged.ARDIA_TEST, "reauth=granted,keychain=file");
  assert.equal(merged.ARDIA_TRACE, "pip,visibility");
  assert.equal(merged.ARDIA_SWITCHES, "launchTab=on,webkitSignIn=on");
});

test("repeated entries of one variable each add their keys", () => {
  const merged = mergeLaunchEnv({ ARDIA_INSTANCE: "allowAudio" }, { ARDIA_INSTANCE: "allowOcclusion" }, { ARDIA_TEST: "reauth=granted" }, { ARDIA_TEST: "contextMenu" });
  assert.equal(merged.ARDIA_INSTANCE, "allowAudio,allowOcclusion");
  assert.equal(merged.ARDIA_TEST, "reauth=granted,contextMenu");
});

test("other variables pass through, a null one included (it unsets the variable)", () => {
  assert.deepEqual(mergeLaunchEnv({ HOME: "/h", ARDIA_DATA_DIR: "/d" }, { ARDIA_DATA_DIR: null }), { HOME: "/h", ARDIA_DATA_DIR: null });
});

test("a comma-holding value stops at the next key the app knows", () => {
  const merged = mergeLaunchEnv({ ARDIA_TEST: "liveMock=http://x/a,b" }, { ARDIA_TEST: "appMenu" }, { ARDIA_TEST: "importDiaWindows=2" });
  assert.equal(merged.ARDIA_TEST, "liveMock=http://x/a,b,appMenu,importDiaWindows=2");
});

test("a scratch instance downloads into its own data folder unless the launch names another, never the real ~/Downloads", () => {
  assert.equal(scratchInstance("/tmp/x/data").downloadsDir, "/tmp/x/data/Downloads");
  assert.deepEqual(scratchInstance("/tmp/x/data", { jsLocation: "localhost:1" }), { downloadsDir: "/tmp/x/data/Downloads", jsLocation: "localhost:1" });
  assert.equal(scratchInstance("/tmp/x/data", { downloadsDir: "/tmp/elsewhere" }).downloadsDir, "/tmp/elsewhere");
  assert.match(launchVariables({ instance: scratchInstance("/tmp/x/data") }).ARDIA_INSTANCE, /^downloadsDir=\/tmp\/x\/data\/Downloads$/);
});

test("a test copy starts with Cast off, so macOS never asks for the local network, unless the test is about Cast", () => {
  assert.deepEqual(testCopyArgs(), ["--disable-features=MediaRouter"]);
  assert.deepEqual(testCopyArgs(["--disable-features=A", "page.html"]), ["--disable-features=MediaRouter", "--disable-features=A", "page.html"]);
  assert.deepEqual(testCopyArgs(["--x"], { cast: true }), ["--x"]);
  assert.deepEqual(testCopyArgs([], { env: launchVariables({ test: { reauth: "granted", mediaRouteProvider: true } }) }), []);
  assert.deepEqual(testCopyArgs([], { env: { ARDIA_TEST: "reauth=granted" } }), ["--disable-features=MediaRouter"]);
});

test("a launch keeps Cast on when either of a test's two ways to set test options asks for it", () => {
  const base = launchVariables({ test: { reauth: "granted" } });
  assert.deepEqual(testCopyLaunch(base, { env: { ARDIA_TEST: "mediaRouteProvider" }, args: ["--x"] }), { env: { ARDIA_TEST: "reauth=granted,mediaRouteProvider" }, args: ["--x"] });
  assert.deepEqual(testCopyLaunch(launchVariables({ test: { mediaRouteProvider: true } }), { env: { ARDIA_TEST: "reauth=granted" } }).args, []);
  assert.deepEqual(testCopyLaunch(base, { args: ["--x"] }).args, ["--disable-features=MediaRouter", "--x"]);
});
