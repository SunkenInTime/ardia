import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { basename } from "node:path";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const KEEPS_A_DEADLINE = {
  "RetryClearsUpTests.swift": "a download from a server that holds back its data fails by itself in the end",
  "StopBeforeStartTests.swift": "a load from a silent server ends by itself in the end, so a Stop that does nothing would pass",
  "StoppedHistoryMoveTests.swift": "WebKit putting the history back late is a bug of its own (#17521)",
  "StoppedRedirectTests.swift": "a load from a silent server ends by itself in the end, so a Stop that does nothing would pass",
};
const hasDeadline = (code) => /\bDate(?:\.now|\(\))\s*\.addingTimeInterval\(|\b(?:Continuous|Suspending)Clock(?:\.now|\(\)\.now)\s*(?:\+|\.advanced)/.test(code);
const hasNoLimit = (code) => code.split(/^\}\s*$/m).some((type) =>
  /@Test\b/.test(type) && /\bwait(?:ForPage|Until)\(/.test(type) && !/\.timeLimit\(/.test(type.split(/^(?:@?\w+ )*(?:struct|class|actor|enum|extension)\b/m, 1)[0]));

test("iPhone page tests wait for the page and leave giving up to the suite's time limit (#16083)", () => {
  const files = execFileSync("git", ["-C", root, "ls-files", "-z", "--", "apps/ios/ArdiaRuntime/Tests/*.swift"], { encoding: "utf8" }).split("\0").filter(Boolean);
  assert.ok(files.length > 20);
  const timed = files.filter((path) => hasDeadline(read(path))).map((path) => basename(path)).sort();
  assert.deepEqual(timed, Object.keys(KEEPS_A_DEADLINE), "use waitForPage: a deadline of its own measures how busy the Mac is, not whether the page is right");
  assert.deepEqual(files.filter((path) => hasNoLimit(read(path))), [], "add .timeLimit to the suite: it ends a wait that never finishes");
});

test("the wait check tells a deadline and a missing time limit from a plain wait", () => {
  assert.ok(hasDeadline("let deadline = Date.now.addingTimeInterval(30)"));
  assert.ok(hasDeadline("let end = ContinuousClock.now + .seconds(5)"));
  assert.ok(!hasDeadline('try await waitForPage("it") { true }'));
  const waits = (name) => `struct ${name} {\n  @Test func b() async throws { try await waitForPage("it") { true } }\n}\n`;
  const limited = '@Suite("a struct of pages", .timeLimit(.minutes(5)))\n';
  assert.ok(hasNoLimit(`@Suite("a", .serialized)\n${waits("A")}`));
  assert.ok(!hasNoLimit(limited + waits("A")));
  assert.ok(hasNoLimit(waits("A")), "Swift Testing runs a type with @Test methods without @Suite, too");
  assert.ok(hasNoLimit(`${limited}${waits("A")}\n@MainActor final class B {\n  @Test func c() async throws { try await waitUntil("it") { true } }\n}\n`), "each type needs its own limit");
  assert.ok(!hasNoLimit('enum Helper {\n  static func d() async throws { try await waitForPage("it") { true } }\n}\n'), "a helper without tests has no limit to set");
});

test("a stopped history timeout reports the case, load and WebKit transitions without extending its deadline (#17521)", () => {
  const suite = read("apps/ios/ArdiaRuntime/Tests/ArdiaRuntimeTests/StoppedHistoryMoveTests.swift");
  assert.match(suite, /getloadavg\(/);
  assert.match(suite, /Issue\.record\(.*\.report\(/);
  assert.ok(suite.includes('HistoryTrace("\\(next) private=\\(isPrivate)"'));
  assert.match(suite, /trace\.record\("Stop"\)\s+tab\.stopLoading\(\)/);
  assert.match(suite, /ContinuousClock\.now \+ \.seconds\(30\)/);
  for (const property of ["isLoading", "url", "estimatedProgress"]) {
    assert.ok(suite.includes(`watch(\\.${property})`), `observe WebKit's ${property} during Stop`);
  }
});
