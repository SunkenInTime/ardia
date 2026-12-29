import assert from "node:assert/strict";
import { createServer } from "node:net";
import { test } from "node:test";
import { browserAt, commandIsBinary, findLaunched, ownedCandidate, parsePort, parseProcessLine, pidList, session } from "./instance.mjs";

const bin = "/tmp/Ardia.app/Contents/MacOS/Ardia";
const cmd = (map) => (pid) => map[pid];

test("a port is an integer from 1 to 65535", () => {
  assert.equal(parsePort("9474"), 9474);
  for (const bad of ["0", "65536", "94.5", "-1", "", "9474x", "1e3"]) assert.throws(() => parsePort(bad), /1\.\.65535/, bad);
});

test("lsof pid lists drop duplicates and blanks", () => {
  assert.deepEqual(pidList("12\n34\n12\n"), [12, 34]);
  assert.deepEqual(pidList(""), []);
});

test("a command belongs to the binary only when it starts with that binary's whole path", () => {
  assert.ok(commandIsBinary(bin, bin));
  assert.ok(commandIsBinary(`${bin} --flag`, bin));
  assert.ok(!commandIsBinary(`${bin}2`, bin));
  assert.ok(!commandIsBinary(`/tmp/Ardia.app/Contents/Frameworks/Ardia Helper.app/Contents/MacOS/Ardia Helper`, bin));
});

test("a ps line splits into its start time and command", () => {
  assert.deepEqual(parseProcessLine(`Wed Sep 30 18:44:18 2026     ${bin} --x\n`), { started: "Wed Sep 30 18:44:18 2026", command: `${bin} --x` });
  assert.equal(parseProcessLine(""), null);
});

test("only a new listener that runs the launched binary counts as the launched app", () => {
  assert.equal(ownedCandidate([], new Set(), cmd({}), bin), null);
  assert.equal(ownedCandidate([7], new Set([5]), cmd({ 7: bin }), bin), 7);
  assert.throws(() => ownedCandidate([5], new Set([5]), cmd({ 5: bin }), bin), /predates/);
  assert.throws(() => ownedCandidate([7], new Set(), cmd({ 7: "/usr/bin/python3 -m http.server" }), bin), /is not/);
  assert.throws(() => ownedCandidate([7], new Set(), cmd({ 7: "" }), bin), /is not/);
  assert.equal(ownedCandidate([7], new Set(), cmd({}), bin), null, "ps gave no answer, so it is asked again (#17336)");
  assert.throws(() => ownedCandidate([5], new Set([5]), cmd({}), bin), /predates/);
  assert.throws(() => ownedCandidate([7, 8], new Set(), cmd({ 7: bin, 8: bin }), bin), /2 listeners/);
  assert.equal(ownedCandidate([7, 8], new Set(), cmd({ 7: bin, 8: "/opt/homebrew/bin/ffmpeg -loglevel error -i -" }), bin), 7);
  assert.equal(ownedCandidate([7, 8], new Set(), cmd({ 7: bin }), bin), null);
  assert.throws(() => ownedCandidate([7, 8], new Set(), cmd({ 7: "/opt/homebrew/bin/ffmpeg", 8: "/usr/bin/python3" }), bin), /2 listeners/);
});

test("a listener ps says nothing about is named only while it listens, and an answer about another one doesn't hide it (#18484)", () => {
  const find = (listeners, known) => findLaunched(listeners, new Set(), (pid) => known[pid] ?? null, bin);
  const [app, other] = [{ started: "now", command: bin }, { started: "before", command: "/usr/bin/python3" }];
  assert.deepEqual(find([7, 8], { 8: other }), { owned: null, unnamed: 7 });
  assert.deepEqual(find([7], {}), { owned: null, unnamed: 7 });
  assert.deepEqual(find([], {}), { owned: null, unnamed: null });
  assert.deepEqual(find([7, 8], { 7: app, 8: other }), { owned: { pid: 7, started: "now" }, unnamed: null });
});

test("a browser that takes the connection and never answers is given up on, and the port is named (#18484)", async (t) => {
  const open = new Set();
  const server = createServer((socket) => { open.add(socket); socket.on("error", () => {}); });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  t.after(() => { for (const socket of open) socket.destroy(); server.close(); });
  const { port } = server.address();
  await assert.rejects(browserAt(port, { timeout: 200 }), { message: `the browser gave no answer on DevTools port ${port} within 0.2 s` });
});

test("a session file places tabs in their window and picks each profile's active tab", () => {
  const s = session({ profiles: ["Personal", "Work"], tabs: [{ id: "t1" }, { id: "t2", profileId: "work" }] });
  assert.deepEqual(s.windows[0].tabIds, ["t1", "t2"]);
  assert.deepEqual(s.windows[0].activeTabIds, { default: "t1", work: "t2" });
  assert.deepEqual(s.profileOrder, ["default", "work"]);
});
